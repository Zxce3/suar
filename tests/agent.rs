mod common;
use common::*;
use serde_json::json;
use std::net::SocketAddr;
use std::process::Command;
use suar::agent::metrics;

#[test]
fn cpu_times_count_idle_and_iowait() {
    let stat = "cpu  100 2 30 800 40 5 6 7 900 900\ncpu0 1 2 3 4\n";
    assert_eq!(
        metrics::cpu_times(stat),
        Some(metrics::CpuTimes { total: 990, idle: 840 })
    );
    assert_eq!(metrics::cpu_times("intr 1 2 3 4 5"), None);
    assert_eq!(metrics::cpu_times(""), None);
}

#[test]
fn cpu_percent_is_busy_share_of_the_delta() {
    let a = metrics::CpuTimes { total: 1000, idle: 800 };
    let b = metrics::CpuTimes { total: 1200, idle: 950 };
    assert_eq!(metrics::cpu_percent(Some(a), Some(b)), 25.0);
    assert_eq!(metrics::cpu_percent(Some(b), Some(a)), 0.0);
    assert_eq!(metrics::cpu_percent(None, Some(b)), 0.0);
}

#[test]
fn network_skips_loopback_and_virtual_interfaces() {
    let mut dev = String::from("Inter-|   Receive\n face |bytes\n");
    for (name, rx, tx) in [
        ("lo", 1, 1),
        ("eth0", 100, 200),
        ("enp3s0", 10, 20),
        ("veth12", 1000, 1),
        ("docker0", 1000, 1),
        ("br-ab", 1000, 1),
        ("virbr0", 1000, 1),
        ("cni0", 1000, 1),
        ("flannel.1", 1000, 1),
        ("tun0", 1000, 1),
        ("tap0", 1000, 1),
        ("br0", 5, 5),
    ] {
        dev.push_str(&format!("  {name}:{rx} 0 0 0 0 0 0 0 {tx} 0 0 0 0 0 0 0\n"));
    }
    assert_eq!(metrics::net_totals(&dev), (115, 225));
}

#[test]
fn host_files() {
    let mem = metrics::meminfo("MemTotal:       2048 kB\nMemAvailable:    512 kB\nHugePages_Total:   0\n");
    assert_eq!(mem.get("MemTotal"), Some(&2_097_152));
    assert_eq!(mem.get("MemAvailable"), Some(&524_288));
    assert_eq!(
        metrics::pretty_name("NAME=x\nPRETTY_NAME=\"Debian GNU/Linux 12\"\n"),
        Some("Debian GNU/Linux 12".into())
    );
    assert_eq!(metrics::pretty_name("NAME=x\n"), None);
    let info = "processor\t: 0\nmodel name\t: Fancy CPU @ 3GHz  \n\nprocessor\t: 1\nmodel name\t: Fancy CPU @ 3GHz\n";
    assert_eq!(metrics::cpu_model(info), "Fancy CPU @ 3GHz");
    assert_eq!(metrics::cores(info), 2);
    assert_eq!(metrics::cores(""), 1);
}

#[tokio::test]
async fn live_collection_has_every_key() {
    let mut sampler = metrics::Sampler::default();
    let m = sampler.collect().await;
    let mut keys: Vec<&str> = m.as_object().unwrap().keys().map(String::as_str).collect();
    let mut expected = suar::ingest::METRIC_KEYS.to_vec();
    keys.sort_unstable();
    expected.sort_unstable();
    assert_eq!(keys, expected);
    assert!(
        m["mem_total"].as_i64().unwrap() > 0
            && m["disk_total"].as_i64().unwrap() > 0
            && m["procs"].as_i64().unwrap() > 0
    );
    let h = metrics::host();
    assert!(!h["hostname"].as_str().unwrap().is_empty());
    assert!(h["cores"].as_i64().unwrap() >= 1);
    assert_eq!(h["agent"], suar::VERSION);
}

fn agent(args: &[&str]) -> (Option<i32>, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_suar"))
        .arg("agent")
        .args(args)
        .env_remove("SUAR_URL")
        .env_remove("SUAR_AGENT_TOKEN")
        .output()
        .unwrap();
    (
        out.status.code(),
        format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ),
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn reports_to_a_dashboard() {
    let app = TestApp::new(&[]).await;
    let mut c = app.admin().await;
    let token = app
        .api(&mut c, "POST", "/api/servers", json!({"name": "a"}))
        .await
        .json()["token"]
        .as_str()
        .unwrap()
        .to_owned();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let service = suar::web::app(app.state.clone()).into_make_service_with_connect_info::<SocketAddr>();
    tokio::spawn(async move { axum::serve(listener, service).await.unwrap() });

    let (code, out) = agent(&[&format!("--url={url}"), &format!("--token={token}"), "--once"]);
    assert_eq!((code, out.contains("Reported OK")), (Some(0), true), "{out}");
    let s = app.get(&mut c, "/api/servers").await.json()["servers"][0].clone();
    assert_eq!(s["online"], true);
    assert!(s["live"]["cpu"].is_number() && !s["host"]["hostname"].as_str().unwrap().is_empty());

    let (code, out) = agent(&["--url", &url, "--token", "bad-token"]);
    assert_eq!(code, Some(1), "a rejected token stops the agent even without --once");
    assert!(out.contains("HTTP 401") && out.contains("Unknown token"), "{out}");
}

#[test]
fn usage_and_connection_errors() {
    let (code, out) = agent(&[]);
    assert_eq!(code, Some(1));
    assert!(
        out.contains("Usage: suar agent") && out.contains("SUAR_AGENT_TOKEN"),
        "{out}"
    );
    assert_eq!(agent(&["--url=ftp://x", "--token=t", "--once"]).0, Some(1));
    let (code, out) = agent(&["--url=http://127.0.0.1:1", "--token=t", "--once"]);
    assert_eq!(code, Some(1));
    assert!(out.contains("report failed"), "{out}");
}
