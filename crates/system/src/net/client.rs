//! HTTP client shared by every tool that needs one: a user agent that says nothing about the user,
//! the operating system's certificate store and proxy, limits everywhere, and a trace of what
//! happened on the wire.

use super::x509::{self, CertInfo};
use super::{USER_AGENT, blocking, ms};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, ClientConnection, DigitallySignedStruct, SignatureScheme, StreamOwned};
use serde::Serialize;
use std::fmt;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use ureq::config::Config;
use ureq::http::{Response, Uri};
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{
    Buffers, ConnectProxyConnector, ConnectionDetails, Connector, Either, LazyBuffers, NextTimeout, SocksConnector, TcpConnector,
    Transport, TransportAdapter,
};
use ureq::{Agent, Body};
use xnz_core::{CancelToken, Error, ErrorCode, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    #[default]
    Dns,
    Connect,
    Tls,
    Http,
}

#[derive(Debug, Clone, Serialize)]
pub struct TlsInfo {
    pub version: Option<String>,
    pub cipher: Option<String>,
    pub certificate: Option<CertInfo>,
    pub trusted: bool,
    /// Why the operating system rejected the certificate.
    pub problem: Option<String>,
}

/// How far the latest connection got and how long each part took.
#[derive(Debug, Clone, Default)]
pub struct Trace {
    pub stage: Stage,
    pub dns_ms: Option<f64>,
    pub connect_ms: Option<f64>,
    pub tls_ms: Option<f64>,
    pub tls: Option<TlsInfo>,
}

pub type SharedTrace = Arc<Mutex<Trace>>;

fn lock(t: &SharedTrace) -> MutexGuard<'_, Trace> {
    t.lock().unwrap_or_else(PoisonError::into_inner)
}

pub struct Options {
    /// For everything together; long downloads rely on `idle` instead.
    pub total: Option<Duration>,
    pub connect: Duration,
    /// Longest silence while reading.
    pub idle: Duration,
    pub redirects: u32,
}

impl Options {
    pub fn quick(total: Duration) -> Self {
        Self { total: Some(total), connect: total.min(Duration::from_secs(10)), idle: total, redirects: 0 }
    }
}

#[derive(Clone)]
pub struct Client {
    agent: Agent,
    trace: SharedTrace,
}

impl Client {
    pub fn new(o: Options) -> Result<Self> {
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let verifier = rustls_platform_verifier::Verifier::new(provider.clone()).map_err(Error::internal)?;
        Self::with_verifier(o, provider, Arc::new(verifier))
    }

    pub(crate) fn with_verifier(o: Options, provider: Arc<CryptoProvider>, inner: Arc<dyn ServerCertVerifier>) -> Result<Self> {
        let trace = SharedTrace::default();
        let mut tls = ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(Error::internal)?
            // Not a bypass: `Recorder` returns the verdict of the wrapped verifier unchanged.
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(Recorder { inner, trace: trace.clone() }))
            .with_no_client_auth();
        tls.alpn_protocols = vec![b"http/1.1".to_vec()];
        let config = Agent::config_builder()
            .user_agent(USER_AGENT)
            .http_status_as_error(false)
            .max_redirects(o.redirects)
            .max_redirects_will_error(false)
            .max_idle_connections(0)
            .max_response_header_size(256 * 1024)
            .timeout_global(o.total)
            .timeout_per_read(Some(o.idle))
            .timeout_resolve(Some(o.connect))
            .timeout_connect(Some(o.connect))
            .build();
        let connector =
            ().chain(SocksConnector::default())
                .chain(ConnectProxyConnector::default())
                .chain(TimedTcp { inner: TcpConnector::default(), trace: trace.clone() })
                .chain(Tls { config: Arc::new(tls), trace: trace.clone() });
        let resolver = TimedResolver { inner: DefaultResolver::default(), trace: trace.clone() };
        Ok(Self { agent: Agent::with_parts(config, connector, resolver), trace })
    }

    pub fn agent(&self) -> &Agent {
        &self.agent
    }

    pub fn trace(&self) -> Trace {
        lock(&self.trace).clone()
    }

    /// Runs `f` with the agent on another thread. Cancelling closes the sockets it is using.
    pub fn run<T: Send + 'static>(
        &self,
        cancel: &CancelToken,
        limit: Duration,
        f: impl FnOnce(&Agent) -> Result<T, ureq::Error> + Send + 'static,
    ) -> Result<T> {
        *lock(&self.trace) = Trace::default();
        let agent = self.agent.clone();
        match blocking(cancel, limit + Duration::from_secs(2), move || f(&agent)) {
            Ok(done) => done.map_err(|e| explain(&e)),
            Err(e) => {
                self.agent.clone().shutdown();
                Err(e)
            }
        }
    }
}

pub fn explain(e: &ureq::Error) -> Error {
    let code = match e {
        ureq::Error::Timeout(_) => ErrorCode::Timeout,
        ureq::Error::BadUri(_) | ureq::Error::Http(_) => ErrorCode::InvalidInput,
        ureq::Error::Io(io) if io.kind() == std::io::ErrorKind::TimedOut => ErrorCode::Timeout,
        _ => ErrorCode::Network,
    };
    Error::new(code, e.to_string())
}

/// Reads at most `limit` bytes; the flag says whether there was more.
pub fn read_limited(body: &mut Body, limit: usize) -> std::io::Result<(Vec<u8>, bool)> {
    let mut out = vec![];
    body.as_reader().take(limit as u64 + 1).read_to_end(&mut out)?;
    let more = out.len() > limit;
    out.truncate(limit);
    Ok((out, more))
}

pub fn header<'a>(r: &'a Response<Body>, name: &str) -> Option<&'a str> {
    r.headers().get(name).and_then(|v| v.to_str().ok())
}

#[derive(Debug)]
struct TimedResolver {
    inner: DefaultResolver,
    trace: SharedTrace,
}

impl Resolver for TimedResolver {
    fn resolve(&self, uri: &Uri, config: &Config, timeout: NextTimeout) -> Result<ResolvedSocketAddrs, ureq::Error> {
        lock(&self.trace).stage = Stage::Dns;
        let started = Instant::now();
        let mut found = self.inner.resolve(uri, config, timeout)?;
        // Many homes have IPv6 addresses but no working IPv6 route; trying IPv4 first avoids a long
        // wait on every connection there.
        found.sort_by_key(|a| a.is_ipv6());
        lock(&self.trace).dns_ms = Some(ms(started.elapsed()));
        Ok(found)
    }
}

struct TimedTcp {
    inner: TcpConnector,
    trace: SharedTrace,
}

impl fmt::Debug for TimedTcp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("TimedTcp")
    }
}

impl<In: Transport> Connector<In> for TimedTcp {
    type Out = <TcpConnector as Connector<In>>::Out;

    fn connect(&self, details: &ConnectionDetails, chained: Option<In>) -> Result<Option<Self::Out>, ureq::Error> {
        lock(&self.trace).stage = Stage::Connect;
        let started = Instant::now();
        let out = self.inner.connect(details, chained)?;
        let mut t = lock(&self.trace);
        t.connect_ms = Some(ms(started.elapsed()));
        t.stage = Stage::Http;
        Ok(out)
    }
}

struct Tls {
    config: Arc<ClientConfig>,
    trace: SharedTrace,
}

impl fmt::Debug for Tls {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Tls")
    }
}

impl<In: Transport> Connector<In> for Tls {
    type Out = Either<In, TlsTransport>;

    fn connect(&self, details: &ConnectionDetails, chained: Option<In>) -> Result<Option<Self::Out>, ureq::Error> {
        let Some(transport) = chained else { return Ok(None) };
        if !details.needs_tls() || transport.is_tls() {
            return Ok(Some(Either::A(transport)));
        }
        lock(&self.trace).stage = Stage::Tls;
        let started = Instant::now();
        let host = details.uri.host().unwrap_or_default().trim_start_matches('[').trim_end_matches(']');
        let name = ServerName::try_from(host.to_string()).map_err(|_| ureq::Error::Tls("invalid server name"))?;
        let mut conn = ClientConnection::new(self.config.clone(), name).map_err(|e| ureq::Error::Other(Box::new(e)))?;
        let mut sock = TransportAdapter::new(transport.boxed(), details.current_time.clone());
        sock.set_timeout(details.timeout);
        while conn.is_handshaking() {
            conn.complete_io(&mut sock)?;
        }
        let mut t = lock(&self.trace);
        t.tls_ms = Some(ms(started.elapsed()));
        t.stage = Stage::Http;
        if let Some(info) = &mut t.tls {
            info.version = conn.protocol_version().map(|v| {
                let s = format!("{v:?}");
                s.strip_prefix("TLSv").map_or(s.clone(), |v| format!("TLS {}", v.replace('_', ".")))
            });
            info.cipher = conn.negotiated_cipher_suite().map(|c| format!("{:?}", c.suite()));
        }
        drop(t);
        let buffers = LazyBuffers::new(details.config.input_buffer_size(), details.config.output_buffer_size());
        Ok(Some(Either::B(TlsTransport { buffers, stream: StreamOwned { conn, sock } })))
    }
}

struct TlsTransport {
    buffers: LazyBuffers,
    stream: StreamOwned<ClientConnection, TransportAdapter>,
}

impl fmt::Debug for TlsTransport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("TlsTransport")
    }
}

impl Transport for TlsTransport {
    fn buffers(&mut self) -> &mut dyn Buffers {
        &mut self.buffers
    }
    fn transmit_output(&mut self, amount: usize, timeout: NextTimeout) -> Result<(), ureq::Error> {
        self.stream.sock.set_timeout(timeout);
        self.stream.write_all(&self.buffers.output()[..amount])?;
        Ok(())
    }
    fn await_input(&mut self, timeout: NextTimeout) -> Result<bool, ureq::Error> {
        self.stream.sock.set_timeout(timeout);
        let n = self.stream.read(self.buffers.input_append_buf())?;
        self.buffers.input_appended(n);
        Ok(n > 0)
    }
    fn is_open(&mut self) -> bool {
        self.stream.sock.get_mut().is_open()
    }
    fn is_tls(&self) -> bool {
        true
    }
}

/// Notes which certificate was presented, then lets the real verifier decide.
#[derive(Debug)]
struct Recorder {
    inner: Arc<dyn ServerCertVerifier>,
    trace: SharedTrace,
}

impl ServerCertVerifier for Recorder {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let verdict = self.inner.verify_server_cert(end_entity, intermediates, server_name, ocsp, now);
        lock(&self.trace).tls = Some(TlsInfo {
            version: None,
            cipher: None,
            certificate: x509::parse(end_entity),
            trusted: verdict.is_ok(),
            problem: verdict.as_ref().err().map(ToString::to_string),
        });
        verdict
    }
    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.inner.verify_tls12_signature(message, cert, dss)
    }
    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.inner.verify_tls13_signature(message, cert, dss)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.inner.supported_verify_schemes()
    }
}
