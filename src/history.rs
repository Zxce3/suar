//! Server history, averaged down for the charts.

use crate::db::Db;
use crate::loose::{num, round2};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

/// ts, then `FIELDS`.
type Row = (i64, f64, f64, f64, f64, f64, f64, f64);

const BUCKETS: f64 = 240.0;
const FIELDS: [&str; 7] = ["cpu", "mem", "swap", "disk", "load1", "rx_speed", "tx_speed"];

pub fn range_seconds(range: Option<&str>) -> i64 {
    match range {
        Some("6h") => 21600,
        Some("24h") => 86400,
        Some("7d") => 604_800,
        _ => 3600,
    }
}

pub async fn server(db: &Db, id: &str, range: Option<&str>, now: i64) -> Result<Value, sqlx::Error> {
    let from = now - range_seconds(range);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT ts, cpu, mem, swap, disk, load1, rx_speed, tx_speed FROM metrics WHERE server = ? AND ts >= ? ORDER BY ts",
    )
    .bind(id)
    .bind(from)
    .fetch_all(db)
    .await?;
    let size = ((now - from) as f64 / BUCKETS).max(1.0);
    // bucket -> (samples, sum of ts, sums of the fields)
    let mut buckets: BTreeMap<i64, (f64, f64, [f64; 7])> = BTreeMap::new();
    for (ts, a, b, c, d, e, f, g) in rows {
        let bucket = buckets.entry(((ts - from) as f64 / size).floor() as i64).or_default();
        bucket.0 += 1.0;
        bucket.1 += ts as f64;
        for (sum, value) in bucket.2.iter_mut().zip([a, b, c, d, e, f, g]) {
            *sum += value;
        }
    }
    let points: Vec<Value> = buckets
        .values()
        .map(|(count, ts, sums)| {
            let mut point = Map::new();
            point.insert("ts".into(), json!((ts / count).round() as i64));
            for (field, sum) in FIELDS.iter().zip(sums) {
                point.insert((*field).into(), num(round2(sum / count)));
            }
            Value::Object(point)
        })
        .collect();
    Ok(json!({"from": from, "to": now, "points": points}))
}
