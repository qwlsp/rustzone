use super::*;
use std::collections::HashSet;
use std::sync::Condvar;
use std::time::Instant;
use ureq::unversioned::{
    resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver},
    transport::{DefaultConnector, NextTimeout, time::Duration as TimeoutDuration},
};

#[derive(Debug, Default)]
struct DnsState {
    entries: HashMap<String, (Instant, ResolvedSocketAddrs)>,
    in_flight: HashSet<String>,
}

#[derive(Debug, Default, Clone)]
struct Dns(Arc<Mutex<DnsState>>, Arc<Condvar>);
static RESOLVER: std::sync::LazyLock<Dns> = std::sync::LazyLock::new(Dns::default);
pub(super) fn invalidate_dns(url: &url::Url) {
    RESOLVER
        .0
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entries
        .remove(&url.origin().ascii_serialization());
}

impl Resolver for Dns {
    fn resolve(
        &self,
        uri: &ureq::http::Uri,
        config: &ureq::config::Config,
        mut timeout: NextTimeout,
    ) -> std::result::Result<ResolvedSocketAddrs, ureq::Error> {
        let _span = crate::prof_span!("net::dns_resolve");
        let key = format!(
            "{}://{}",
            uri.scheme_str().unwrap_or(""),
            uri.authority().map_or("", |a| a.as_str())
        );
        let ttl = Duration::from_secs(120);
        let started = Instant::now();
        let budget = timeout.after;
        let mut waited = false;
        {
            let mut st = self.0.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if let Some((t, addrs)) = st.entries.get(&key)
                    && t.elapsed() < ttl
                {
                    if waited {
                        bench::record_dns_coalesced(started.elapsed());
                    } else {
                        bench::record_dns_hit();
                    }
                    return Ok(addrs.clone());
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
        if let Ok(ref addrs) = result {
            if st.entries.len() >= 32 {
                st.entries.retain(|_, (t, _)| t.elapsed() < ttl);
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
        }
        self.1.notify_all();
        result
    }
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
        .timeout_connect(Some(Duration::from_secs(10)))
        .max_idle_connections(max_idle)
        .max_idle_connections_per_host(max_idle_per_host)
        .max_idle_age(Duration::from_secs(55))
        .max_redirects(0)
        .http_status_as_error(false)
        .build();
    ureq::Agent::with_parts(config, DefaultConnector::default(), RESOLVER.clone())
}

impl Client {
    pub(crate) fn warm_connections(&self) {
        const WARM_COUNT: usize = if cfg!(target_os = "android") { 4 } else { 6 };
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
                let url = if i == 1 {
                    format!(
                        "https://prd.activityfeed.{}.brightspace.com/",
                        crate::instance::region()
                    )
                } else {
                    format!("{BASE}/d2l/api/versions/")
                };
                // HEAD has no body. Never attach a session cookie to a warm-up.
                let started = Instant::now();
                let status = client
                    .agent
                    .head(&url)
                    .config()
                    .timeout_global(Some(Duration::from_secs(5)))
                    .build()
                    .call()
                    .map(|r| r.status().as_u16())
                    .unwrap_or(0);
                bench::record_http("warmup", "HEAD", status, started, 0, 0, false, 0);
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
        .insert("https://example.org".into());
    let mut timeout = NextTimeout::default();
    timeout.after = Duration::from_millis(5).into();
    let result = dns.resolve(
        &"https://example.org/".parse().unwrap(),
        &ureq::Agent::config_builder().build(),
        timeout,
    );
    assert!(matches!(result, Err(ureq::Error::Timeout(_))));
}
