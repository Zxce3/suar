//! Background work inside `suar serve`: service monitors, alerts and data pruning.

use crate::db::{Db, new_id};
use crate::loose::{clip, numeric, round2};
use crate::store::{self, Monitor};
use crate::web::{AppState, now};
use std::collections::HashMap;
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::net::TcpStream;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

type Error = Box<dyn std::error::Error + Send + Sync>;

const CONCURRENT_CHECKS: usize = 10;

#[derive(Debug, Default)]
pub struct CheckResult {
    pub ok: bool,
    /// Milliseconds.
    pub latency: f64,
    /// HTTP status, 0 for other monitor types.
    pub status: u16,
    pub error: String,
}

fn failed(error: impl Into<String>) -> CheckResult {
    CheckResult {
        error: error.into(),
        ..CheckResult::default()
    }
}

fn millis(since: Instant) -> f64 {
    (since.elapsed().as_secs_f64() * 1000.0).round()
}

fn describe(e: &dyn std::error::Error) -> String {
    let mut text = e.to_string();
    let mut source = e.source();
    while let Some(cause) = source {
        text = format!("{text}: {cause}");
        source = cause.source();
    }
    text
}

/// How much of a response is searched for the keyword.
const KEYWORD_LIMIT: usize = 1024 * 1024;

/// Whole days until the DER certificate expires, `None` if it cannot be read.
pub fn cert_days_left(der: &[u8], now: i64) -> Option<i64> {
    let (_, cert) = x509_parser::parse_x509_certificate(der).ok()?;
    Some((cert.validity().not_after.timestamp() - now).div_euclid(86400))
}

/// One HTTP check. An empty `keyword` and a `cert_days` of 0 switch those checks off.
pub async fn check_http(target: &str, timeout: Duration, expect: i64, keyword: &str, cert_days: i64) -> CheckResult {
    let client = crate::http::builder()
        .user_agent(format!("suar-monitor/{}", crate::VERSION))
        .redirect(reqwest::redirect::Policy::limited(3))
        .timeout(timeout)
        // A fresh connection every time, so latency includes connecting.
        .pool_max_idle_per_host(0)
        .tls_info(cert_days > 0)
        .build();
    let client = match client {
        Ok(client) => client,
        Err(e) => return failed(describe(&e)),
    };
    let started = Instant::now();
    let mut response = match client.get(target).send().await {
        Ok(response) => response,
        Err(e) => {
            return CheckResult {
                latency: millis(started),
                ..failed(describe(&e))
            };
        }
    };
    let status = response.status().as_u16();
    let expires_in = response
        .extensions()
        .get::<reqwest::tls::TlsInfo>()
        .and_then(|tls| tls.peer_certificate())
        .and_then(|der| cert_days_left(der, crate::web::now()));
    // Read the body like curl does, keeping it only when a keyword has to be found.
    let mut body = Vec::new();
    loop {
        match response.chunk().await {
            Ok(Some(chunk)) => {
                if !keyword.is_empty() && body.len() < KEYWORD_LIMIT {
                    body.extend_from_slice(&chunk);
                }
            }
            Ok(None) => break,
            Err(e) => {
                return CheckResult {
                    status,
                    latency: millis(started),
                    ..failed(describe(&e))
                };
            }
        }
    }
    let expected = if expect > 0 {
        i64::from(status) == expect
    } else {
        (200..400).contains(&status)
    };
    let error = if !expected {
        format!("Unexpected status {status}")
    } else if !keyword.is_empty() && !String::from_utf8_lossy(&body).contains(keyword) {
        "Keyword not found".to_owned()
    } else {
        match expires_in {
            Some(days) if days < cert_days => format!("Certificate expires in {days} days"),
            _ => String::new(),
        }
    };
    CheckResult {
        ok: error.is_empty(),
        status,
        latency: millis(started),
        error,
    }
}

async fn check_tcp(target: &str, timeout: Duration) -> CheckResult {
    let Some((host, Ok(port))) = target.rsplit_once(':').map(|(h, p)| (h, p.parse::<u16>())) else {
        return failed("Connection failed");
    };
    let started = Instant::now();
    let outcome = tokio::time::timeout(timeout, TcpStream::connect((host, port))).await;
    let latency = millis(started);
    match outcome {
        Ok(Ok(_)) => CheckResult {
            ok: true,
            latency,
            ..CheckResult::default()
        },
        Ok(Err(e)) => CheckResult {
            latency,
            ..failed(e.to_string())
        },
        Err(_) => CheckResult {
            latency,
            ..failed("Connection timed out")
        },
    }
}

/// The round trip time in a `ping` reply line.
fn ping_time(output: &str) -> Option<f64> {
    let at = output.find("time=").or_else(|| output.find("time<"))? + 5;
    let number: String = output[at..]
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    output[at + number.len()..]
        .trim_start()
        .starts_with("ms")
        .then(|| number.parse().ok())?
}

async fn check_ping(target: &str, timeout: Duration) -> CheckResult {
    let output = tokio::process::Command::new("ping")
        .args(["-c", "1", "-W", &timeout.as_secs().to_string(), target])
        .stdin(Stdio::null())
        .env("LC_ALL", "C")
        .kill_on_drop(true)
        .output()
        .await;
    match output {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => failed("ping is not installed"),
        Err(e) => failed(e.to_string()),
        Ok(output) => match ping_time(&String::from_utf8_lossy(&output.stdout)) {
            Some(ms) if output.status.success() => CheckResult {
                ok: true,
                latency: round2(ms),
                ..CheckResult::default()
            },
            _ => failed("No reply"),
        },
    }
}

/// Runs one check.
pub async fn check(kind: &str, target: &str, timeout: i64, expect_status: i64) -> CheckResult {
    let timeout = Duration::from_secs(timeout.clamp(1, 60) as u64);
    match kind {
        "http" => check_http(target, timeout, expect_status, "", 0).await,
        "tcp" => check_tcp(target, timeout).await,
        "ping" => check_ping(target, timeout).await,
        _ => failed("Unknown monitor type"),
    }
}

async fn record(db: &Db, m: &Monitor, result: &CheckResult, now: i64) -> Result<(), sqlx::Error> {
    // The monitor may have been deleted while it was being checked.
    sqlx::query(
        "INSERT INTO monitor_results (monitor, ts, ok, latency, status, error) \
         SELECT id, ?, ?, ?, ?, ? FROM monitors WHERE id = ?",
    )
    .bind(now)
    .bind(result.ok)
    .bind(result.latency)
    .bind(result.status)
    .bind(clip(&result.error, 200))
    .bind(&m.id)
    .execute(db)
    .await?;
    sqlx::query(
        "UPDATE monitors SET last_run = ?, last_ok = ?, last_latency = ?, \
         fail_streak = CASE WHEN ? THEN 0 ELSE fail_streak + 1 END WHERE id = ?",
    )
    .bind(now)
    .bind(result.ok)
    .bind(result.latency)
    .bind(result.ok)
    .bind(&m.id)
    .execute(db)
    .await?;
    Ok(())
}

/// Checks every due monitor, side by side so one slow target cannot hold up the others.
pub async fn run_due_monitors(db: &Db, now: i64) -> Result<(), Error> {
    let limit = Arc::new(Semaphore::new(CONCURRENT_CHECKS));
    let mut checks = JoinSet::new();
    for m in store::monitors(db).await? {
        if !m.enabled || now - m.last_run < m.interval.max(10) {
            continue;
        }
        let limit = limit.clone();
        checks.spawn(async move {
            let _slot = limit.acquire_owned().await;
            let deadline = Duration::from_secs(m.timeout.clamp(1, 60) as u64 + 10);
            let run = async {
                if m.kind == "http" {
                    let timeout = Duration::from_secs(m.timeout.clamp(1, 60) as u64);
                    check_http(&m.target, timeout, m.expect_status, &m.keyword, m.cert_days).await
                } else {
                    check(&m.kind, &m.target, m.timeout, m.expect_status).await
                }
            };
            let result = tokio::time::timeout(deadline, run)
                .await
                .unwrap_or_else(|_| failed("Check timed out"));
            (m, result)
        });
    }
    while let Some(done) = checks.join_next().await {
        match done {
            Ok((m, result)) => record(db, &m, &result, now).await?,
            Err(e) => eprintln!("monitor check crashed: {e}"),
        }
    }
    Ok(())
}

/// Open alerts, loaded once per pass.
struct Alerts<'a> {
    db: &'a Db,
    /// (kind, ref) -> event id
    open: HashMap<(String, String), String>,
    now: i64,
}

impl Alerts<'_> {
    /// `reference` is the record id (server, monitor, or "serverid:metric"), so renames and
    /// duplicate names cannot mix alerts up. `subject` is only the label shown to people.
    async fn raise(&mut self, kind: &str, reference: &str, subject: &str, message: String) -> Result<(), sqlx::Error> {
        let key = (kind.to_owned(), reference.to_owned());
        if self.open.contains_key(&key) {
            return Ok(());
        }
        let id = new_id();
        sqlx::query("INSERT INTO alert_events (id, kind, ref, subject, message, ts) VALUES (?, ?, ?, ?, ?, ?)")
            .bind(&id)
            .bind(kind)
            .bind(reference)
            .bind(subject)
            .bind(&message)
            .bind(self.now)
            .execute(self.db)
            .await?;
        self.open.insert(key, id);
        crate::notify::enqueue(self.db, &format!("[ALERT] {subject}"), &message, self.now).await?;
        Ok(())
    }

    async fn resolve(
        &mut self,
        kind: &str,
        reference: &str,
        subject: &str,
        message: String,
    ) -> Result<(), sqlx::Error> {
        let Some(id) = self.open.remove(&(kind.to_owned(), reference.to_owned())) else {
            return Ok(());
        };
        sqlx::query("UPDATE alert_events SET resolved = 1 WHERE id = ?")
            .bind(id)
            .execute(self.db)
            .await?;
        crate::notify::enqueue(self.db, &format!("[OK] {subject}"), &message, self.now).await?;
        Ok(())
    }
}

/// `breach` keeps first-breach times between passes, so only sustained load alerts.
pub async fn evaluate_alerts(
    db: &Db,
    http: &reqwest::Client,
    breach: &mut HashMap<String, i64>,
    now: i64,
) -> Result<(), Error> {
    let config = store::alert_settings(db).await?;
    let setting = |key: &str| config.get(key).and_then(numeric).unwrap_or(0.0);
    let open: Vec<(String, String, String)> =
        sqlx::query_as("SELECT kind, ref, id FROM alert_events WHERE resolved = 0")
            .fetch_all(db)
            .await?;
    let open = open
        .into_iter()
        .map(|(kind, reference, id)| ((kind, reference), id))
        .collect();
    let mut alerts = Alerts { db, open, now };

    for server in store::servers(db).await? {
        let (id, name, seen) = (&server.id, &server.name, server.last_seen);
        if seen == 0 {
            continue; // never reported yet
        }
        if (now - seen) as f64 > setting("offline_after") {
            let message = format!("{name} has not reported for {}s", now - seen);
            alerts.raise("offline", id, name, message).await?;
            continue;
        }
        alerts
            .resolve("offline", id, name, format!("{name} is reporting again"))
            .await?;

        let live = store::object(server.live.as_deref());
        for (key, label) in [("cpu", "CPU"), ("mem", "Memory"), ("disk", "Disk")] {
            let limit = setting(key);
            let value = live.get(key).and_then(numeric).unwrap_or(0.0);
            let slot = format!("{id}:{key}");
            let subject = format!("{name} {label}");
            if limit > 0.0 && value >= limit {
                let since = *breach.entry(slot.clone()).or_insert(now);
                let needed = if key == "disk" { 0.0 } else { setting("sustain") };
                if (now - since) as f64 >= needed {
                    let message = format!("{subject} is at {value:.1}% (limit {}%)", limit as i64);
                    alerts.raise(key, &slot, &subject, message).await?;
                }
            } else {
                breach.remove(&slot);
                let message = format!("{subject} is back to normal ({value}%)");
                alerts.resolve(key, &slot, &subject, message).await?;
            }
        }
    }

    for m in store::monitors(db).await?.into_iter().filter(|m| m.enabled) {
        if m.fail_streak as f64 >= setting("monitor_fails").max(1.0) {
            let reason: Option<(String,)> =
                sqlx::query_as("SELECT error FROM monitor_results WHERE monitor = ? ORDER BY ts DESC LIMIT 1")
                    .bind(&m.id)
                    .fetch_optional(db)
                    .await?;
            let mut message = format!("Monitor {} ({}) is down", m.name, m.target);
            if let Some((reason,)) = reason.filter(|r| r.0.starts_with("Certificate") || r.0.starts_with("Keyword")) {
                message = format!("{message}: {reason}");
            }
            alerts.raise("monitor", &m.id, &m.name, message).await?;
        } else if m.last_run > 0 && m.fail_streak == 0 {
            alerts
                .resolve("monitor", &m.id, &m.name, format!("Monitor {} is up again", m.name))
                .await?;
        }
    }
    crate::notify::deliver(db, http, now).await?;
    Ok(())
}

/// Deletes expired rows in batches until none are left. Returns false when it stopped at the time
/// budget, so the caller can continue soon instead of waiting for the next hourly run.
pub async fn prune(db: &Db, retention_days: i64, batch: i64, budget: Duration) -> Result<bool, sqlx::Error> {
    let cutoff = now() - retention_days * 86400;
    let started = Instant::now();
    for sql in [
        "DELETE FROM metrics WHERE rowid IN (SELECT rowid FROM metrics WHERE ts < ? LIMIT ?)",
        "DELETE FROM monitor_results WHERE rowid IN (SELECT rowid FROM monitor_results WHERE ts < ? LIMIT ?)",
        "DELETE FROM alert_events WHERE rowid IN (SELECT rowid FROM alert_events WHERE ts < ? AND resolved = 1 LIMIT ?)",
    ] {
        loop {
            let deleted = sqlx::query(sql)
                .bind(cutoff)
                .bind(batch)
                .execute(db)
                .await?
                .rows_affected();
            if deleted < batch as u64 {
                break;
            }
            if started.elapsed() >= budget {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

/// Runs for as long as the server does.
pub async fn run(state: Arc<AppState>) {
    let mut breach = HashMap::new();
    let (mut last_alerts, mut last_prune) = (0, 0);
    let retention = state.config.retention_days;
    loop {
        let started = now();
        let pass = async {
            run_due_monitors(&state.db, started).await?;
            if started - last_alerts >= 10 {
                last_alerts = started;
                evaluate_alerts(&state.db, &state.http, &mut breach, now()).await?;
            }
            if started - last_prune >= 3600 && prune(&state.db, retention, 500, Duration::from_secs(30)).await? {
                last_prune = started;
            }
            Ok::<(), Error>(())
        };
        if let Err(e) = pass.await {
            eprintln!("[{}] worker error: {e}", crate::notify::timestamp());
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
}
