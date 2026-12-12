//! Settings read from `SUAR_*` environment variables, parsed as the PHP app parsed them.

use ipnet::IpNet;
use std::net::IpAddr;
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct Config {
    pub data_dir: PathBuf,
    pub listen: String,
    pub retention_days: i64,
    pub status_cache_ttl: u64,
    pub login_max: i64,
    pub login_window: i64,
    pub trusted_proxies: Vec<IpNet>,
}

impl Config {
    pub fn from_env() -> Self {
        Self::from_lookup(|key| std::env::var(key).ok())
    }

    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Self {
        // Unsigned digits only, like PHP's ctype_digit.
        let digits = |key: &str| {
            get(key)
                .filter(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()))
                .map(|v| v.parse::<i64>().unwrap_or(i64::MAX))
        };
        // `(int) (getenv(..) ?: 7)`: empty and "0" mean the default, garbage casts to 0.
        let retention = match get("SUAR_RETENTION_DAYS").as_deref() {
            None | Some("") | Some("0") => 7,
            Some(v) => crate::loose::int(&serde_json::Value::from(v)),
        };
        Config {
            data_dir: get("SUAR_DATA_DIR")
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| "suar-data".into())
                .into(),
            listen: get("SUAR_LISTEN")
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| "127.0.0.1:8000".into()),
            retention_days: retention.clamp(1, 90),
            status_cache_ttl: digits("SUAR_STATUS_CACHE_TTL").map_or(10, |v| v.min(300) as u64),
            login_max: digits("SUAR_LOGIN_MAX").map_or(5, |v| v.clamp(1, 1000)),
            login_window: digits("SUAR_LOGIN_WINDOW").map_or(900, |v| v.clamp(10, 86400)),
            trusted_proxies: parse_nets(&get("SUAR_TRUSTED_PROXIES").unwrap_or_default()),
        }
    }
}

fn parse_nets(list: &str) -> Vec<IpNet> {
    list.split(',')
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .filter_map(|entry| {
            let net = entry
                .parse::<IpNet>()
                .ok()
                .or_else(|| entry.parse::<IpAddr>().ok().map(IpNet::from));
            if net.is_none() {
                eprintln!("warning: ignoring invalid SUAR_TRUSTED_PROXIES entry: {entry}");
            }
            net
        })
        .collect()
}
