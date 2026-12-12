//! `suar agent`: report this machine's metrics to a dashboard.

pub mod metrics;

use crate::notify::timestamp;
use metrics::Sampler;
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use tokio::signal::unix::{SignalKind, signal};

/// Seconds between reports that carry host facts.
const HOST_EVERY: Duration = Duration::from_secs(600);
const MAX_BACKOFF: u64 = 60;

const USAGE: &str = "Usage: suar agent --url=https://dashboard.example.com --token=TOKEN [--interval=5] [--once]\n\
                     (or set SUAR_URL, SUAR_AGENT_TOKEN and SUAR_INTERVAL)";

#[derive(Default)]
pub struct Options {
    pub url: Option<String>,
    pub token: Option<String>,
    pub interval: Option<String>,
    pub once: bool,
}

struct Target {
    url: String,
    token: String,
    interval: u64,
}

impl Target {
    /// Arguments first, then the environment.
    fn resolve(options: &Options) -> Option<Self> {
        let pick = |arg: &Option<String>, key: &str| {
            arg.clone()
                .or_else(|| std::env::var(key).ok())
                .filter(|v| !v.is_empty())
        };
        let url = pick(&options.url, "SUAR_URL")?.trim_end_matches('/').to_owned();
        let token = pick(&options.token, "SUAR_AGENT_TOKEN")?;
        if !url.starts_with("http://") && !url.starts_with("https://") {
            return None;
        }
        let interval =
            pick(&options.interval, "SUAR_INTERVAL").map_or(5, |v| crate::loose::int(&Value::from(v)).max(1) as u64);
        Some(Target {
            url: format!("{url}/api/agent/report"),
            token,
            interval,
        })
    }
}

/// One report. The error says why it failed and whether trying again is pointless.
async fn post(client: &reqwest::Client, target: &Target, payload: &Value) -> Result<(), (String, bool)> {
    let response = client
        .post(&target.url)
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {}", target.token))
        .body(payload.to_string())
        .send()
        .await
        .map_err(|e| {
            let mut why = e.to_string();
            let mut source = std::error::Error::source(&e);
            while let Some(cause) = source {
                why = format!("{why}: {cause}");
                source = cause.source();
            }
            (why, false)
        })?;
    let status = response.status().as_u16();
    if status == 200 {
        return Ok(());
    }
    let body = response.text().await.unwrap_or_default();
    Err((
        format!("HTTP {status} {}", crate::loose::clip(&body, 500)),
        status == 401,
    ))
}

async fn report_forever(client: reqwest::Client, target: Target, once: bool) -> i32 {
    let mut sampler = Sampler::default();
    let mut host_sent: Option<Instant> = None;
    let mut backoff = 0;
    loop {
        let mut payload = json!({"metrics": sampler.collect().await});
        let with_host = host_sent.is_none_or(|at| at.elapsed() >= HOST_EVERY);
        if with_host {
            payload["host"] = metrics::host();
        }
        match post(&client, &target, &payload).await {
            Ok(()) => {
                if with_host {
                    host_sent = Some(Instant::now());
                }
                backoff = 0;
                if once {
                    println!("Reported OK");
                    return 0;
                }
            }
            Err((why, rejected)) => {
                eprintln!("[{}] report failed: {why}", timestamp());
                if rejected || once {
                    return 1;
                }
                backoff = (backoff * 2).max(target.interval).min(MAX_BACKOFF);
            }
        }
        let pause = if backoff > 0 { backoff } else { target.interval };
        tokio::time::sleep(Duration::from_secs(pause)).await;
    }
}

/// Returns the process exit code.
pub async fn run(options: Options) -> i32 {
    let Some(target) = Target::resolve(&options) else {
        eprintln!("{USAGE}");
        return 1;
    };
    let (client, mut interrupt, mut terminate) = match (
        crate::http::json_client(),
        signal(SignalKind::interrupt()),
        signal(SignalKind::terminate()),
    ) {
        (Ok(client), Ok(interrupt), Ok(terminate)) => (client, interrupt, terminate),
        _ => {
            eprintln!("agent failed: cannot set up networking or signals");
            return 1;
        }
    };
    tokio::select! {
        code = report_forever(client, target, options.once) => code,
        _ = interrupt.recv() => 0,
        _ = terminate.recv() => 0,
    }
}
