use serde_json::json;
use std::collections::HashMap;
use suar::{config::Config, db, loose};

fn config(pairs: &[(&str, &str)]) -> Config {
    let map: HashMap<String, String> = pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    Config::from_lookup(|k| map.get(k).cloned())
}

#[test]
fn defaults() {
    let c = config(&[]);
    assert_eq!(c.data_dir, std::path::PathBuf::from("suar-data"));
    assert_eq!(c.listen, "127.0.0.1:8000");
    assert_eq!(
        (c.retention_days, c.status_cache_ttl, c.login_max, c.login_window),
        (7, 10, 5, 900)
    );
    assert!(c.trusted_proxies.is_empty());
}

#[test]
fn environment_is_parsed_like_php() {
    for (raw, days) in [("", 7), ("0", 7), ("abc", 1), ("200", 90), ("30", 30)] {
        assert_eq!(config(&[("SUAR_RETENTION_DAYS", raw)]).retention_days, days, "{raw:?}");
    }
    assert_eq!(config(&[("SUAR_STATUS_CACHE_TTL", "0")]).status_cache_ttl, 0);
    assert_eq!(config(&[("SUAR_STATUS_CACHE_TTL", "-1")]).status_cache_ttl, 10);
    assert_eq!(config(&[("SUAR_STATUS_CACHE_TTL", "9999")]).status_cache_ttl, 300);
    assert_eq!(config(&[("SUAR_LOGIN_MAX", "0")]).login_max, 1);
    assert_eq!(config(&[("SUAR_LOGIN_WINDOW", "1")]).login_window, 10);
    let c = config(&[("SUAR_TRUSTED_PROXIES", "127.0.0.1, 10.0.0.0/8, junk")]);
    assert_eq!(c.trusted_proxies.len(), 2);
}

#[test]
fn loose_coercion_matches_php() {
    assert_eq!(loose::numeric(&json!("12.5")), Some(12.5));
    assert_eq!(loose::numeric(&json!(" 3 ")), Some(3.0));
    for bad in [
        json!("12abc"),
        json!("inf"),
        json!("nan"),
        json!("0x1A"),
        json!(true),
        json!(null),
        json!([1]),
        json!("1e999"),
    ] {
        assert_eq!(loose::numeric(&bad), None, "{bad}");
    }
    assert_eq!(loose::int(&json!("12abc")), 12);
    assert_eq!(loose::int(&json!(5.9)), 5);
    assert_eq!(loose::int(&json!(true)), 1);
    assert_eq!(loose::int(&json!("abc")), 0);
    for f in [
        json!(false),
        json!(0),
        json!(""),
        json!("0"),
        json!(null),
        json!([]),
        json!({}),
    ] {
        assert!(!loose::boolean(&f), "{f}");
    }
    assert!(loose::boolean(&json!("false")));
    assert_eq!(loose::text(&json!(12)), "12");
    assert_eq!(loose::text(&json!({"a": 1})), "");
    assert_eq!(loose::num(90.0).to_string(), "90");
    assert_eq!(loose::num(1.25).to_string(), "1.25");
    assert_eq!(loose::round2(1.005_1), 1.01);
}

#[tokio::test]
async fn database_is_private_migrates_twice_and_cascades() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let db = db::open(&data).await.unwrap();
    drop(db);
    let db = db::open(&data).await.unwrap();
    let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&data), 0o700);
    assert_eq!(mode(&data.join("suar.db")), 0o600);

    sqlx::query("INSERT INTO servers (id, name, token_hash) VALUES ('s1', 'a', 'h')")
        .execute(&db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO metrics (server, ts) VALUES ('s1', 1)")
        .execute(&db)
        .await
        .unwrap();
    sqlx::query("DELETE FROM servers").execute(&db).await.unwrap();
    let (n,): (i64,) = sqlx::query_as("SELECT count(*) FROM metrics")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(n, 0);

    let id = db::new_id();
    assert_eq!(id.len(), 15);
    assert!(id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()));
    assert_ne!(id, db::new_id());
}

#[tokio::test]
async fn concurrent_writers_wait_instead_of_failing() {
    let dir = tempfile::tempdir().unwrap();
    let db = db::open(dir.path()).await.unwrap();
    let mut tasks = tokio::task::JoinSet::new();
    for i in 0..200 {
        let db = db.clone();
        tasks.spawn(async move {
            sqlx::query("INSERT INTO settings (key, value) VALUES (?, '1')")
                .bind(format!("k{i}"))
                .execute(&db)
                .await
                .map(|_| ())
        });
    }
    while let Some(r) = tasks.join_next().await {
        r.unwrap().unwrap();
    }
}
