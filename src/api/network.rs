use super::*;
use std::collections::HashSet;
use std::sync::Condvar;
use std::time::Instant;
use ureq::unversioned::{
    resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver},
    transport::{DefaultConnector, NextTimeout},
};

#[derive(Debug, Default)]
struct DnsState {
    entries: HashMap<String, (Instant, ResolvedSocketAddrs)>,
    in_flight: HashSet<String>,
}

#[derive(Debug, Default)]
struct Dns(Mutex<DnsState>, Condvar);

impl Resolver for Dns {
    fn resolve(
        &self,
        uri: &ureq::http::Uri,
        config: &ureq::config::Config,
        timeout: NextTimeout,
    ) -> std::result::Result<ResolvedSocketAddrs, ureq::Error> {
        let key = format!(
            "{}://{}",
            uri.scheme_str().unwrap_or(""),
            uri.authority().map_or("", |a| a.as_str())
        );
        let ttl = Duration::from_secs(120);
        {
            let mut st = self.0.lock().unwrap();
            loop {
                if let Some((t, addrs)) = st.entries.get(&key)
                    && t.elapsed() < ttl
                {
                    return Ok(addrs.clone());
                }
                if !st.in_flight.contains(&key) {
                    st.in_flight.insert(key.clone());
                    break;
                }
                st = self.1.wait(st).unwrap();
            }
        }
        let result = DefaultResolver::default().resolve(uri, config, timeout);
        let mut st = self.0.lock().unwrap();
        st.in_flight.remove(&key);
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

pub(super) fn agent() -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(45)))
        .max_idle_connections(48)
        .max_idle_connections_per_host(24)
        .max_idle_age(Duration::from_secs(55))
        .max_redirects(0)
        .http_status_as_error(false)
        .build();
    ureq::Agent::with_parts(config, DefaultConnector::default(), Dns::default())
}

impl Client {
    pub(crate) fn warm_connections(&self) {
        static POOL: OnceLock<crate::fetch::Pool> = OnceLock::new();
        let pool = POOL.get_or_init(|| crate::fetch::Pool::io(8));
        for i in 0..8 {
            let client = self.clone();
            pool.submit(move || {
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
                let _ = client
                    .agent
                    .head(&url)
                    .config()
                    .timeout_global(Some(Duration::from_secs(5)))
                    .build()
                    .call();
            });
        }
    }
}
