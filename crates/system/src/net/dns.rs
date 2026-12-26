//! `net.dns`: a small stub resolver, so the answer shows exactly what one server said.

use super::{host_of, interfaces, ms};
use hickory_proto::op::{Edns, Message, MessageType, Query, ResponseCode};
use hickory_proto::rr::{DNSClass, Name, RData, Record, RecordType};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream, UdpSocket};
use std::time::{Duration, Instant};
use xnz_core::{CallCtx, CancelToken, Error, ErrorCode, Result};

const ATTEMPT: Duration = Duration::from_millis(2500);
/// Shorter, because TCP is tried next.
const UDP_ATTEMPT: Duration = Duration::from_millis(1500);

const TYPES: &[(&str, RecordType)] = &[
    ("A", RecordType::A),
    ("AAAA", RecordType::AAAA),
    ("CNAME", RecordType::CNAME),
    ("MX", RecordType::MX),
    ("TXT", RecordType::TXT),
    ("NS", RecordType::NS),
    ("SOA", RecordType::SOA),
    ("SRV", RecordType::SRV),
    ("CAA", RecordType::CAA),
    ("PTR", RecordType::PTR),
];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Args {
    name: String,
    #[serde(default)]
    types: Vec<String>,
    #[serde(default = "default_server")]
    server: String,
}

fn default_server() -> String {
    "system".into()
}

#[derive(Debug, Serialize)]
struct Answer {
    #[serde(rename = "type")]
    kind: String,
    /// `NOERROR`, `NXDOMAIN`, `SERVFAIL`, ...; absent when no server answered.
    rcode: Option<String>,
    records: Vec<Entry>,
    ms: Option<f64>,
    server: Option<IpAddr>,
    authoritative: bool,
    tcp: bool,
    error: Option<Error>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
struct Entry {
    name: String,
    /// May differ from the type asked for: a CNAME on the way to an address, for instance.
    #[serde(rename = "type")]
    kind: String,
    ttl: u32,
    value: String,
    /// MX preference or SRV priority.
    #[serde(skip_serializing_if = "Option::is_none")]
    priority: Option<u16>,
}

pub fn call(ctx: &CallCtx, args: Value) -> Result<Value> {
    let a: Args = serde_json::from_value(args)?;
    let servers = servers(&a.server)?;
    let host = host_of(&a.name).map_err(|e| Error::param("name", e.detail))?;
    let invalid = |e: hickory_proto::ProtoError| Error::param("name", e.to_string());
    let (name, types) = match host.parse::<IpAddr>() {
        Ok(ip) => (Name::from(ip), vec![("PTR", RecordType::PTR)]),
        Err(_) => (Name::from_ascii(&host).map_err(invalid)?, wanted(&a.types)?),
    };
    let mut name = name;
    name.set_fqdn(true);
    (ctx.progress)(
        json!({ "type": "asking", "server": servers[0].ip(), "types": types.iter().map(|t| t.0).collect::<Vec<_>>() }),
    );
    let answers = std::thread::scope(|s| {
        let threads: Vec<_> = types
            .iter()
            .map(|&(label, kind)| {
                let (servers, name) = (&servers, &name);
                s.spawn(move || {
                    let answer = ask_any(&ctx.cancel, servers, name, label, kind);
                    (ctx.progress)(json!({ "type": "answer", "answer": answer }));
                    answer
                })
            })
            .collect();
        threads.into_iter().map(|t| t.join().map_err(|_| Error::internal("worker panicked"))).collect::<Result<Vec<_>>>()
    })?;
    ctx.cancel.check()?;
    // One error is more useful than ten copies of it.
    if let Some(e) = answers.iter().all(|a| a.error.is_some()).then(|| answers.first().and_then(|a| a.error.clone())).flatten() {
        return Err(e);
    }
    Ok(json!({ "name": name.to_utf8().trim_end_matches('.'), "answers": answers }))
}

fn wanted(types: &[String]) -> Result<Vec<(&'static str, RecordType)>> {
    if types.is_empty() {
        return Ok(TYPES.iter().copied().filter(|t| ["A", "AAAA", "CNAME", "MX", "TXT", "NS"].contains(&t.0)).collect());
    }
    let mut out: Vec<(&'static str, RecordType)> = vec![];
    for t in types {
        let known = TYPES.iter().find(|k| k.0.eq_ignore_ascii_case(t.trim()));
        let known = known.ok_or_else(|| Error::param("types", format!("unknown record type `{t}`")))?;
        if !out.contains(known) {
            out.push(*known);
        }
    }
    Ok(out)
}

fn servers(choice: &str) -> Result<Vec<SocketAddr>> {
    let list = |ips: &[&str]| ips.iter().filter_map(|ip| ip.parse().ok()).map(|ip: IpAddr| SocketAddr::new(ip, 53)).collect();
    let choice = choice.trim();
    Ok(match choice {
        "system" | "" => {
            let found: Vec<SocketAddr> =
                interfaces::system_dns()?.into_iter().map(|ip| SocketAddr::new(ip, 53)).take(4).collect();
            if found.is_empty() {
                return Err(Error::new(ErrorCode::Network, "this computer has no DNS server configured"));
            }
            found
        }
        "cloudflare" => list(&["1.1.1.1", "1.0.0.1", "2606:4700:4700::1111"]),
        "google" => list(&["8.8.8.8", "8.8.4.4", "2001:4860:4860::8888"]),
        "quad9" => list(&["9.9.9.9", "149.112.112.112", "2620:fe::fe"]),
        custom => {
            let ip = custom.parse::<IpAddr>().map(|ip| SocketAddr::new(ip, 53));
            let addr = ip.or_else(|_| custom.parse::<SocketAddr>());
            vec![addr.map_err(|_| Error::param("server", format!("`{custom}` is not an IP address")))?]
        }
    })
}

fn ask_any(cancel: &CancelToken, servers: &[SocketAddr], name: &Name, label: &str, kind: RecordType) -> Answer {
    // The first server is the one that matters; the last may be an IPv6 address this network cannot reach.
    let mut error = None;
    // UDP loses packets, so a lone server gets a second chance.
    let tries = servers.iter().chain(servers.iter().take(usize::from(servers.len() == 1)));
    for server in tries {
        let started = Instant::now();
        match ask(cancel, *server, name, kind) {
            Ok((m, tcp)) => {
                return Answer {
                    kind: label.into(),
                    rcode: Some(rcode(m.metadata.response_code)),
                    records: m.answers.iter().map(entry).collect(),
                    ms: Some(ms(started.elapsed())),
                    server: Some(server.ip()),
                    authoritative: m.metadata.authoritative,
                    tcp,
                    error: None,
                };
            }
            Err(e) => error = error.or(Some(e)),
        }
        if cancel.is_cancelled() {
            break;
        }
    }
    Answer {
        kind: label.into(),
        rcode: None,
        records: vec![],
        ms: None,
        server: None,
        authoritative: false,
        tcp: false,
        error: error.or_else(|| Some(Error::new(ErrorCode::Network, "no DNS server to ask"))),
    }
}

/// Asks over UDP, then over TCP when the answer does not fit or none came: some networks drop UDP to
/// any DNS server but their own. The flag says TCP was used.
fn ask(cancel: &CancelToken, server: SocketAddr, name: &Name, kind: RecordType) -> Result<(Message, bool)> {
    let mut query = Message::query();
    query.metadata.recursion_desired = true;
    query.add_query(Query::query(name.clone(), kind));
    let mut edns = Edns::new();
    edns.set_max_payload(1232); // stays below common path limits, so nothing gets fragmented
    query.set_edns(edns);
    let wire = query.to_vec().map_err(|e| Error::param("name", e.to_string()))?;
    match udp(cancel, server, &wire, &query) {
        Ok(reply) if !reply.metadata.truncation => Ok((reply, false)),
        Ok(_) => Ok((tcp(cancel, server, &wire, &query)?, true)),
        Err(e) if e.is_cancelled() => Err(e),
        Err(e) => tcp(cancel, server, &wire, &query).map(|m| (m, true)).map_err(|_| e),
    }
}

/// The answer to `query`, or `None` for anything else that may arrive on the socket.
fn matching(bytes: &[u8], query: &Message) -> Option<Message> {
    let m = Message::from_vec(bytes).ok()?;
    let same = |a: &Query, b: &Query| a.name == b.name && a.query_type == b.query_type && a.query_class == DNSClass::IN;
    let questions_match = match (m.queries.first(), query.queries.first()) {
        (Some(a), Some(b)) => same(a, b),
        // Some servers drop the question when refusing.
        (None, _) => m.metadata.response_code != ResponseCode::NoError,
        _ => false,
    };
    (m.metadata.id == query.metadata.id && m.metadata.message_type == MessageType::Response && questions_match).then_some(m)
}

fn waiting(e: &std::io::Error) -> bool {
    matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted)
}

fn network(e: std::io::Error) -> Error {
    let code = if waiting(&e) { ErrorCode::Timeout } else { ErrorCode::Network };
    Error::new(code, format!("the DNS server did not answer: {e}"))
}

fn udp(cancel: &CancelToken, server: SocketAddr, wire: &[u8], query: &Message) -> Result<Message> {
    let any: SocketAddr = if server.is_ipv4() { ([0, 0, 0, 0], 0).into() } else { ([0u16; 8], 0).into() };
    let socket = UdpSocket::bind(any).map_err(network)?;
    // Connecting makes the system discard packets from other senders.
    socket.connect(server).map_err(network)?;
    socket.set_read_timeout(Some(Duration::from_millis(50))).map_err(network)?;
    socket.send(wire).map_err(network)?;
    let deadline = Instant::now() + UDP_ATTEMPT;
    let mut buf = [0u8; 4096];
    while Instant::now() < deadline {
        cancel.check()?;
        match socket.recv(&mut buf) {
            Ok(n) => {
                if let Some(m) = matching(&buf[..n], query) {
                    return Ok(m);
                }
            }
            Err(e) if waiting(&e) => {}
            Err(e) => return Err(network(e)),
        }
    }
    Err(Error::new(ErrorCode::Timeout, format!("no answer from the DNS server in {} s", UDP_ATTEMPT.as_secs_f32())))
}

fn tcp(cancel: &CancelToken, server: SocketAddr, wire: &[u8], query: &Message) -> Result<Message> {
    let mut stream = TcpStream::connect_timeout(&server, ATTEMPT).map_err(network)?;
    stream.set_read_timeout(Some(Duration::from_millis(50))).map_err(network)?;
    stream.set_write_timeout(Some(ATTEMPT)).map_err(network)?;
    stream.write_all(&[&(wire.len() as u16).to_be_bytes(), wire].concat()).map_err(network)?;
    let deadline = Instant::now() + ATTEMPT;
    let mut data = vec![];
    let mut buf = [0u8; 8192];
    while Instant::now() < deadline {
        cancel.check()?;
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => data.extend(&buf[..n]),
            Err(e) if waiting(&e) => {}
            Err(e) => return Err(network(e)),
        }
        // The two-byte length prefix also bounds how much is ever kept.
        if let Some((len, body)) = data.split_first_chunk::<2>() {
            let len = usize::from(u16::from_be_bytes(*len));
            if let Some(body) = body.get(..len) {
                return matching(body, query)
                    .ok_or_else(|| Error::new(ErrorCode::Network, "the DNS server sent a malformed answer"));
            }
        }
    }
    Err(Error::new(ErrorCode::Timeout, "the DNS server did not finish its answer"))
}

fn rcode(c: ResponseCode) -> String {
    match c {
        ResponseCode::NoError => "NOERROR".into(),
        ResponseCode::FormErr => "FORMERR".into(),
        ResponseCode::ServFail => "SERVFAIL".into(),
        ResponseCode::NXDomain => "NXDOMAIN".into(),
        ResponseCode::NotImp => "NOTIMP".into(),
        ResponseCode::Refused => "REFUSED".into(),
        other => format!("RCODE{}", u16::from(other)),
    }
}

fn plain(name: &Name) -> String {
    let s = name.to_utf8();
    if s.len() > 1 { s.trim_end_matches('.').into() } else { s }
}

fn entry(r: &Record) -> Entry {
    // TXT and CAA carry arbitrary bytes.
    let text = |b: &[u8]| String::from_utf8_lossy(b).chars().filter(|c| !c.is_control()).collect::<String>();
    let mut priority = None;
    let value = match &r.data {
        RData::A(a) => a.0.to_string(),
        RData::AAAA(a) => a.0.to_string(),
        RData::CNAME(n) => plain(&n.0),
        RData::NS(n) => plain(&n.0),
        RData::PTR(n) => plain(&n.0),
        RData::MX(m) => {
            priority = Some(m.preference);
            plain(&m.exchange)
        }
        // Long texts are split in chunks on the wire; the pieces belong together.
        RData::TXT(t) => t.txt_data.iter().map(|part| text(part)).collect(),
        RData::SRV(s) => {
            priority = Some(s.priority);
            format!("{}:{} weight={}", plain(&s.target), s.port, s.weight)
        }
        RData::SOA(s) => format!(
            "{} {} serial={} refresh={} retry={} expire={} minimum={}",
            plain(&s.mname),
            plain(&s.rname),
            s.serial,
            s.refresh,
            s.retry,
            s.expire,
            s.minimum
        ),
        RData::CAA(c) => format!("{} {} \"{}\"", u8::from(c.issuer_critical) << 7, text(c.tag.as_bytes()), text(&c.value)),
        other => other.to_string(),
    };
    Entry { name: plain(&r.name), kind: r.record_type().to_string(), ttl: r.ttl, value, priority }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hickory_proto::rr::rdata::{A, CNAME, MX, PTR, TXT};
    use std::net::TcpListener;
    use xnz_core::Env;

    /// A DNS server on 127.0.0.1 answering over UDP and TCP on the same port.
    fn server(respond: impl Fn(&Message, bool) -> Option<Message> + Send + Sync + 'static) -> SocketAddr {
        let respond = std::sync::Arc::new(respond);
        let tcp = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = tcp.local_addr().unwrap();
        let udp = UdpSocket::bind(addr).unwrap();
        let r = respond.clone();
        std::thread::spawn(move || {
            let mut buf = [0; 2048];
            while let Ok((n, from)) = udp.recv_from(&mut buf) {
                let q = Message::from_vec(&buf[..n]).unwrap();
                udp.send_to(b"noise that must be ignored", from).unwrap();
                let mut wrong_id = Message::response(q.metadata.id.wrapping_add(1), q.metadata.op_code);
                wrong_id.add_queries(q.queries.clone());
                udp.send_to(&wrong_id.to_vec().unwrap(), from).unwrap();
                if let Some(m) = r(&q, false) {
                    udp.send_to(&m.to_vec().unwrap(), from).unwrap();
                }
            }
        });
        std::thread::spawn(move || {
            for mut s in tcp.incoming().flatten() {
                let mut len = [0; 2];
                s.read_exact(&mut len).unwrap();
                let mut buf = vec![0; u16::from_be_bytes(len).into()];
                s.read_exact(&mut buf).unwrap();
                let Some(out) = respond(&Message::from_vec(&buf).unwrap(), true) else { continue };
                let out = out.to_vec().unwrap();
                // In two pieces, as real networks do.
                let framed = [&(out.len() as u16).to_be_bytes(), out.as_slice()].concat();
                s.write_all(&framed[..1]).unwrap();
                std::thread::sleep(Duration::from_millis(80));
                s.write_all(&framed[1..]).unwrap();
            }
        });
        addr
    }

    fn reply_to(q: &Message, answers: Vec<Record>) -> Message {
        let mut m = Message::response(q.metadata.id, q.metadata.op_code);
        m.add_queries(q.queries.clone());
        m.insert_answers(answers);
        m
    }

    fn name(s: &str) -> Name {
        Name::from_utf8(s).unwrap()
    }

    fn lookup(addr: SocketAddr, name: &str, types: &[&str]) -> Result<Value> {
        let env = Env::at("unused");
        call(&CallCtx::standalone(&env), json!({"name": name, "types": types, "server": addr.to_string()}))
    }

    #[test]
    fn records_of_every_shape() {
        let addr = server(|q, _| {
            let n = q.queries[0].name.clone();
            Some(match q.queries[0].query_type {
                RecordType::A => reply_to(
                    q,
                    vec![
                        Record::from_rdata(n, 60, RData::CNAME(CNAME(name("real.example.test.")))),
                        Record::from_rdata(name("real.example.test."), 30, RData::A(A("192.0.2.1".parse().unwrap()))),
                    ],
                ),
                RecordType::MX => reply_to(q, vec![Record::from_rdata(n, 5, RData::MX(MX::new(10, name("mail.example.test."))))]),
                RecordType::TXT => reply_to(
                    q,
                    vec![Record::from_rdata(
                        n,
                        5,
                        RData::TXT(TXT::try_new(["v=spf1 ", "olá -all"].map(str::as_bytes).into_iter()).unwrap()),
                    )],
                ),
                _ => {
                    let mut m = reply_to(q, vec![]);
                    m.metadata.response_code = ResponseCode::NXDomain;
                    m
                }
            })
        });
        let r = lookup(addr, "https://www.example.test/page", &["a", "MX", "TXT", "AAAA"]).unwrap();
        assert_eq!(r["name"], "www.example.test");
        let a = &r["answers"][0];
        assert_eq!((&a["type"], &a["rcode"], &a["server"]), (&json!("A"), &json!("NOERROR"), &json!("127.0.0.1")));
        assert_eq!(
            a["records"][0],
            json!({"name": "www.example.test", "type": "CNAME", "ttl": 60, "value": "real.example.test"})
        );
        assert_eq!(a["records"][1], json!({"name": "real.example.test", "type": "A", "ttl": 30, "value": "192.0.2.1"}));
        assert_eq!(
            (&r["answers"][1]["records"][0]["priority"], &r["answers"][1]["records"][0]["value"]),
            (&json!(10), &json!("mail.example.test"))
        );
        assert_eq!(r["answers"][2]["records"][0]["value"], "v=spf1 olá -all");
        assert_eq!((&r["answers"][3]["rcode"], &r["answers"][3]["error"]), (&json!("NXDOMAIN"), &Value::Null));
    }

    #[test]
    fn addresses_are_looked_up_in_reverse() {
        let addr = server(|q, _| {
            assert_eq!(q.queries[0].name.to_ascii(), "1.2.0.192.in-addr.arpa.");
            Some(reply_to(q, vec![Record::from_rdata(q.queries[0].name.clone(), 9, RData::PTR(PTR(name("host.example.test."))))]))
        });
        let r = lookup(addr, "192.0.2.1", &["MX"]).unwrap();
        assert_eq!(
            (&r["answers"][0]["type"], &r["answers"][0]["records"][0]["value"]),
            (&json!("PTR"), &json!("host.example.test"))
        );
    }

    #[test]
    fn large_answers_move_to_tcp() {
        let addr = server(|q, tcp| {
            if !tcp {
                return Some(reply_to(q, vec![]).truncate()).map(|mut m| {
                    m.metadata.message_type = MessageType::Response;
                    m
                });
            }
            let many =
                (0..200).map(|i| Record::from_rdata(q.queries[0].name.clone(), 1, RData::A(A::new(192, 0, 2, i)))).collect();
            Some(reply_to(q, many))
        });
        let r = lookup(addr, "big.example.test", &["A"]).unwrap();
        assert_eq!((&r["answers"][0]["tcp"], r["answers"][0]["records"].as_array().unwrap().len()), (&json!(true), 200));
    }

    #[test]
    fn blocked_udp_moves_to_tcp() {
        let addr = server(|q, tcp| {
            tcp.then(|| reply_to(q, vec![Record::from_rdata(q.queries[0].name.clone(), 1, RData::A(A::new(192, 0, 2, 7)))]))
        });
        let r = lookup(addr, "example.test", &["A"]).unwrap();
        assert_eq!((&r["answers"][0]["tcp"], &r["answers"][0]["records"][0]["value"]), (&json!(true), &json!("192.0.2.7")));
    }

    #[test]
    fn a_silent_server_times_out() {
        let addr = server(|_, _| None);
        let e = lookup(addr, "example.test", &["A"]).unwrap_err();
        assert_eq!(e.code, ErrorCode::Timeout);
    }

    #[test]
    fn bad_arguments() {
        let addr: SocketAddr = "127.0.0.1:9".parse().unwrap();
        assert_eq!(lookup(addr, "a b", &["A"]).unwrap_err().param.as_deref(), Some("name"));
        assert_eq!(lookup(addr, "a.test", &["ANY"]).unwrap_err().param.as_deref(), Some("types"));
        assert_eq!(servers("dns.example").unwrap_err().param.as_deref(), Some("server"));
        assert_eq!(servers("cloudflare").unwrap()[0].to_string(), "1.1.1.1:53");
        assert_eq!(servers("::1").unwrap()[0].port(), 53);
    }
}
