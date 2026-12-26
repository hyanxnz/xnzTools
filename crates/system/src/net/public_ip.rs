//! `net.public_ip`: asks one service, named to the user beforehand, which address it sees.

use super::client::{Client, Options, read_limited};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::net::IpAddr;
use std::time::Duration;
use xnz_core::{CallCtx, CancelToken, Error, ErrorCode, Result};

#[derive(Serialize, Clone, Copy)]
pub struct Service {
    pub id: &'static str,
    pub operator: &'static str,
    pub v4: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub v6: Option<&'static str>,
}

/// The first one is the default.
pub const SERVICES: &[Service] = &[
    Service { id: "ipify", operator: "ipify", v4: "https://api4.ipify.org", v6: Some("https://api6.ipify.org") },
    Service { id: "icanhazip", operator: "Cloudflare", v4: "https://ipv4.icanhazip.com", v6: Some("https://ipv6.icanhazip.com") },
    Service { id: "aws", operator: "Amazon", v4: "https://checkip.amazonaws.com", v6: None },
];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Args {
    #[serde(default)]
    service: Option<String>,
}

pub fn call_services(_: &CallCtx, _: Value) -> Result<Value> {
    Ok(json!({ "services": SERVICES }))
}

pub fn call(ctx: &CallCtx, args: Value) -> Result<Value> {
    let a: Args = serde_json::from_value(args)?;
    let service = match &a.service {
        None => &SERVICES[0],
        Some(id) => {
            SERVICES.iter().find(|s| s.id == id).ok_or_else(|| Error::param("service", format!("unknown service `{id}`")))?
        }
    };
    let (v4, v6) = std::thread::scope(|s| {
        let v6 = service.v6.map(|url| s.spawn(move || ask(&ctx.cancel, url, false)));
        let v4 = ask(&ctx.cancel, service.v4, true);
        (v4, v6.map(|t| t.join().unwrap_or_else(|_| Err(Error::internal("worker panicked")))))
    });
    ctx.cancel.check()?;
    let v6 = v6.and_then(Result::ok);
    match v4 {
        // Not having IPv6 is normal; having neither is the failure worth reporting.
        Err(e) if v6.is_none() => Err(e),
        v4 => Ok(json!({ "service": service.id, "v4": v4.ok(), "v6": v6 })),
    }
}

fn ask(cancel: &CancelToken, url: &'static str, want_v4: bool) -> Result<IpAddr> {
    let limit = Duration::from_secs(8);
    ask_with(&Client::new(Options::quick(limit))?, cancel, url, want_v4)
}

fn ask_with(client: &Client, cancel: &CancelToken, url: &str, want_v4: bool) -> Result<IpAddr> {
    let url = url.to_string();
    let (status, body) = client.run(cancel, Duration::from_secs(8), move |agent| {
        let mut r = agent.get(&url).call()?;
        Ok((r.status(), read_limited(r.body_mut(), 64)?.0))
    })?;
    // Strict on purpose: a captive portal or a changed service must not end up on screen as an address.
    let ip = std::str::from_utf8(&body).ok().and_then(|s| s.trim().parse::<IpAddr>().ok());
    match ip {
        Some(ip) if status.is_success() && ip.is_ipv4() == want_v4 => Ok(ip),
        _ => {
            Err(Error::new(ErrorCode::Network, format!("the service did not answer with an address (HTTP {})", status.as_u16())))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing;
    use super::*;
    use xnz_core::Env;

    #[test]
    fn accepts_only_a_bare_address() {
        let base = testing::http(|path, _| match path {
            "/ok" => testing::answer("200 OK", &[], b"203.0.113.7\n"),
            "/six" => testing::answer("200 OK", &[], b"2001:db8::7"),
            "/html" => testing::answer("200 OK", &[], b"<html>Login to WiFi 203.0.113.7</html>"),
            "/long" => testing::answer("200 OK", &[], &[b"203.0.113.7".as_slice(), &[b' '; 500]].concat()),
            "/binary" => testing::answer("200 OK", &[], &[0xff, 0xfe, 0]),
            _ => testing::answer("500 Oops", &[], b"203.0.113.7"),
        });
        let ask = |path: &str, v4| ask_with(&testing::client(), &CancelToken::default(), &format!("{base}{path}"), v4);
        assert_eq!(ask("/ok", true).unwrap().to_string(), "203.0.113.7");
        assert_eq!(ask("/six", false).unwrap().to_string(), "2001:db8::7");
        assert_eq!(ask("/long", true).unwrap().to_string(), "203.0.113.7");
        for (path, v4) in [("/ok", false), ("/six", true), ("/html", true), ("/binary", true), ("/error", true)] {
            assert_eq!(ask(path, v4).unwrap_err().code, ErrorCode::Network, "{path}");
        }
    }

    #[test]
    fn services_are_https_and_unknown_ones_are_refused() {
        assert!(SERVICES.iter().all(|s| s.v4.starts_with("https://") && s.v6.is_none_or(|u| u.starts_with("https://"))));
        let env = Env::at("unused");
        let e = call(&CallCtx::standalone(&env), json!({"service": "evil.example"})).unwrap_err();
        assert_eq!(e.param.as_deref(), Some("service"));
    }
}
