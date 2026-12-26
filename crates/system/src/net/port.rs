//! `net.port`: plain TCP connections to the ports the user lists.

use super::{host_of, ms, resolve};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use socket2::{Domain, Protocol, Socket, Type};
use std::io::ErrorKind;
use std::net::{IpAddr, SocketAddr};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use xnz_core::{CallCtx, Error, Result};

const MAX_PORTS: usize = 1024;
const PARALLEL: usize = 64;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Args {
    host: String,
    ports: String,
    #[serde(default = "default_timeout")]
    timeout_ms: u64,
}

fn default_timeout() -> u64 {
    1500
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Open,
    Closed,
    /// Nobody answered: a firewall is dropping the attempt or the host is off.
    Filtered,
}

#[derive(Debug, Clone, Serialize)]
struct PortResult {
    port: u16,
    state: State,
    ms: Option<f64>,
    service: Option<&'static str>,
}

pub fn call(ctx: &CallCtx, args: Value) -> Result<Value> {
    let a: Args = serde_json::from_value(args)?;
    let ports = parse_ports(&a.ports)?;
    let host = host_of(&a.host)?;
    let ips = resolve(&ctx.cancel, &host, Duration::from_secs(10))?;
    let ip = ips.iter().find(|ip| ip.is_ipv4()).or(ips.first()).copied().ok_or_else(|| Error::internal("no address"))?;
    let timeout = Duration::from_millis(a.timeout_ms.clamp(100, 10_000));
    let started = Instant::now();
    (ctx.progress)(json!({ "type": "resolved", "host": host, "address": ip, "total": ports.len() }));
    let results = scan(ctx, ip, &ports, timeout)?;
    Ok(json!({ "host": host, "address": ip, "ports": results, "ms": ms(started.elapsed()) }))
}

/// `80, 443, 8000-8010`: sorted, without repeats.
fn parse_ports(s: &str) -> Result<Vec<u16>> {
    let bad = |why: String| Error::param("ports", why);
    let one =
        |t: &str| t.trim().parse::<u16>().ok().filter(|p| *p > 0).ok_or_else(|| bad(format!("`{}` is not a port", t.trim())));
    let mut out = vec![];
    for part in s.split([',', ';', ' ', '\n']).map(str::trim).filter(|p| !p.is_empty()) {
        let (a, b) = match part.split_once('-') {
            Some((a, b)) => (one(a)?, one(b)?),
            None => (one(part)?, one(part)?),
        };
        if a > b {
            return Err(bad(format!("`{part}` runs backwards")));
        }
        out.extend(a..=b);
        if out.len() > 4 * MAX_PORTS {
            break;
        }
    }
    out.sort_unstable();
    out.dedup();
    match out.len() {
        0 => Err(bad("type at least one port".into())),
        n if n > MAX_PORTS => Err(bad(format!("at most {MAX_PORTS} ports at a time"))),
        _ => Ok(out),
    }
}

fn scan(ctx: &CallCtx, ip: IpAddr, ports: &[u16], timeout: Duration) -> Result<Vec<PortResult>> {
    let next = AtomicUsize::new(0);
    let results = Mutex::new(Vec::with_capacity(ports.len()));
    let worker = || -> Result<()> {
        while let Some(&port) = ports.get(next.fetch_add(1, Ordering::Relaxed)) {
            ctx.cancel.check()?;
            let (state, elapsed) = probe(SocketAddr::new(ip, port), timeout)?;
            let r = PortResult { port, state, ms: (state != State::Filtered).then(|| ms(elapsed)), service: service(port) };
            let mut all = results.lock().unwrap_or_else(|e| e.into_inner());
            all.push(r.clone());
            (ctx.progress)(json!({ "type": "port", "done": all.len(), "total": ports.len(), "result": r }));
        }
        Ok(())
    };
    std::thread::scope(|s| {
        let threads: Vec<_> = (0..ports.len().min(PARALLEL)).map(|_| s.spawn(worker)).collect();
        threads.into_iter().try_for_each(|t| t.join().unwrap_or_else(|_| Err(Error::internal("worker panicked"))))
    })?;
    let mut all = results.into_inner().unwrap_or_else(|e| e.into_inner());
    all.sort_by_key(|r| r.port);
    Ok(all)
}

/// Tries one connection and closes it right away, without sending data.
pub fn probe(addr: SocketAddr, timeout: Duration) -> Result<(State, Duration)> {
    let socket = Socket::new(Domain::for_address(addr), Type::STREAM, Some(Protocol::TCP))?;
    fail_fast(&socket);
    let started = Instant::now();
    let outcome = socket.connect_timeout(&addr.into(), timeout);
    let state = match outcome {
        Ok(()) => State::Open,
        Err(e) if matches!(e.kind(), ErrorKind::ConnectionRefused | ErrorKind::ConnectionReset) => State::Closed,
        Err(_) => State::Filtered,
    };
    Ok((state, started.elapsed()))
}

/// Windows repeats a refused connection twice before reporting it, which takes two seconds and is
/// indistinguishable from a firewall when the timeout is shorter. One retry at a short interval
/// still survives a lost packet.
#[cfg(windows)]
fn fail_fast(socket: &Socket) {
    use std::os::windows::io::AsRawSocket;
    use windows::Win32::Networking::WinSock::{SIO_TCP_INITIAL_RTO, SOCKET, TCP_INITIAL_RTO_PARAMETERS, WSAIoctl};
    let rto = TCP_INITIAL_RTO_PARAMETERS { Rtt: 300, MaxSynRetransmissions: 1 };
    let mut returned = 0;
    // SAFETY: `rto` matches the layout and size this control code expects. Failing only means slower answers.
    unsafe {
        WSAIoctl(
            SOCKET(socket.as_raw_socket() as usize),
            SIO_TCP_INITIAL_RTO,
            Some((&raw const rto).cast()),
            size_of_val(&rto) as u32,
            None,
            0,
            &mut returned,
            None,
            None,
        );
    }
}

#[cfg(not(windows))]
fn fail_fast(_: &Socket) {}

fn service(port: u16) -> Option<&'static str> {
    Some(match port {
        20 | 21 => "FTP",
        22 => "SSH",
        23 => "Telnet",
        25 | 465 | 587 => "SMTP",
        53 => "DNS",
        80 | 8080 | 8000 => "HTTP",
        110 | 995 => "POP3",
        135 => "RPC",
        139 | 445 => "SMB",
        143 | 993 => "IMAP",
        389 | 636 => "LDAP",
        443 | 8443 => "HTTPS",
        554 => "RTSP",
        631 => "IPP",
        1433 => "SQL Server",
        1521 => "Oracle",
        1883 | 8883 => "MQTT",
        2049 => "NFS",
        3306 => "MySQL",
        3389 => "RDP",
        5432 => "PostgreSQL",
        5672 => "AMQP",
        5900 => "VNC",
        5985 | 5986 => "WinRM",
        6379 => "Redis",
        9100 => "JetDirect",
        9200 => "Elasticsearch",
        11211 => "Memcached",
        25565 => "Minecraft",
        27017 => "MongoDB",
        32400 => "Plex",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use xnz_core::Env;

    #[test]
    fn port_lists() {
        assert_eq!(parse_ports("443, 80,8000-8002 80").unwrap(), [80, 443, 8000, 8001, 8002]);
        assert_eq!(parse_ports("1-1024").unwrap().len(), 1024);
        for bad in ["", "0", "65536", "http", "10-5", "1-1025", "-5", "1-65535,1-65535,1-65535", "5-"] {
            assert_eq!(parse_ports(bad).unwrap_err().param.as_deref(), Some("ports"), "{bad}");
        }
    }

    #[test]
    fn tells_open_from_closed_on_this_machine() {
        let open = TcpListener::bind("127.0.0.1:0").unwrap();
        let open_port = open.local_addr().unwrap().port();
        let closed_port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let env = Env::at("unused");
        let started = Instant::now();
        let args = json!({"host": "http://127.0.0.1/", "ports": format!("{open_port},{closed_port}"), "timeout_ms": 5000});
        let r = call(&CallCtx::standalone(&env), args).unwrap();
        let state = |port: u16| r["ports"].as_array().unwrap().iter().find(|p| p["port"] == port).unwrap()["state"].clone();
        assert_eq!((state(open_port), state(closed_port)), (json!("open"), json!("closed")));
        // Two seconds is what Windows takes by default.
        assert!(started.elapsed() < Duration::from_millis(1900), "{:?}", started.elapsed());
    }

    #[test]
    fn cancels() {
        let env = Env::at("unused");
        let ctx = CallCtx::standalone(&env);
        ctx.cancel.cancel();
        assert!(call(&ctx, json!({"host": "127.0.0.1", "ports": "1-1000"})).unwrap_err().is_cancelled());
    }
}
