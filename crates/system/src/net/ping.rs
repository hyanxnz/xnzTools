//! `net.ping`: ICMP echo through the system's own API, which needs no administrator rights.

use super::{host_of, ms, resolve, sleep};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::net::IpAddr;
use std::time::{Duration, Instant};
use xnz_core::{CallCtx, Error, Result};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Args {
    host: String,
    #[serde(default = "default_count")]
    count: u32,
    #[serde(default = "default_timeout")]
    timeout_ms: u32,
    #[serde(default = "default_interval")]
    interval_ms: u32,
}

fn default_count() -> u32 {
    4
}
fn default_timeout() -> u32 {
    2000
}
fn default_interval() -> u32 {
    1000
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EchoStatus {
    Ok,
    Timeout,
    Unreachable,
    TtlExpired,
    Error,
}

#[derive(Debug, Clone, Serialize)]
pub struct Echo {
    pub status: EchoStatus,
    pub ms: Option<f64>,
    pub ttl: Option<u8>,
    /// Who answered: the host, or the router that reported a problem.
    pub from: Option<IpAddr>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Summary {
    pub sent: u32,
    pub received: u32,
    pub loss_percent: f64,
    pub min_ms: Option<f64>,
    pub avg_ms: Option<f64>,
    pub max_ms: Option<f64>,
    /// Average difference between consecutive replies.
    pub jitter_ms: Option<f64>,
}

pub fn summarize(replies: &[Echo]) -> Summary {
    let times: Vec<f64> = replies.iter().filter_map(|r| r.ms).collect();
    let round = |v: f64| (v * 100.0).round() / 100.0;
    let mean = |v: &[f64]| (!v.is_empty()).then(|| round(v.iter().sum::<f64>() / v.len() as f64));
    let gaps: Vec<f64> = times.windows(2).map(|w| (w[1] - w[0]).abs()).collect();
    let lost = replies.len() - times.len();
    Summary {
        sent: replies.len() as u32,
        received: times.len() as u32,
        loss_percent: if replies.is_empty() { 0.0 } else { round(100.0 * lost as f64 / replies.len() as f64) },
        min_ms: times.iter().copied().reduce(f64::min),
        avg_ms: mean(&times),
        max_ms: times.iter().copied().reduce(f64::max),
        jitter_ms: mean(&gaps),
    }
}

pub fn call(ctx: &CallCtx, args: Value) -> Result<Value> {
    let a: Args = serde_json::from_value(args)?;
    if !(1..=100).contains(&a.count) {
        return Err(Error::param("count", "between 1 and 100"));
    }
    let timeout = Duration::from_millis(a.timeout_ms.clamp(100, 10_000).into());
    let host = host_of(&a.host)?;
    let ips = resolve(&ctx.cancel, &host, Duration::from_secs(10))?;
    let ip = ips.iter().find(|ip| ip.is_ipv4()).or(ips.first()).copied().ok_or_else(|| Error::internal("no address"))?;
    // Nobody else's server should be hammered from here.
    let floor = if ip.is_loopback() { 0 } else { 200 };
    let interval = Duration::from_millis(a.interval_ms.clamp(floor, 10_000).into());
    (ctx.progress)(json!({ "type": "resolved", "host": host, "address": ip }));
    let mut replies = vec![];
    for seq in 1..=a.count {
        let started = Instant::now();
        let cancel = ctx.cancel.clone();
        let echo = super::blocking(&cancel, timeout + Duration::from_secs(1), move || ping(ip, timeout))??;
        replies.push(echo.clone());
        let progress = json!({ "type": "reply", "seq": seq, "of": a.count, "reply": echo, "summary": summarize(&replies) });
        (ctx.progress)(progress);
        if seq < a.count {
            sleep(&ctx.cancel, interval.saturating_sub(started.elapsed()))?;
        }
    }
    Ok(json!({ "host": host, "address": ip, "replies": replies, "summary": summarize(&replies) }))
}

/// One echo request; blocks for at most `timeout`.
pub fn ping(ip: IpAddr, timeout: Duration) -> Result<Echo> {
    sys::ping(ip, timeout)
}

#[cfg(windows)]
mod sys {
    use super::*;
    use std::ffi::c_void;
    use std::net::{Ipv4Addr, Ipv6Addr};
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::NetworkManagement::IpHelper::*;
    use windows::Win32::Networking::WinSock::{AF_INET6, SOCKADDR_IN6};

    const PAYLOAD: &[u8; 32] = b"xnzTools xnzTools xnzTools xnzTo";

    struct Icmp(HANDLE);
    impl Drop for Icmp {
        fn drop(&mut self) {
            // SAFETY: the handle came from Icmp(6)CreateFile and is closed once.
            let _ = unsafe { IcmpCloseHandle(self.0) };
        }
    }

    pub fn ping(ip: IpAddr, timeout: Duration) -> Result<Echo> {
        let wait = timeout.as_millis().min(60_000) as u32;
        // u64 elements align the reply structures; the size leaves room for the payload and one ICMP error.
        let mut reply = [0u64; 32];
        let (buf, size) = (reply.as_mut_ptr().cast::<c_void>(), size_of_val(&reply) as u32);
        let payload = PAYLOAD.as_ptr().cast::<c_void>();
        let started = Instant::now();
        // Read right after a failed call, before closing the handle can overwrite it.
        let failure =
            |replies: u32| if replies == 0 { std::io::Error::last_os_error().raw_os_error().unwrap_or(0) as u32 } else { 0 };
        // SAFETY: every pointer stays valid during these synchronous calls, and `size` is the size of `reply`.
        let (failure, (status, rtt, ttl, from)) = unsafe {
            match ip {
                IpAddr::V4(a) => {
                    let h = Icmp(IcmpCreateFile().map_err(Error::internal)?);
                    let to = u32::from_ne_bytes(a.octets());
                    let n = IcmpSendEcho(h.0, to, payload, PAYLOAD.len() as u16, None, buf, size, wait);
                    let code = failure(n);
                    let r = &*buf.cast::<ICMP_ECHO_REPLY>();
                    let from = IpAddr::from(Ipv4Addr::from(r.Address.to_ne_bytes()));
                    (code, (r.Status, r.RoundTripTime, Some(r.Options.Ttl), from))
                }
                IpAddr::V6(a) => {
                    let h = Icmp(Icmp6CreateFile().map_err(Error::internal)?);
                    let from = SOCKADDR_IN6 { sin6_family: AF_INET6, ..Default::default() };
                    let mut to = from;
                    to.sin6_addr.u.Byte = a.octets();
                    let options = IP_OPTION_INFORMATION { Ttl: 128, ..Default::default() };
                    let len = PAYLOAD.len() as u16;
                    let n = Icmp6SendEcho2(h.0, None, None, None, &from, &to, payload, len, Some(&options), buf, size, wait);
                    let code = failure(n);
                    let r = &*buf.cast::<ICMPV6_ECHO_REPLY_LH>();
                    let words = r.Address.sin6_addr;
                    (code, (r.Status, r.RoundTripTime, None, IpAddr::from(Ipv6Addr::from(words.map(u16::from_be)))))
                }
            }
        };
        let elapsed = ms(started.elapsed());
        if failure != 0 && status == 0 {
            return Ok(Echo { status: classify(failure), ms: None, ttl: None, from: None });
        }
        let status = classify(status);
        let ok = status == EchoStatus::Ok;
        // The API rounds to whole milliseconds; our own clock adds the decimals.
        let precise = elapsed.clamp(f64::from(rtt), f64::from(rtt) + 0.99);
        Ok(Echo {
            status,
            ms: ok.then_some(precise),
            ttl: ttl.filter(|t| ok && *t > 0),
            from: (status != EchoStatus::Timeout && !from.is_unspecified()).then_some(from),
        })
    }

    fn classify(code: u32) -> EchoStatus {
        match code {
            0 => EchoStatus::Ok,
            IP_REQ_TIMED_OUT => EchoStatus::Timeout,
            // 1231/1232: no route from this computer at all
            IP_DEST_NET_UNREACHABLE
            | IP_DEST_HOST_UNREACHABLE
            | IP_DEST_PROT_UNREACHABLE
            | IP_DEST_PORT_UNREACHABLE
            | 1231
            | 1232 => EchoStatus::Unreachable,
            IP_TTL_EXPIRED_TRANSIT => EchoStatus::TtlExpired,
            _ => EchoStatus::Error,
        }
    }
}

#[cfg(not(windows))]
mod sys {
    use super::*;
    pub fn ping(_: IpAddr, _: Duration) -> Result<Echo> {
        Err(Error::unsupported("ping is only available on Windows for now"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xnz_core::Env;

    fn echo(ms: Option<f64>) -> Echo {
        let status = if ms.is_some() { EchoStatus::Ok } else { EchoStatus::Timeout };
        Echo { status, ms, ttl: None, from: None }
    }

    #[test]
    fn statistics() {
        let s = summarize(&[echo(Some(10.0)), echo(Some(14.0)), echo(None), echo(Some(12.0))]);
        assert_eq!((s.sent, s.received, s.loss_percent), (4, 3, 25.0));
        assert_eq!((s.min_ms, s.avg_ms, s.max_ms, s.jitter_ms), (Some(10.0), Some(12.0), Some(14.0), Some(3.0)));
        assert_eq!(summarize(&[]), Summary::default());
        let all_lost = summarize(&[echo(None)]);
        assert_eq!((all_lost.loss_percent, all_lost.avg_ms, all_lost.jitter_ms), (100.0, None, None));
    }

    #[cfg(windows)]
    #[test]
    fn pings_loopback_with_progress() {
        let env = Env::at("unused");
        for host in ["127.0.0.1", "::1"] {
            let seen = std::sync::Mutex::new(vec![]);
            let mut ctx = CallCtx::standalone(&env);
            ctx.progress = Box::new(|v| seen.lock().unwrap().push(v));
            let r = call(&ctx, json!({"host": host, "count": 3, "interval_ms": 0})).unwrap();
            drop(ctx);
            assert_eq!(r["summary"]["received"], 3, "{r}");
            assert_eq!((&r["replies"][0]["from"], r["replies"][0]["ms"].as_f64().unwrap() < 50.0), (&json!(host), true));
            let seen = seen.into_inner().unwrap();
            assert_eq!((seen.len(), &seen[0]["type"], &seen[3]["seq"]), (4, &json!("resolved"), &json!(3)));
        }
    }

    #[test]
    fn rejects_bad_arguments_and_cancels() {
        let env = Env::at("unused");
        let ctx = CallCtx::standalone(&env);
        assert_eq!(call(&ctx, json!({"host": "a b"})).unwrap_err().param.as_deref(), Some("host"));
        assert_eq!(call(&ctx, json!({"host": "127.0.0.1", "count": 0})).unwrap_err().param.as_deref(), Some("count"));
        ctx.cancel.cancel();
        if cfg!(windows) {
            assert!(call(&ctx, json!({"host": "127.0.0.1", "count": 50})).unwrap_err().is_cancelled());
        }
    }
}
