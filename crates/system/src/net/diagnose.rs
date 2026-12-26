//! `net.diagnose`: walks from the adapter to a website and says where the path breaks.

use super::client::{Client, Options, header};
use super::interfaces::{Adapter, AdapterKind, Scope, adapters};
use super::{blocking, ms, ping, port, resolve, x509};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::net::{IpAddr, SocketAddr};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use xnz_core::{CallCtx, CancelToken, Result};

/// Public servers this tool contacts, also returned in the result so the screen can list them.
pub const HOSTS: [&str; 3] = [WEB, "1.1.1.1", "8.8.8.8"];
/// Exists for this purpose: it answers every request with an empty 204.
const WEB: &str = "cp.cloudflare.com";
const INTERNET: [SocketAddr; 2] = [
    SocketAddr::new(IpAddr::V4(std::net::Ipv4Addr::new(1, 1, 1, 1)), 443),
    SocketAddr::new(IpAddr::V4(std::net::Ipv4Addr::new(8, 8, 8, 8)), 443),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Status {
    Ok,
    Warn,
    Fail,
    Skipped,
}

#[derive(Debug, Clone, Serialize)]
struct Step {
    id: &'static str,
    status: Status,
    /// Translated as `net.diagnose.r.<code>`, with `args`.
    code: &'static str,
    ms: Option<f64>,
    args: BTreeMap<&'static str, String>,
}

impl Step {
    fn new(id: &'static str, status: Status, code: &'static str) -> Self {
        Self { id, status, code, ms: None, args: BTreeMap::new() }
    }
    fn took(mut self, ms: Option<f64>) -> Self {
        self.ms = ms;
        self
    }
    fn arg(mut self, key: &'static str, value: impl ToString) -> Self {
        self.args.insert(key, value.to_string());
        self
    }
}

/// What the web request found.
#[derive(Debug, Clone, PartialEq)]
enum Web {
    Works {
        ms: f64,
        server_time: Option<i64>,
    },
    /// The network answered in place of the site: a login page, as in hotels and airports.
    Portal,
    Broken {
        detail: String,
        server_time: Option<i64>,
    },
}

/// Everything that touches the machine or the network, so the reasoning can be tested without either.
trait Probe {
    fn adapters(&self) -> Result<Vec<Adapter>>;
    /// Round trip to a device on the local network; `None` when it stays silent.
    fn local(&self, ip: IpAddr) -> Result<Option<f64>>;
    fn dns(&self) -> Result<Option<f64>>;
    fn internet(&self) -> Result<Option<f64>>;
    fn web(&self) -> Result<Web>;
    fn now(&self) -> i64;
}

pub fn call(ctx: &CallCtx, _: Value) -> Result<Value> {
    let (steps, conclusion) = diagnose(ctx, &Real { cancel: &ctx.cancel })?;
    Ok(json!({ "steps": steps, "conclusion": conclusion, "hosts": HOSTS }))
}

fn diagnose(ctx: &CallCtx, probe: &dyn Probe) -> Result<(Vec<Step>, &'static str)> {
    let mut steps: Vec<Step> = vec![];
    let mut run = |id: &'static str, f: &dyn Fn() -> Result<Step>| -> Result<Status> {
        ctx.cancel.check()?;
        (ctx.progress)(json!({ "type": "running", "id": id }));
        let step = f()?;
        (ctx.progress)(json!({ "type": "step", "step": step }));
        steps.push(step);
        Ok(steps[steps.len() - 1].status)
    };

    let usable: Vec<Adapter> =
        probe.adapters()?.into_iter().filter(|a| a.kind != AdapterKind::Virtual && a.kind != AdapterKind::Bluetooth).collect();
    // The adapter carrying the traffic; without one, whichever looks most like a real connection.
    let main = usable.iter().find(|a| a.primary).or_else(|| usable.iter().find(|a| !a.gateways.is_empty())).or(usable.first());

    run("adapter", &|| {
        Ok(match main {
            Some(a) => Step::new("adapter", Status::Ok, "adapter_ok").arg("name", &a.name),
            None => Step::new("adapter", Status::Fail, "adapter_none"),
        })
    })?;
    let Some(main) = main else {
        for id in ["address", "gateway", "dns", "internet", "https", "clock"] {
            run(id, &|| Ok(Step::new(id, Status::Skipped, "not_checked")))?;
        }
        return Ok((steps, "no_adapter"));
    };
    run("address", &|| Ok(address(main)))?;
    run("gateway", &|| {
        // VPN tunnels have no gateway of their own; the physical adapter underneath does.
        let gateway = main.gateways.first().or_else(|| usable.iter().find_map(|a| a.gateways.first()));
        Ok(match gateway {
            None => Step::new("gateway", Status::Skipped, "gateway_none"),
            Some(ip) => match probe.local(*ip)? {
                Some(ms) => Step::new("gateway", Status::Ok, "gateway_ok").took(Some(ms)),
                None => Step::new("gateway", Status::Warn, "gateway_silent"),
            },
        })
    })?;
    run("dns", &|| {
        Ok(match probe.dns()? {
            Some(ms) => Step::new("dns", Status::Ok, "dns_ok").took(Some(ms)),
            None => Step::new("dns", Status::Fail, "dns_failed"),
        })
    })?;
    run("internet", &|| {
        Ok(match probe.internet()? {
            Some(ms) => Step::new("internet", Status::Ok, "internet_ok").took(Some(ms)),
            None => Step::new("internet", Status::Fail, "internet_failed"),
        })
    })?;
    let web = std::cell::RefCell::new(None);
    run("https", &|| {
        let found = probe.web()?;
        let step = match &found {
            Web::Works { ms, .. } => Step::new("https", Status::Ok, "https_ok").took(Some(*ms)),
            Web::Portal => Step::new("https", Status::Fail, "https_portal"),
            Web::Broken { detail, .. } => Step::new("https", Status::Fail, "https_failed").arg("detail", detail),
        };
        *web.borrow_mut() = Some(found);
        Ok(step)
    })?;
    let web = web.into_inner();
    let server_time = match &web {
        Some(Web::Works { server_time, .. } | Web::Broken { server_time, .. }) => *server_time,
        _ => None,
    };
    run("clock", &|| Ok(clock(server_time.map(|t| probe.now() - t))))?;
    let conclusion = conclude(&steps, web.as_ref());
    Ok((steps, conclusion))
}

fn address(a: &Adapter) -> Step {
    let useful = |x: &super::interfaces::Address| x.scope != Scope::LinkLocal;
    if a.ipv4.iter().chain(&a.ipv6).any(useful) {
        Step::new("address", Status::Ok, "address_ok")
    } else if a.ipv4.iter().any(|x| x.scope == Scope::LinkLocal) {
        // Windows gives itself 169.254.x.x when the router hands out nothing.
        Step::new("address", Status::Fail, "address_self_assigned")
    } else {
        Step::new("address", Status::Fail, "address_none")
    }
}

/// `skew` is how many seconds this computer is ahead of the server.
fn clock(skew: Option<i64>) -> Step {
    let Some(skew) = skew else { return Step::new("clock", Status::Skipped, "not_checked") };
    let minutes = (skew.abs() + 30) / 60;
    match skew.abs() {
        0..=120 => Step::new("clock", Status::Ok, "clock_ok"),
        // Certificates start failing around a day off; sign-ins with codes, much earlier.
        121..=86_400 => {
            Step::new("clock", Status::Warn, if skew > 0 { "clock_ahead" } else { "clock_behind" }).arg("minutes", minutes)
        }
        _ => Step::new("clock", Status::Fail, if skew > 0 { "clock_ahead" } else { "clock_behind" }).arg("minutes", minutes),
    }
}

/// Translated as `net.diagnose.r.conclusion_<code>`.
fn conclude(steps: &[Step], web: Option<&Web>) -> &'static str {
    let status = |id: &str| steps.iter().find(|s| s.id == id).map_or(Status::Skipped, |s| s.status);
    let clock_wrong = matches!(status("clock"), Status::Warn | Status::Fail);
    match web {
        Some(Web::Works { .. }) if clock_wrong => return "clock_wrong",
        Some(Web::Works { .. }) if steps.iter().any(|s| matches!(s.status, Status::Warn | Status::Fail)) => {
            return "ok_with_warnings";
        }
        Some(Web::Works { .. }) => return "ok",
        Some(Web::Portal) => return "captive_portal",
        _ => {}
    }
    let (dns, internet) = (status("dns") == Status::Ok, status("internet") == Status::Ok);
    if status("address") == Status::Fail {
        "no_address"
    } else if !dns && !internet {
        if status("gateway") == Status::Warn { "router_unreachable" } else { "no_internet" }
    } else if !dns {
        "dns_broken"
    } else if clock_wrong {
        "clock_wrong"
    } else if internet {
        "https_blocked"
    } else {
        "no_internet"
    }
}

struct Real<'a> {
    cancel: &'a CancelToken,
}

impl Probe for Real<'_> {
    fn adapters(&self) -> Result<Vec<Adapter>> {
        adapters()
    }

    fn local(&self, ip: IpAddr) -> Result<Option<f64>> {
        for _ in 0..2 {
            let echo = blocking(self.cancel, Duration::from_secs(3), move || ping::ping(ip, Duration::from_secs(1)))?;
            if let Ok(ping::Echo { ms: Some(ms), .. }) = echo {
                return Ok(Some(ms));
            }
        }
        // Many routers ignore pings, but none can ignore ARP and still work.
        let started = Instant::now();
        let alive = blocking(self.cancel, Duration::from_secs(5), move || answers_arp(ip))
            .or_else(|e| if e.is_cancelled() { Err(e) } else { Ok(false) })?;
        Ok(alive.then(|| ms(started.elapsed())))
    }

    fn dns(&self) -> Result<Option<f64>> {
        let started = Instant::now();
        soften(resolve(self.cancel, WEB, Duration::from_secs(8))).map(|r| r.map(|_| ms(started.elapsed())))
    }

    fn internet(&self) -> Result<Option<f64>> {
        for addr in INTERNET {
            let found = blocking(self.cancel, Duration::from_secs(5), move || port::probe(addr, Duration::from_secs(3)))?;
            if let Ok((port::State::Open, took)) = found {
                return Ok(Some(ms(took)));
            }
        }
        Ok(None)
    }

    fn web(&self) -> Result<Web> {
        check_web(self.cancel, &format!("https://{WEB}/"), &format!("http://{WEB}/"))
    }

    fn now(&self) -> i64 {
        SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
    }
}

/// Failing is a finding here; only cancelling stops the diagnosis.
fn soften<T>(r: Result<T>) -> Result<Option<T>> {
    match r {
        Ok(v) => Ok(Some(v)),
        Err(e) if e.is_cancelled() => Err(e),
        Err(_) => Ok(None),
    }
}

fn check_web(cancel: &CancelToken, secure: &str, plain: &str) -> Result<Web> {
    let limit = Duration::from_secs(8);
    let get = |url: &str| -> Result<(u16, Option<i64>, f64)> {
        let client = Client::new(Options::quick(limit))?;
        let url = url.to_string();
        let started = Instant::now();
        client.run(cancel, limit, move |agent| {
            let r = agent.get(&url).call()?;
            Ok((r.status().as_u16(), header(&r, "date").and_then(x509::parse_http_date), ms(started.elapsed())))
        })
    };
    let failure = match get(secure) {
        Ok((204, server_time, ms)) => return Ok(Web::Works { ms, server_time }),
        Ok((status, ..)) => format!("HTTP {status}"),
        Err(e) if e.is_cancelled() => return Err(e),
        Err(e) => e.detail,
    };
    // Without encryption a login page can answer, and a wrong clock cannot get in the way.
    Ok(match soften(get(plain))? {
        Some((204, server_time, _)) => Web::Broken { detail: failure, server_time },
        Some(_) => Web::Portal,
        None => Web::Broken { detail: failure, server_time: None },
    })
}

#[cfg(windows)]
fn answers_arp(ip: IpAddr) -> bool {
    let IpAddr::V4(ip) = ip else { return false };
    let mut mac = [0u64; 1];
    let mut len = 8;
    // SAFETY: `mac` has room for the 8 bytes announced in `len`.
    let code = unsafe {
        windows::Win32::NetworkManagement::IpHelper::SendARP(
            u32::from_ne_bytes(ip.octets()),
            0,
            mac.as_mut_ptr().cast(),
            &mut len,
        )
    };
    code == 0 && len > 0
}

#[cfg(not(windows))]
fn answers_arp(_: IpAddr) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::super::interfaces::Address;
    use super::super::testing;
    use super::*;
    use xnz_core::{Env, ErrorCode};

    struct Fake {
        address: Option<&'static str>,
        gateway: bool,
        dns: bool,
        internet: bool,
        web: Web,
        now: i64,
    }

    const WORKS: Web = Web::Works { ms: 30.0, server_time: Some(1000) };
    fn broken(server_time: Option<i64>) -> Web {
        Web::Broken { detail: "reason".into(), server_time }
    }

    impl Probe for Fake {
        fn adapters(&self) -> Result<Vec<Adapter>> {
            let Some(ip) = self.address else { return Ok(vec![]) };
            let ip: IpAddr = ip.parse().unwrap();
            let address = Address { address: ip, prefix: 24, mask: None, scope: super::super::interfaces::scope(ip) };
            Ok(vec![Adapter {
                id: "{1}".into(),
                name: "Wi-Fi".into(),
                description: String::new(),
                kind: AdapterKind::Wifi,
                mac: None,
                ipv4: vec![address],
                ipv6: vec![],
                gateways: vec!["192.0.2.1".parse().unwrap()],
                dns: vec![],
                dhcp: true,
                link_bps: None,
                mtu: 1500,
                primary: true,
            }])
        }
        fn local(&self, _: IpAddr) -> Result<Option<f64>> {
            Ok(self.gateway.then_some(1.0))
        }
        fn dns(&self) -> Result<Option<f64>> {
            Ok(self.dns.then_some(1.0))
        }
        fn internet(&self) -> Result<Option<f64>> {
            Ok(self.internet.then_some(1.0))
        }
        fn web(&self) -> Result<Web> {
            Ok(self.web.clone())
        }
        fn now(&self) -> i64 {
            self.now
        }
    }

    #[test]
    fn conclusions() {
        let env = Env::at("unused");
        let home = Some("192.168.0.9");
        for (address, gateway, dns, internet, web, now, want) in [
            (home, true, true, true, WORKS, 1010, "ok"),
            (home, false, true, true, WORKS, 1010, "ok_with_warnings"),
            (home, true, true, true, WORKS, 1000 + 7200, "clock_wrong"),
            (home, true, true, true, broken(Some(1000)), 1000 - 90_000, "clock_wrong"),
            (home, true, true, true, broken(Some(1000)), 1000, "https_blocked"),
            (home, true, true, false, Web::Portal, 0, "captive_portal"),
            (home, true, false, true, broken(None), 0, "dns_broken"),
            (home, true, false, false, broken(None), 0, "no_internet"),
            (home, true, true, false, broken(None), 0, "no_internet"),
            (home, false, false, false, broken(None), 0, "router_unreachable"),
            (Some("169.254.9.9"), false, false, false, broken(None), 0, "no_address"),
            (None, true, true, true, WORKS, 0, "no_adapter"),
        ] {
            let fake = Fake { address, gateway, dns, internet, web, now };
            let (steps, got) = diagnose(&CallCtx::standalone(&env), &fake).unwrap();
            assert_eq!(got, want, "{steps:?}");
            assert_eq!(
                steps.iter().map(|s| s.id).collect::<Vec<_>>(),
                ["adapter", "address", "gateway", "dns", "internet", "https", "clock"]
            );
        }
    }

    #[test]
    fn every_step_is_announced_and_cancelling_stops() {
        let env = Env::at("unused");
        let seen = std::sync::Mutex::new(vec![]);
        let mut ctx = CallCtx::standalone(&env);
        ctx.progress = Box::new(|v| seen.lock().unwrap().push(v["type"].clone()));
        let fake = Fake { address: Some("10.0.0.2"), gateway: true, dns: true, internet: true, web: WORKS, now: 1000 };
        diagnose(&ctx, &fake).unwrap();
        ctx.cancel.cancel();
        assert_eq!(diagnose(&ctx, &fake).unwrap_err().code, ErrorCode::Cancelled);
        drop(ctx);
        assert_eq!(seen.into_inner().unwrap().len(), 14);
    }

    #[test]
    fn web_check_tells_portals_from_broken_encryption() {
        let cancel = CancelToken::default();
        let good = testing::http(|_, _| testing::answer("204 No Content", &[("Date", "Sun, 06 Nov 1994 08:49:37 GMT")], b""));
        let portal = testing::http(|_, _| testing::answer("302 Found", &[("Location", "http://login.example/")], b""));
        let dead = format!("http://{}", std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap());
        assert!(matches!(check_web(&cancel, &good, &dead).unwrap(), Web::Works { server_time: Some(784_111_777), .. }));
        assert_eq!(check_web(&cancel, &portal, &portal).unwrap(), Web::Portal);
        assert!(matches!(check_web(&cancel, &dead, &good).unwrap(), Web::Broken { server_time: Some(784_111_777), .. }));
        assert!(matches!(check_web(&cancel, &dead, &dead).unwrap(), Web::Broken { server_time: None, .. }));
    }
}
