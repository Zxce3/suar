//! What agents send, cleaned up before it is stored.

use crate::loose::{clip, num, numeric, text};
use serde_json::{Map, Value};

pub const METRIC_KEYS: [&str; 19] = [
    "cpu",
    "mem",
    "mem_used",
    "mem_total",
    "swap",
    "swap_used",
    "swap_total",
    "disk",
    "disk_used",
    "disk_total",
    "load1",
    "load5",
    "load15",
    "rx_speed",
    "tx_speed",
    "rx_total",
    "tx_total",
    "uptime",
    "procs",
];

/// Every metric as a finite number, percentages clamped to 0..100.
pub fn metrics(input: &Value) -> Map<String, Value> {
    METRIC_KEYS
        .iter()
        .map(|&key| {
            let mut value = input.get(key).and_then(numeric).unwrap_or(0.0);
            if ["cpu", "mem", "swap", "disk"].contains(&key) {
                value = value.clamp(0.0, 100.0);
            }
            (key.to_owned(), num(value))
        })
        .collect()
}

/// `None` unless the agent sent host facts.
pub fn host(input: &Value) -> Option<Map<String, Value>> {
    if !input.is_object() && !input.is_array() {
        return None;
    }
    let mut out = Map::new();
    for (key, max) in [
        ("hostname", 120),
        ("platform", 120),
        ("kernel", 120),
        ("arch", 20),
        ("cpu_model", 120),
        ("agent", 40),
    ] {
        let value = input.get(key).map(text).unwrap_or_default();
        out.insert(key.to_owned(), Value::from(clip(&value, max)));
    }
    for key in ["cores", "mem_total", "swap_total", "disk_total", "boot_time"] {
        out.insert(key.to_owned(), num(input.get(key).and_then(numeric).unwrap_or(0.0)));
    }
    Some(out)
}
