use super::*;
use std::time::Instant;
use ureq::unversioned::{
    resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver},
    transport::{DefaultConnector, NextTimeout},
};

#[derive(Debug, Default)]
struct Dns(Mutex<HashMap<String, (Instant, ResolvedSocketAddrs)>>);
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
        if let Some((_, a)) = self
            .0
            .lock()
            .unwrap()
            .get(&key)
            .filter(|(t, _)| t.elapsed() < Duration::from_secs(120))
        {
            return Ok(a.clone());
        }
        let result = DefaultResolver::default().resolve(uri, config, timeout)?;
        let mut map = self.0.lock().unwrap();
        if map.len() >= 32 {
            map.clear();
        }
        map.insert(key, (Instant::now(), result.clone()));
        Ok(result)
    }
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
        let pool = POOL.get_or_init(|| crate::fetch::Pool::new(14));
        for i in 0..14 {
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
