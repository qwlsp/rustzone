use super::*;
use std::collections::HashSet;
use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::pin::Pin;
use std::sync::Condvar;
use std::task::{Context as TaskContext, Poll, Waker};
use std::time::Instant;
use ureq::unversioned::{
    resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver},
    transport::{DefaultConnector, NextTimeout, time::Duration as TimeoutDuration},
};

const DNS_TTL: Duration = Duration::from_secs(120);
const IP_PENALTY_TTL: Duration = Duration::from_secs(60);

#[derive(Debug, Default)]
struct DnsState {
    entries: HashMap<String, (Instant, Vec<SocketAddr>)>,
    in_flight: HashSet<String>,
    penalized: HashMap<IpAddr, Instant>,
}

impl DnsState {
    fn sorted_addrs(&mut self, addrs: &[SocketAddr]) -> Vec<SocketAddr> {
        let now = Instant::now();
        self.penalized.retain(|_, until| *until > now);
        let mut out = addrs.to_vec();
        // Keep healthy IPs first; within the same health bucket prefer IPv4 over IPv6
        // when IPv6 is unroutable, while preserving DNS order otherwise.
        out.sort_by_key(|addr| {
            let penalized = self.penalized.contains_key(&addr.ip());
            (penalized, addr.is_ipv6())
        });
        out
    }

    fn record_failure(&mut self, key: &str) {
        let now = Instant::now();
        self.penalized.retain(|_, until| *until > now);
        let Some((_, addrs)) = self.entries.get(key).cloned() else {
            return;
        };
        let ordered = self.sorted_addrs(&addrs);
        // Demote the primary IP we just failed on so the immediate retry tries the next IP.
        if let Some(first) = ordered.first() {
            self.penalized
                .entry(first.ip())
                .or_insert(now + IP_PENALTY_TTL);
        }
        // If every cached IP for this host is penalized, drop the entry to force a fresh lookup.
        if addrs.iter().all(|a| self.penalized.contains_key(&a.ip())) {
            self.entries.remove(key);
        }
    }
}

#[derive(Debug, Default, Clone)]
struct Dns(Arc<Mutex<DnsState>>, Arc<Condvar>);
static RESOLVER: std::sync::LazyLock<Dns> = std::sync::LazyLock::new(Dns::default);

fn host_dns_key(host: &str) -> String {
    format!("host://{host}")
}

/// Demotes the primary IP for `url` for 60 s so the next retry immediately fails over
/// to a healthy peer IP (e.g., when one AWS ELB node drops SYNs).
pub(super) fn record_host_failure(url: &url::Url) {
    let Some(host) = url.host_str() else {
        return;
    };
    let mut st = RESOLVER.0.lock().unwrap_or_else(|e| e.into_inner());
    st.record_failure(&host_dns_key(host));
}

impl Dns {
    fn resolve_host(&self, host: &str) -> std::io::Result<Vec<SocketAddr>> {
        let key = host_dns_key(host);
        let started = Instant::now();
        let mut waited = false;
        {
            let mut st = self.0.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if let Some((t, addrs)) = st.entries.get(&key).cloned()
                    && t.elapsed() < DNS_TTL
                {
                    if waited {
                        bench::record_dns_coalesced(started.elapsed());
                    } else {
                        bench::record_dns_hit();
                    }
                    return Ok(st.sorted_addrs(&addrs));
                }
                if !st.in_flight.contains(&key) {
                    st.in_flight.insert(key.clone());
                    break;
                }
                waited = true;
                st = self.1.wait(st).unwrap_or_else(|e| e.into_inner());
            }
        }
        struct InFlightGuard<'a> {
            dns: &'a Dns,
            key: String,
            armed: bool,
        }
        impl Drop for InFlightGuard<'_> {
            fn drop(&mut self) {
                if self.armed {
                    let mut st = self.dns.0.lock().unwrap_or_else(|e| e.into_inner());
                    st.in_flight.remove(&self.key);
                    self.dns.1.notify_all();
                }
            }
        }
        let mut guard = InFlightGuard {
            dns: self,
            key: key.clone(),
            armed: true,
        };
        let cold_start = Instant::now();
        let result = (host, 0u16)
            .to_socket_addrs()
            .map(|iter| iter.collect::<Vec<_>>());
        bench::record_dns_cold(cold_start.elapsed());
        let mut st = self.0.lock().unwrap_or_else(|e| e.into_inner());
        st.in_flight.remove(&key);
        guard.armed = false;
        let out = match result {
            Ok(addrs) if !addrs.is_empty() => {
                if st.entries.len() >= 32 {
                    st.entries.retain(|_, (t, _)| t.elapsed() < DNS_TTL);
                    if st.entries.len() >= 32
                        && let Some(oldest) = st
                            .entries
                            .iter()
                            .min_by_key(|(_, (t, _))| *t)
                            .map(|(k, _)| k.clone())
                    {
                        st.entries.remove(&oldest);
                    }
                }
                st.entries.insert(key, (Instant::now(), addrs.clone()));
                Ok(st.sorted_addrs(&addrs))
            }
            Ok(_) => Err(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "DNS returned no addresses",
            )),
            Err(e) => Err(e),
        };
        self.1.notify_all();
        out
    }
}

impl Resolver for Dns {
    fn resolve(
        &self,
        uri: &ureq::http::Uri,
        config: &ureq::config::Config,
        mut timeout: NextTimeout,
    ) -> std::result::Result<ResolvedSocketAddrs, ureq::Error> {
        let _span = crate::prof_span!("net::dns_resolve");
        let scheme = uri.scheme_str().unwrap_or("");
        let host = uri.host().unwrap_or("");
        let port = uri
            .port_u16()
            .unwrap_or(if scheme == "http" { 80 } else { 443 });
        let key = host_dns_key(host);
        let started = Instant::now();
        let budget = timeout.after;
        let mut waited = false;
        {
            let mut st = self.0.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if let Some((t, addrs)) = st.entries.get(&key).cloned()
                    && t.elapsed() < DNS_TTL
                {
                    if waited {
                        bench::record_dns_coalesced(started.elapsed());
                    } else {
                        bench::record_dns_hit();
                    }
                    let sorted = st.sorted_addrs(&addrs);
                    let mut out = self.empty();
                    for mut a in sorted {
                        if out.len() < 16 {
                            a.set_port(port);
                            out.push(a);
                        }
                    }
                    return Ok(out);
                }
                // A quiz can have less time left than the background request resolving this host.
                if let TimeoutDuration::Exact(limit) = budget {
                    let remaining = limit.saturating_sub(started.elapsed());
                    if remaining.is_zero() {
                        return Err(ureq::Error::Timeout(timeout.reason));
                    }
                    timeout.after = remaining.into();
                }
                if !st.in_flight.contains(&key) {
                    st.in_flight.insert(key.clone());
                    break;
                }
                waited = true;
                st = match timeout.after {
                    TimeoutDuration::Exact(remaining) => {
                        self.1.wait_timeout(st, remaining).unwrap().0
                    }
                    TimeoutDuration::NotHappening => self.1.wait(st).unwrap(),
                };
            }
        }
        struct InFlightGuard<'a> {
            dns: &'a Dns,
            key: String,
            armed: bool,
        }
        impl Drop for InFlightGuard<'_> {
            fn drop(&mut self) {
                if self.armed {
                    let mut st = self.dns.0.lock().unwrap_or_else(|e| e.into_inner());
                    st.in_flight.remove(&self.key);
                    self.dns.1.notify_all();
                }
            }
        }
        let mut guard = InFlightGuard {
            dns: self,
            key: key.clone(),
            armed: true,
        };
        let cold_start = Instant::now();
        let result = DefaultResolver::default().resolve(uri, config, timeout);
        bench::record_dns_cold(cold_start.elapsed());
        let mut st = self.0.lock().unwrap_or_else(|e| e.into_inner());
        st.in_flight.remove(&key);
        guard.armed = false;
        let result = match result {
            Ok(addrs) => {
                let vec: Vec<SocketAddr> = addrs
                    .iter()
                    .copied()
                    .map(|mut a| {
                        a.set_port(0);
                        a
                    })
                    .collect();
                if st.entries.len() >= 32 {
                    st.entries.retain(|_, (t, _)| t.elapsed() < DNS_TTL);
                    if st.entries.len() >= 32
                        && let Some(oldest) = st
                            .entries
                            .iter()
                            .min_by_key(|(_, (t, _))| *t)
                            .map(|(k, _)| k.clone())
                    {
                        st.entries.remove(&oldest);
                    }
                }
                st.entries.insert(key, (Instant::now(), vec.clone()));
                let sorted = st.sorted_addrs(&vec);
                let mut out = self.empty();
                for mut a in sorted {
                    if out.len() < 16 {
                        a.set_port(port);
                        out.push(a);
                    }
                }
                Ok(out)
            }
            Err(e) => Err(e),
        };
        self.1.notify_all();
        result
    }
}

struct ReqwestDns;

type DnsFutureState = Arc<Mutex<(Option<std::io::Result<Vec<SocketAddr>>>, Option<Waker>)>>;

struct DnsResolveFuture {
    state: DnsFutureState,
}

impl std::future::Future for DnsResolveFuture {
    type Output =
        std::result::Result<reqwest::dns::Addrs, Box<dyn std::error::Error + Send + Sync>>;

    fn poll(self: Pin<&mut Self>, cx: &mut TaskContext<'_>) -> Poll<Self::Output> {
        let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(res) = g.0.take() {
            Poll::Ready(match res {
                Ok(addrs) => Ok(Box::new(addrs.into_iter())),
                Err(e) => Err(Box::new(e)),
            })
        } else {
            g.1 = Some(cx.waker().clone());
            Poll::Pending
        }
    }
}

impl reqwest::dns::Resolve for ReqwestDns {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_owned();
        // Fast path: cache hit without spawning or blocking.
        {
            let key = host_dns_key(&host);
            let mut st = RESOLVER.0.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((t, addrs)) = st.entries.get(&key).cloned()
                && t.elapsed() < DNS_TTL
            {
                bench::record_dns_hit();
                let sorted = st.sorted_addrs(&addrs);
                return Box::pin(std::future::ready(Ok(
                    Box::new(sorted.into_iter()) as reqwest::dns::Addrs
                )));
            }
        }
        static DNS_POOL: OnceLock<crate::fetch::Pool> = OnceLock::new();
        let state: DnsFutureState = Arc::new(Mutex::new((None, None)));
        let state_bg = state.clone();
        DNS_POOL
            .get_or_init(|| crate::fetch::Pool::io(4))
            .submit(move || {
                let res = RESOLVER.resolve_host(&host);
                let waker = {
                    let mut g = state_bg.lock().unwrap_or_else(|e| e.into_inner());
                    g.0 = Some(res);
                    g.1.take()
                };
                if let Some(w) = waker {
                    w.wake();
                }
            });
        Box::pin(DnsResolveFuture { state })
    }
}

/// Shared HTTP/2-capable client for all API JSON/HTML/image requests, OAuth, and Activity Feed.
/// Multiplexes concurrent requests over a single warmed TLS connection per origin.
pub(crate) fn shared_h2_client() -> &'static reqwest::blocking::Client {
    static CLIENT: OnceLock<reqwest::blocking::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::blocking::Client::builder()
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(45))
            .pool_idle_timeout(Duration::from_secs(180))
            .tcp_keepalive(Duration::from_secs(30))
            .tcp_keepalive_interval(Duration::from_secs(15))
            .http2_adaptive_window(true)
            .redirect(reqwest::redirect::Policy::none())
            .dns_resolver(Arc::new(ReqwestDns))
            .build()
            .expect("Failed to build HTTP/2 client")
    })
}

pub(super) type Reply = ureq::http::Response<ureq::Body>;

/// The request got no usable answer: a connection problem, not a refusal.
#[derive(Debug)]
pub(crate) struct Unreachable(pub String);
impl std::fmt::Display for Unreachable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Could not connect to LearningZone ({}). Check your connection and try Refresh.",
            self.0
        )
    }
}
impl std::error::Error for Unreachable {}

/// A failed send, in the terms the shared retry loop needs.
pub(super) struct SendError {
    pub message: String,
    pub transient: bool,
    pub host_failed: bool,
}

impl From<ureq::Error> for SendError {
    fn from(e: ureq::Error) -> Self {
        use std::io::ErrorKind::*;
        let host_failed = matches!(e, ureq::Error::ConnectionFailed | ureq::Error::Timeout(_));
        let transient = host_failed
            || matches!(e, ureq::Error::HostNotFound)
            || matches!(&e, ureq::Error::Io(io) if matches!(
                io.kind(),
                TimedOut | Interrupted | ConnectionReset | ConnectionAborted | ConnectionRefused
                    | UnexpectedEof | BrokenPipe | NetworkUnreachable | HostUnreachable
            ));
        Self {
            message: e.to_string(),
            transient,
            host_failed,
        }
    }
}

impl From<reqwest::Error> for SendError {
    fn from(e: reqwest::Error) -> Self {
        Self {
            message: e.without_url().to_string(),
            transient: false,
            host_failed: false,
        }
    }
}

/// Sends over the shared HTTP/2 client. With a limit the whole body is read here, so a
/// connection lost halfway through is retried like any other failure.
pub(super) fn h2_send(
    request: reqwest::blocking::RequestBuilder,
    limit: Option<u64>,
) -> std::result::Result<Reply, SendError> {
    let response = request.send().map_err(|e| {
        let host_failed = e.is_connect() || e.is_timeout();
        SendError {
            transient: host_failed || e.is_request() || e.is_body(),
            host_failed,
            ..e.into()
        }
    })?;
    let mut builder = ureq::http::Response::builder()
        .status(response.status())
        .version(response.version());
    if let Some(headers) = builder.headers_mut() {
        headers.clone_from(response.headers());
        // reqwest has already decompressed the body.
        for name in ["content-encoding", "content-length", "transfer-encoding"] {
            headers.remove(name);
        }
    }
    let failed = |message: String, transient| SendError {
        message,
        transient,
        host_failed: false,
    };
    let body = match limit {
        None => ureq::Body::builder().reader(response),
        Some(limit) => {
            let mut data = Vec::new();
            response
                .take(limit + 1)
                .read_to_end(&mut data)
                .map_err(|e| failed(e.to_string(), true))?;
            if data.len() as u64 > limit {
                return Err(failed("response exceeded size limit".into(), false));
            }
            ureq::Body::builder().data(data)
        }
    };
    builder.body(body).map_err(|e| failed(e.to_string(), false))
}

pub(crate) fn shared_agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(agent)
}

pub(crate) fn agent_config_builder() -> ureq::config::ConfigBuilder<ureq::typestate::AgentScope> {
    let builder = ureq::Agent::config_builder();
    #[cfg(not(target_os = "android"))]
    let builder = builder.tls_config(
        ureq::tls::TlsConfig::builder()
            .provider(ureq::tls::TlsProvider::NativeTls)
            .root_certs(ureq::tls::RootCerts::PlatformVerifier)
            .build(),
    );
    builder
}

pub(super) fn agent() -> ureq::Agent {
    let (max_idle, max_idle_per_host) = if cfg!(target_os = "android") {
        (16, 8)
    } else {
        (64, 36)
    };
    let config = agent_config_builder()
        .timeout_global(Some(Duration::from_secs(45)))
        .timeout_resolve(Some(Duration::from_secs(10)))
        .timeout_connect(Some(Duration::from_secs(4)))
        .max_idle_connections(max_idle)
        .max_idle_connections_per_host(max_idle_per_host)
        // Stay below AWS ELB/ALB's 60 s HTTP/1.1 idle keep-alive timeout so we never
        // pull half-closed sockets from the pool.
        .max_idle_age(Duration::from_secs(55))
        .max_redirects(0)
        .http_status_as_error(false)
        .build();
    ureq::Agent::with_parts(config, DefaultConnector::default(), RESOLVER.clone())
}

static LAST_DOWNLOAD_POOL_ACTIVITY: Mutex<Option<Instant>> = Mutex::new(None);

pub(super) fn note_download_activity() {
    *LAST_DOWNLOAD_POOL_ACTIVITY
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
}

impl Client {
    /// Pre-warms HTTP/1.1 connections in `self.agent` for parallel range downloads if
    /// the pool has been idle long enough that keep-alive sockets have expired.
    pub(crate) fn warm_download_pool(&self) {
        const REWARM_AFTER: Duration = Duration::from_secs(45);
        {
            let mut last = LAST_DOWNLOAD_POOL_ACTIVITY
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if last.is_some_and(|t| t.elapsed() < REWARM_AFTER) {
                return;
            }
            *last = Some(Instant::now());
        }
        const COUNT: usize = if cfg!(target_os = "android") { 2 } else { 4 };
        static POOL: OnceLock<crate::fetch::Pool> = OnceLock::new();
        let pool = POOL.get_or_init(|| crate::fetch::Pool::io(COUNT));
        let url = format!("{BASE}/d2l/api/versions/");
        for _ in 0..COUNT {
            let agent = self.agent.clone();
            let url = url.clone();
            pool.submit(move || {
                let _span = crate::prof_span!("net::warm_download_pool");
                let started = Instant::now();
                // HEAD has no body. Never attach a session cookie to a warm-up.
                let status = agent
                    .head(&url)
                    .config()
                    .timeout_global(Some(Duration::from_secs(5)))
                    .build()
                    .call()
                    .map(|r| {
                        let code = r.status().as_u16();
                        drain(r);
                        code
                    })
                    .unwrap_or(0);
                bench::record_http("warmup", "HEAD", status, started, 0, 0, false, 0);
            });
        }
    }

    pub(crate) fn warm_connections(&self) {
        // Warm the HTTP/1.1 download pool alongside ActivityFeed + OAuth H2 so the first
        // file open or download doesn't pay cold TCP+TLS handshakes.
        self.warm_download_pool();
        const WARM_COUNT: usize = 2;
        static POOL: OnceLock<crate::fetch::Pool> = OnceLock::new();
        let pool = POOL.get_or_init(|| crate::fetch::Pool::io(WARM_COUNT));
        for i in 0..WARM_COUNT {
            let client = self.clone();
            pool.submit(move || {
                let _span = crate::prof_span!("net::warm_connection");
                if i == 0 {
                    let _ = client.oauth_token();
                    return;
                }
                let url = format!(
                    "https://prd.activityfeed.{}.brightspace.com/",
                    crate::instance::region()
                );
                // HEAD has no body. Never attach a session cookie to a warm-up.
                let started = Instant::now();
                let (status, is_h2) = shared_h2_client()
                    .head(&url)
                    .timeout(Duration::from_secs(5))
                    .send()
                    .map(|r| (r.status().as_u16(), r.version() == reqwest::Version::HTTP_2))
                    .unwrap_or((0, false));
                bench::record_http_with_proto(
                    "warmup", "HEAD", status, started, 0, 0, false, is_h2, 0,
                );
            });
        }
    }
}

#[cfg(test)]
#[test]
fn agent_uses_enabled_tls_provider() {
    let config = agent_config_builder().build();
    #[cfg(not(target_os = "android"))]
    assert_eq!(
        config.tls_config().provider(),
        ureq::tls::TlsProvider::NativeTls
    );
    #[cfg(target_os = "android")]
    assert_eq!(
        config.tls_config().provider(),
        ureq::tls::TlsProvider::Rustls
    );
}

#[test]
fn quiz_dns_wait_respects_request_timeout() {
    let dns = Dns::default();
    dns.0
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .in_flight
        .insert(host_dns_key("example.org"));
    let mut timeout = NextTimeout::default();
    timeout.after = Duration::from_millis(5).into();
    let result = dns.resolve(
        &"https://example.org/".parse().unwrap(),
        &ureq::Agent::config_builder().build(),
        timeout,
    );
    assert!(matches!(result, Err(ureq::Error::Timeout(_))));
}

#[test]
fn ureq_and_reqwest_share_dns_cache_entries() {
    let dns = Dns::default();
    let ip: IpAddr = "203.0.113.10".parse().unwrap();
    dns.0
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entries
        .insert(
            host_dns_key("shared.example"),
            (Instant::now(), vec![SocketAddr::new(ip, 0)]),
        );
    let resolved = dns
        .resolve(
            &"https://shared.example/file.pdf".parse().unwrap(),
            &ureq::Agent::config_builder().build(),
            NextTimeout::default(),
        )
        .unwrap();
    let addrs: Vec<SocketAddr> = resolved.iter().copied().collect();
    assert_eq!(addrs, vec![SocketAddr::new(ip, 443)]);
}
