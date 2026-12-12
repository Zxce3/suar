//! Metrics read from Linux `/proc`, with the same formulas and filters as the PHP agent.

use crate::loose::{num, round2};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const VIRTUAL_INTERFACES: [&str; 8] = ["veth", "docker", "br-", "virbr", "cni", "flannel", "tun", "tap"];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CpuTimes {
    pub total: i64,
    pub idle: i64,
}

pub fn cpu_times(stat: &str) -> Option<CpuTimes> {
    let parts: Vec<&str> = stat.lines().next()?.split_whitespace().collect();
    if parts.first() != Some(&"cpu") || parts.len() < 5 {
        return None;
    }
    let values: Vec<i64> = parts[1..].iter().take(8).map(|v| v.parse().unwrap_or(0)).collect();
    Some(CpuTimes {
        total: values.iter().sum(),
        idle: values[3] + values.get(4).copied().unwrap_or(0),
    })
}

pub fn cpu_percent(before: Option<CpuTimes>, after: Option<CpuTimes>) -> f64 {
    match (before, after) {
        (Some(a), Some(b)) if b.total > a.total => {
            100.0 * (1.0 - (b.idle - a.idle) as f64 / (b.total - a.total) as f64)
        }
        _ => 0.0,
    }
}

/// Bytes received and sent over physical interfaces.
pub fn net_totals(dev: &str) -> (i64, i64) {
    dev.lines()
        .filter_map(|line| line.split_once(':'))
        .filter(|(name, _)| {
            let name = name.trim();
            name != "lo" && !VIRTUAL_INTERFACES.iter().any(|p| name.starts_with(p))
        })
        .fold((0, 0), |(rx, tx), (_, data)| {
            let columns: Vec<&str> = data.split_whitespace().collect();
            let column = |i: usize| columns.get(i).and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
            (rx + column(0), tx + column(8))
        })
}

/// `/proc/meminfo` in bytes.
pub fn meminfo(text: &str) -> HashMap<String, i64> {
    text.lines()
        .filter_map(|line| {
            let (name, rest) = line.split_once(':')?;
            let kib: i64 = rest.split_whitespace().next()?.parse().ok()?;
            Some((name.to_owned(), kib * 1024))
        })
        .collect()
}

pub fn pretty_name(os_release: &str) -> Option<String> {
    os_release
        .lines()
        .filter_map(|line| line.strip_prefix("PRETTY_NAME="))
        .next_back()
        .map(|v| v.trim_matches('"').to_owned())
        .filter(|v| !v.is_empty())
}

pub fn cpu_model(cpuinfo: &str) -> String {
    cpuinfo
        .lines()
        .filter_map(|line| line.split_once(':'))
        .find(|(key, value)| key.trim() == "model name" && !value.trim().is_empty())
        .map(|(_, value)| value.trim().to_owned())
        .unwrap_or_default()
}

pub fn cores(cpuinfo: &str) -> i64 {
    let processors = cpuinfo
        .lines()
        .filter_map(|line| line.split_once(':'))
        .filter(|(key, _)| key.trim_end() == "processor")
        .count();
    processors.max(1) as i64
}

fn read(path: &str) -> String {
    std::fs::read(path)
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .unwrap_or_default()
}

/// Total and used bytes of the root filesystem.
fn disk() -> (f64, f64) {
    let Ok(fs) = rustix::fs::statvfs("/") else {
        return (0.0, 0.0);
    };
    let total = fs.f_blocks as f64 * fs.f_frsize as f64;
    let free = fs.f_bavail as f64 * fs.f_frsize as f64;
    (total, (total - free).max(0.0))
}

fn uptime() -> i64 {
    read("/proc/uptime")
        .split('.')
        .next()
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(0)
}

fn process_count() -> usize {
    std::fs::read_dir("/proc").map_or(0, |entries| {
        entries
            .filter_map(Result::ok)
            .filter(|e| e.file_name().as_encoded_bytes().first().is_some_and(u8::is_ascii_digit))
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .count()
    })
}

struct Sample {
    cpu: Option<CpuTimes>,
    rx: i64,
    tx: i64,
    at: Instant,
}

impl Sample {
    fn take() -> Self {
        let (rx, tx) = net_totals(&read("/proc/net/dev"));
        Sample {
            cpu: cpu_times(&read("/proc/stat")),
            rx,
            tx,
            at: Instant::now(),
        }
    }
}

/// Keeps the previous CPU and network counters so rates can be computed.
#[derive(Default)]
pub struct Sampler {
    previous: Option<Sample>,
}

impl Sampler {
    pub async fn collect(&mut self) -> Value {
        let previous = match self.previous.take() {
            Some(previous) => previous,
            None => {
                // First sample: wait briefly so there is something to compare against.
                let first = Sample::take();
                tokio::time::sleep(Duration::from_millis(500)).await;
                first
            }
        };
        let now = Sample::take();
        let elapsed = now.at.duration_since(previous.at).as_secs_f64().max(0.001);
        let speed = |new: i64, old: i64| {
            if new >= old { (new - old) as f64 / elapsed } else { 0.0 }
        };

        let mem = meminfo(&read("/proc/meminfo"));
        let get = |key: &str| mem.get(key).copied().unwrap_or(0);
        let mem_total = get("MemTotal");
        let mem_used = (mem_total - get("MemAvailable")).max(0);
        let swap_total = get("SwapTotal");
        let swap_used = (swap_total - get("SwapFree")).max(0);
        let (disk_total, disk_used) = disk();
        let percent = |used: f64, total: f64| {
            if total > 0.0 { round2(100.0 * used / total) } else { 0.0 }
        };
        let load: Vec<f64> = read("/proc/loadavg")
            .split_whitespace()
            .take(3)
            .map(|v| v.parse().unwrap_or(0.0))
            .collect();
        let load = |i: usize| num(round2(load.get(i).copied().unwrap_or(0.0)));

        let metrics = json!({
            "cpu": num(round2(cpu_percent(previous.cpu, now.cpu))),
            "mem": num(percent(mem_used as f64, mem_total as f64)),
            "mem_used": mem_used, "mem_total": mem_total,
            "swap": num(percent(swap_used as f64, swap_total as f64)),
            "swap_used": swap_used, "swap_total": swap_total,
            "disk": num(percent(disk_used, disk_total)),
            "disk_used": num(disk_used), "disk_total": num(disk_total),
            "load1": load(0), "load5": load(1), "load15": load(2),
            "rx_speed": num(speed(now.rx, previous.rx).round()),
            "tx_speed": num(speed(now.tx, previous.tx).round()),
            "rx_total": now.rx, "tx_total": now.tx,
            "uptime": uptime(),
            "procs": process_count(),
        });
        self.previous = Some(now);
        metrics
    }
}

/// Facts about the machine, sent now and then.
pub fn host() -> Value {
    let uname = rustix::system::uname();
    let text = |s: &std::ffi::CStr| s.to_string_lossy().into_owned();
    let cpuinfo = read("/proc/cpuinfo");
    let mem = meminfo(&read("/proc/meminfo"));
    let boot = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
        - uptime();
    json!({
        "hostname": text(uname.nodename()),
        "platform": pretty_name(&read("/etc/os-release")).unwrap_or_else(|| text(uname.sysname())),
        "kernel": text(uname.release()),
        "arch": text(uname.machine()),
        "cpu_model": cpu_model(&cpuinfo),
        "cores": cores(&cpuinfo),
        "mem_total": mem.get("MemTotal").copied().unwrap_or(0),
        "swap_total": mem.get("SwapTotal").copied().unwrap_or(0),
        "disk_total": num(disk().0),
        "boot_time": boot,
        "agent": crate::VERSION,
    })
}
