//! `net.http`: one request, followed redirect by redirect, with everything the server said about it.

use super::client::{Client, Options, Stage, TlsInfo, header, read_limited};
use super::ms;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::{Duration, Instant};
use ureq::http::{Method, Request, Version};
use url::Url;
use xnz_core::{CallCtx, CancelToken, Error, ErrorCode, Result};

const MAX_REDIRECTS: usize = 10;
const MAX_BODY: usize = 2 * 1024 * 1024;
const MAX_PREVIEW: usize = 64 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Args {
    url: String,
    #[serde(default)]
    method: Verb,
    #[serde(default = "default_timeout")]
    timeout_ms: u64,
}

fn default_timeout() -> u64 {
    15_000
}

#[derive(Deserialize, Default, Clone, Copy, PartialEq)]
#[serde(rename_all = "UPPERCASE")]
enum Verb {
    #[default]
    Get,
    Head,
}

#[derive(Serialize, Debug)]
struct Hop {
    url: String,
    status: u16,
    location: Option<String>,
    ms: f64,
}

#[derive(Serialize, Debug)]
struct Header {
    name: String,
    value: String,
}

#[derive(Serialize, Debug, Default)]
struct Timings {
    dns_ms: Option<f64>,
    connect_ms: Option<f64>,
    tls_ms: Option<f64>,
    /// From request sent to first response byte.
    first_byte_ms: Option<f64>,
    download_ms: Option<f64>,
    total_ms: f64,
}

#[derive(Serialize, Debug)]
struct SecurityHeader {
    name: &'static str,
    present: bool,
}

#[derive(Serialize, Debug)]
struct BodyInfo {
    bytes: usize,
    /// More than the limit was available; the rest was not downloaded.
    truncated: bool,
    /// Only for textual types.
    text: Option<String>,
}

#[derive(Serialize, Debug)]
struct Final {
    url: String,
    status: u16,
    reason: Option<&'static str>,
    version: &'static str,
    headers: Vec<Header>,
    timings: Timings,
    body: BodyInfo,
    security: Vec<SecurityHeader>,
}

#[derive(Serialize, Debug)]
struct Failure {
    stage: Stage,
    code: ErrorCode,
    detail: String,
}

#[derive(Serialize, Debug)]
struct Report {
    redirects: Vec<Hop>,
    response: Option<Final>,
    tls: Option<TlsInfo>,
    failure: Option<Failure>,
}

const SECURITY: &[&str] = &[
    "strict-transport-security",
    "content-security-policy",
    "x-content-type-options",
    "x-frame-options",
    "referrer-policy",
    "permissions-policy",
];

pub fn call(ctx: &CallCtx, args: Value) -> Result<Value> {
    let a: Args = serde_json::from_value(args)?;
    let url = parse_url(&a.url)?;
    let limit = Duration::from_millis(a.timeout_ms.clamp(500, 60_000));
    let client = Client::new(Options::quick(limit))?;
    let report = inspect(&client, &ctx.cancel, url, a.method, limit)?;
    Ok(serde_json::to_value(report)?)
}

/// Adds the scheme people leave out and rejects everything that is not the web.
pub(crate) fn parse_url(input: &str) -> Result<Url> {
    let bad = |why: String| Error::param("url", why);
    let s = input.trim();
    if s.is_empty() {
        return Err(bad("type an address".into()));
    }
    let full = if s.contains("://") { s.to_string() } else { format!("https://{s}") };
    let url = Url::parse(&full).map_err(|e| bad(e.to_string()))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(bad(format!("`{}` addresses are not supported", url.scheme())));
    }
    if url.host_str().is_none_or(str::is_empty) {
        return Err(bad("the address has no host".into()));
    }
    Ok(url)
}

fn inspect(client: &Client, cancel: &CancelToken, mut url: Url, verb: Verb, limit: Duration) -> Result<Report> {
    let method = if verb == Verb::Head { Method::HEAD } else { Method::GET };
    let mut redirects = vec![];
    loop {
        url.set_fragment(None);
        let started = Instant::now();
        let request = Request::builder()
            .method(method.clone())
            .uri(url.as_str())
            .header("accept", "*/*")
            .body(())
            .map_err(|e| Error::param("url", e.to_string()))?;
        let result = client.run(cancel, limit, move |agent| {
            let mut response = agent.run(request)?;
            let headers_at = started.elapsed();
            let redirect = response.status().is_redirection() && response.headers().contains_key("location");
            // The body of a redirect is of no interest.
            let (body, truncated) = if redirect { (vec![], false) } else { read_limited(response.body_mut(), MAX_BODY)? };
            Ok((response, redirect, body, truncated, headers_at, started.elapsed()))
        });
        let trace = client.trace();
        let (response, redirect, body, truncated, headers_at, total) = match result {
            Ok(r) => r,
            Err(e) if e.is_cancelled() => return Err(e),
            Err(e) => {
                let failure = Failure { stage: trace.stage, code: e.code, detail: e.detail };
                return Ok(Report { redirects, response: None, tls: trace.tls, failure: Some(failure) });
            }
        };
        let status = response.status();
        if redirect {
            // Not `header()`: real servers send raw UTF-8 here.
            let location = response
                .headers()
                .get("location")
                .map(|v| String::from_utf8_lossy(v.as_bytes()).into_owned())
                .unwrap_or_default();
            redirects.push(Hop {
                url: url.to_string(),
                status: status.as_u16(),
                location: Some(location.clone()),
                ms: ms(total),
            });
            let next = url.join(&location).ok().filter(|u| matches!(u.scheme(), "http" | "https"));
            let problem = match next {
                Some(next) if redirects.len() < MAX_REDIRECTS => {
                    url = next;
                    continue;
                }
                Some(_) => "too many redirects".to_string(),
                None => format!("the redirect points to an unusable address: {location}"),
            };
            let failure = Failure { stage: Stage::Http, code: ErrorCode::Network, detail: problem };
            return Ok(Report { redirects, response: None, tls: trace.tls, failure: Some(failure) });
        }
        let setup: f64 = [trace.dns_ms, trace.connect_ms, trace.tls_ms].iter().flatten().sum();
        let headers = response
            .headers()
            .iter()
            .map(|(k, v)| Header { name: k.to_string(), value: String::from_utf8_lossy(v.as_bytes()).into_owned() })
            .collect();
        let response = Final {
            url: url.to_string(),
            status: status.as_u16(),
            reason: status.canonical_reason(),
            version: version_name(response.version()),
            headers,
            timings: Timings {
                dns_ms: trace.dns_ms,
                connect_ms: trace.connect_ms,
                tls_ms: trace.tls_ms,
                first_byte_ms: Some(ms(headers_at) - setup).map(|v| (v.max(0.0) * 100.0).round() / 100.0),
                download_ms: (verb == Verb::Get).then(|| ms(total.saturating_sub(headers_at))),
                total_ms: ms(total),
            },
            security: SECURITY
                .iter()
                .map(|name| SecurityHeader { name, present: response.headers().contains_key(*name) })
                .collect(),
            body: BodyInfo { bytes: body.len(), truncated, text: preview(header(&response, "content-type"), &body) },
        };
        return Ok(Report { redirects, response: Some(response), tls: trace.tls, failure: None });
    }
}

fn version_name(v: Version) -> &'static str {
    match v {
        Version::HTTP_09 => "HTTP/0.9",
        Version::HTTP_10 => "HTTP/1.0",
        Version::HTTP_2 => "HTTP/2",
        Version::HTTP_3 => "HTTP/3",
        _ => "HTTP/1.1",
    }
}

fn preview(content_type: Option<&str>, body: &[u8]) -> Option<String> {
    let t = content_type?.to_ascii_lowercase();
    let textual = t.starts_with("text/") || ["json", "xml", "javascript", "yaml", "urlencoded"].iter().any(|w| t.contains(w));
    if !textual || body.is_empty() {
        return None;
    }
    let cut = &body[..body.len().min(MAX_PREVIEW)];
    // UTF-8 with bad bytes replaced; a character split by the cut would otherwise leave a stray mark.
    let text = String::from_utf8_lossy(cut);
    Some(if cut.len() < body.len() { text.trim_end_matches('\u{fffd}').to_string() } else { text.into_owned() })
}

#[cfg(test)]
mod tests {
    use super::super::testing::{self, client};
    use super::*;
    use serde_json::json;
    use xnz_core::Env;

    fn run(client: &Client, url: &str, verb: Verb) -> Report {
        inspect(client, &CancelToken::default(), parse_url(url).unwrap(), verb, Duration::from_secs(5)).unwrap()
    }

    #[test]
    fn follows_redirects_and_reports_the_final_answer() {
        let base = testing::http(|path, _| match path {
            "/start" => testing::answer("302 Found", &[("Location", "/próximo?a=1#x")], b"ignored"),
            "/pr%C3%B3ximo?a=1" => testing::answer("301 Moved Permanently", &[("Location", "done")], b""),
            "/done" => testing::answer(
                "200 OK",
                &[
                    ("Content-Type", "text/plain; charset=utf-8"),
                    ("X-Frame-Options", "DENY"),
                    ("Set-Cookie", "a=1"),
                    ("Set-Cookie", "b=2"),
                ],
                "olá".as_bytes(),
            ),
            other => panic!("unexpected {other}"),
        });
        let r = run(&client(), &format!("{base}/start"), Verb::Get);
        assert_eq!(r.redirects.iter().map(|h| h.status).collect::<Vec<_>>(), [302, 301]);
        let f = r.response.unwrap();
        assert_eq!(
            (f.status, f.reason, f.version, f.url.as_str()),
            (200, Some("OK"), "HTTP/1.1", format!("{base}/done").as_str())
        );
        assert_eq!((f.body.bytes, f.body.truncated, f.body.text.as_deref()), (4, false, Some("olá")));
        assert_eq!(
            f.headers.iter().filter(|h| h.name == "set-cookie").map(|h| h.value.as_str()).collect::<Vec<_>>(),
            ["a=1", "b=2"]
        );
        assert_eq!(f.security.iter().filter(|s| s.present).map(|s| s.name).collect::<Vec<_>>(), ["x-frame-options"]);
        assert!(f.timings.connect_ms.is_some() && f.timings.tls_ms.is_none() && f.timings.total_ms > 0.0);
        assert!(r.tls.is_none() && r.failure.is_none());
    }

    #[test]
    fn identifies_itself_only_as_xnztools() {
        let base = testing::http(|_, request| {
            let agents: Vec<_> = request.lines().filter(|l| l.to_ascii_lowercase().starts_with("user-agent:")).collect();
            testing::answer("200 OK", &[("Content-Type", "text/plain")], agents.join("|").as_bytes())
        });
        let text = run(&client(), &base, Verb::Get).response.unwrap().body.text.unwrap();
        assert_eq!(text.to_lowercase(), "user-agent: xnztools");
    }

    #[test]
    fn loops_and_bad_redirects_end_with_a_reason() {
        let base = testing::http(|path, _| match path {
            "/loop" => testing::answer("302 Found", &[("Location", "/loop")], b""),
            _ => testing::answer("302 Found", &[("Location", "file:///C:/Windows/win.ini")], b""),
        });
        let r = run(&client(), &format!("{base}/loop"), Verb::Get);
        assert_eq!(r.redirects.len(), MAX_REDIRECTS);
        assert!(r.failure.unwrap().detail.contains("too many"));
        let r = run(&client(), &format!("{base}/file"), Verb::Get);
        assert!(r.failure.unwrap().detail.contains("file://"));
    }

    #[test]
    fn head_has_no_body_and_errors_are_not_failures() {
        let base = testing::http(|_, request| {
            assert!(request.starts_with("HEAD "));
            b"HTTP/1.1 404 Not Found\r\nContent-Length: 999\r\nConnection: close\r\n\r\n".to_vec()
        });
        let f = run(&client(), &base, Verb::Head).response.unwrap();
        assert_eq!((f.status, f.body.bytes, f.timings.download_ms), (404, 0, None));
    }

    #[test]
    fn huge_bodies_are_cut() {
        let base =
            testing::http(|_, _| testing::answer("200 OK", &[("Content-Type", "text/html")], &vec![b'a'; MAX_BODY + 5000]));
        let b = run(&client(), &base, Verb::Get).response.unwrap().body;
        assert_eq!((b.bytes, b.truncated, b.text.unwrap().len()), (MAX_BODY, true, MAX_PREVIEW));
    }

    #[test]
    fn failures_name_the_stage() {
        let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        let f = run(&client(), &format!("http://{closed}/"), Verb::Get).failure.unwrap();
        assert_eq!((f.stage, f.code), (Stage::Connect, ErrorCode::Network));
        let garbage = testing::http(|_, _| b"SSH-2.0-OpenSSH\r\n\r\n".to_vec());
        assert_eq!(run(&client(), &garbage, Verb::Get).failure.unwrap().stage, Stage::Http);
        // Plain HTTP server behind an https address.
        let r = run(&client(), &garbage.replace("http:", "https:"), Verb::Get);
        assert_eq!(r.failure.unwrap().stage, Stage::Tls);
    }

    #[test]
    fn certificates_are_reported_whether_trusted_or_not() {
        let (base, root) = testing::https(|_, _| testing::answer("200 OK", &[], b"hi"));
        let r = run(&testing::client_trusting(root), &base, Verb::Get);
        let tls = r.tls.unwrap();
        assert_eq!(r.response.unwrap().status, 200);
        assert_eq!((tls.version.as_deref(), tls.trusted), (Some("TLS 1.3"), true));
        let cert = tls.certificate.unwrap();
        assert_eq!((cert.subject.as_str(), cert.issuer.as_str()), ("servidor (Ação Ltda)", "servidor (Ação Ltda)"));
        assert_eq!((cert.not_before, cert.not_after), (1_704_067_200, 2_208_988_800));

        // The machine's own store does not know this certificate.
        let real = Client::new(Options::quick(Duration::from_secs(5))).unwrap();
        let r = run(&real, &base, Verb::Get);
        assert_eq!(r.failure.unwrap().stage, Stage::Tls);
        let tls = r.tls.unwrap();
        assert!(!tls.trusted && tls.problem.is_some() && tls.certificate.is_some());
    }

    #[test]
    fn only_web_addresses() {
        assert_eq!(parse_url("example.com/a b").unwrap().as_str(), "https://example.com/a%20b");
        assert_eq!(parse_url("http://münchen.de").unwrap().as_str(), "http://xn--mnchen-3ya.de/");
        for bad in ["", "ftp://a", "file:///c:/x", "javascript://alert(1)", "https://", "https://a b/"] {
            assert_eq!(parse_url(bad).unwrap_err().param.as_deref(), Some("url"), "{bad}");
        }
        let env = Env::at("unused");
        assert!(call(&CallCtx::standalone(&env), json!({"url": "a", "method": "DELETE"})).is_err());
    }

    #[test]
    fn cancelling_interrupts_a_stalled_server() {
        let base = testing::http(|_, _| {
            std::thread::sleep(Duration::from_secs(4));
            vec![]
        });
        let cancel = CancelToken::default();
        let c = cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            c.cancel();
        });
        let started = Instant::now();
        let e = inspect(&client(), &cancel, parse_url(&base).unwrap(), Verb::Get, Duration::from_secs(30)).unwrap_err();
        assert!(e.is_cancelled() && started.elapsed() < Duration::from_secs(2));
    }
}
