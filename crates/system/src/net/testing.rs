//! Local servers for tests: nothing here reaches beyond 127.0.0.1.

use super::client::{Client, Options};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::{RootCertStore, ServerConfig, ServerConnection, StreamOwned};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::time::Duration;

fn options() -> Options {
    Options::quick(Duration::from_secs(20))
}

pub fn client() -> Client {
    Client::new(options()).unwrap()
}

pub fn client_trusting(root: CertificateDer<'static>) -> Client {
    let mut roots = RootCertStore::empty();
    roots.add(root).unwrap();
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let verifier =
        rustls::client::WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider.clone()).build().unwrap();
    Client::with_verifier(options(), provider, verifier).unwrap()
}

pub fn answer(status: &str, headers: &[(&str, &str)], body: &[u8]) -> Vec<u8> {
    let mut out = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n", body.len()).into_bytes();
    for (k, v) in headers {
        out.extend(format!("{k}: {v}\r\n").bytes());
    }
    out.extend(b"\r\n");
    out.extend(body);
    out
}

fn serve(stream: &mut (impl Read + Write), respond: &impl Fn(&str, &str) -> Vec<u8>) {
    let mut request = vec![];
    let mut buf = [0u8; 4096];
    while !request.windows(4).any(|w| w == b"\r\n\r\n") {
        match stream.read(&mut buf) {
            Ok(n) if n > 0 => request.extend(&buf[..n]),
            _ => return,
        }
    }
    let request = String::from_utf8_lossy(&request).into_owned();
    let path = request.split(' ').nth(1).unwrap_or_default();
    let _ = stream.write_all(&respond(path, &request));
    let _ = stream.flush();
}

/// Serves until the test process ends. `respond` gets the path and the raw request.
pub fn http(respond: impl Fn(&str, &str) -> Vec<u8> + Send + Sync + 'static) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let respond = Arc::new(respond);
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let respond = respond.clone();
            std::thread::spawn(move || {
                serve(&mut stream, &*respond);
                let _ = stream.shutdown(std::net::Shutdown::Write);
                // Closing with unread input would reset the connection and lose the answer.
                let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
                let _ = stream.read(&mut [0; 1024]);
            });
        }
    });
    base
}

pub fn https(respond: impl Fn(&str, &str) -> Vec<u8> + Send + Sync + 'static) -> (String, CertificateDer<'static>) {
    let key = rcgen::KeyPair::generate().unwrap();
    let mut params = rcgen::CertificateParams::new(vec!["127.0.0.1".into(), "localhost".into()]).unwrap();
    params.distinguished_name = rcgen::DistinguishedName::new();
    params.distinguished_name.push(rcgen::DnType::CommonName, "servidor");
    params.distinguished_name.push(rcgen::DnType::OrganizationName, "Ação Ltda");
    params.not_before = rcgen::date_time_ymd(2024, 1, 1);
    params.not_after = rcgen::date_time_ymd(2040, 1, 1);
    let cert = params.self_signed(&key).unwrap().der().clone();
    let config = ServerConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![cert.clone()], PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der())))
        .unwrap();
    let config = Arc::new(config);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("https://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for sock in listener.incoming().flatten() {
            let mut tls = StreamOwned { conn: ServerConnection::new(config.clone()).unwrap(), sock };
            serve(&mut tls, &respond);
            tls.conn.send_close_notify();
            let _ = tls.flush();
        }
    });
    (base, cert)
}
