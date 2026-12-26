//! Network tools. Everything here that sends a packet does so only when the user presses the button.

pub mod cidr;
pub mod client;
pub mod diagnose;
pub mod dns;
pub mod http;
pub mod interfaces;
pub mod ping;
pub mod port;
pub mod public_ip;
#[cfg(test)]
pub(crate) mod testing;
mod x509;

use hickory_proto::rr::Name;
use std::net::{IpAddr, ToSocketAddrs};
use std::sync::mpsc::{RecvTimeoutError, sync_channel};
use std::time::{Duration, Instant};
use xnz_core::{CancelToken, Category, Error, ErrorCode, Registry, Result, ToolSpec};

pub(crate) const USER_AGENT: &str = "xnzTools";
const POLL: Duration = Duration::from_millis(40);

pub fn register(r: &mut Registry) {
    let online = |id| ToolSpec::custom(id, Category::Network).network();
    r.ui(ToolSpec::custom("net.status", Category::Network));
    r.ui(online("net.public_ip"));
    r.ui(online("net.ping"));
    r.ui(online("net.dns"));
    r.ui(online("net.diagnose"));
    r.ui(online("net.port"));
    r.ui(online("net.http"));
    cidr::register(r);
    r.call("net.interfaces", interfaces::call);
    r.call("net.public_ip", public_ip::call);
    r.call("net.public_ip_services", public_ip::call_services);
    r.call("net.ping", ping::call);
    r.call("net.dns", dns::call);
    r.call("net.diagnose", diagnose::call);
    r.call("net.port", port::call);
    r.call("net.http", http::call);
}

/// Runs a blocking system call on its own thread, giving up when the user cancels or time runs out.
/// The abandoned thread ends by itself once the system call returns.
pub(crate) fn blocking<T: Send + 'static>(
    cancel: &CancelToken,
    timeout: Duration,
    f: impl FnOnce() -> T + Send + 'static,
) -> Result<T> {
    let (tx, rx) = sync_channel(1);
    std::thread::Builder::new().name("xnz-net".into()).spawn(move || {
        let _ = tx.send(f());
    })?;
    let deadline = Instant::now() + timeout;
    loop {
        match rx.recv_timeout(POLL) {
            Ok(v) => return Ok(v),
            Err(RecvTimeoutError::Disconnected) => return Err(Error::internal("network worker stopped unexpectedly")),
            Err(RecvTimeoutError::Timeout) => cancel.check()?,
        }
        if Instant::now() >= deadline {
            return Err(Error::new(ErrorCode::Timeout, format!("no answer in {:.1} s", timeout.as_secs_f32())));
        }
    }
}

/// Sleeps in slices so cancelling is immediate.
pub(crate) fn sleep(cancel: &CancelToken, time: Duration) -> Result<()> {
    let end = Instant::now() + time;
    loop {
        cancel.check()?;
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Ok(());
        }
        std::thread::sleep(left.min(POLL));
    }
}

/// Accepts what people paste (`https://example.com/page`, `[::1]:80`, `exämple.com`) and returns
/// the bare host in ASCII form.
pub(crate) fn host_of(input: &str) -> Result<String> {
    let bad = |why: &str| Error::param("host", why);
    let s = input.trim();
    let s = s.split_once("://").map_or(s, |(_, rest)| rest);
    let s = s.split(['/', '?', '#', '\\']).next().unwrap_or_default();
    let s = s.rsplit_once('@').map_or(s, |(_, host)| host);
    let host = if let Some(rest) = s.strip_prefix('[') {
        rest.split(']').next().unwrap_or_default()
    } else if s.matches(':').count() == 1 {
        s.split(':').next().unwrap_or_default()
    } else {
        s
    };
    let host = host.trim_end_matches('.');
    if host.is_empty() {
        return Err(bad("type a host name or an IP address"));
    }
    if let Ok(ip) = host.split('%').next().unwrap_or_default().parse::<IpAddr>() {
        return Ok(ip.to_string());
    }
    if host.contains(|c: char| c.is_whitespace() || c.is_control() || matches!(c, ':' | '%' | '"' | '\'' | '<' | '>' | '*')) {
        return Err(bad("not a valid host name"));
    }
    let name = Name::from_utf8(host).map_err(|_| bad("not a valid host name"))?;
    Ok(name.to_ascii().trim_end_matches('.').to_string())
}

/// Resolves through the operating system, exactly as any other program on this computer would.
pub(crate) fn resolve(cancel: &CancelToken, host: &str, timeout: Duration) -> Result<Vec<IpAddr>> {
    if let Ok(ip) = host.parse() {
        return Ok(vec![ip]);
    }
    let name = host.to_string();
    let found = blocking(cancel, timeout, move || {
        (name.as_str(), 0u16).to_socket_addrs().map(|a| a.map(|s| s.ip()).collect::<Vec<_>>())
    })?;
    let mut ips = found.unwrap_or_default();
    ips.dedup();
    if ips.is_empty() {
        return Err(Error::new(ErrorCode::Network, format!("the name `{host}` was not found")));
    }
    Ok(ips)
}

pub(crate) fn ms(d: Duration) -> f64 {
    (d.as_secs_f64() * 100_000.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts_from_pasted_text() {
        for (given, want) in [
            ("example.com", "example.com"),
            ("  https://user:pw@Example.com:8443/a/b?c#d ", "Example.com"),
            ("example.com:80", "example.com"),
            ("[::1]:8080", "::1"),
            ("2001:db8::1", "2001:db8::1"),
            ("fe80::1%12", "fe80::1"),
            ("192.168.0.1/24", "192.168.0.1"),
            ("münchen.de", "xn--mnchen-3ya.de"),
            ("ação.com.br", "xn--ao-siap.com.br"),
            ("_dmarc.example.com.", "_dmarc.example.com"),
        ] {
            assert_eq!(host_of(given).unwrap().to_lowercase(), want.to_lowercase(), "{given}");
        }
        for bad in ["", "   ", "https://", "a b.com", "x\"y", "a:b:c", &"a".repeat(300), "a..b", "\u{0}"] {
            assert_eq!(host_of(bad).unwrap_err().param.as_deref(), Some("host"), "{bad:?}");
        }
    }

    #[test]
    fn blocking_calls_can_be_cancelled_and_time_out() {
        let cancel = CancelToken::default();
        let slow = || std::thread::sleep(Duration::from_secs(3));
        let started = Instant::now();
        assert_eq!(blocking(&cancel, Duration::from_millis(100), slow).unwrap_err().code, ErrorCode::Timeout);
        cancel.cancel();
        assert!(blocking(&cancel, Duration::from_secs(9), slow).unwrap_err().is_cancelled());
        assert!(sleep(&cancel, Duration::from_secs(9)).unwrap_err().is_cancelled());
        assert!(started.elapsed() < Duration::from_millis(2900));
    }

    #[test]
    fn resolves_localhost_without_a_network() {
        let ips = resolve(&CancelToken::default(), "localhost", Duration::from_secs(5)).unwrap();
        assert!(ips.iter().all(|ip| ip.is_loopback()));
    }
}
