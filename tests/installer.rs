//! Port of tests/unit/installer.php, plus the download endpoint and the release fallback.
mod common;
use axum::Router;
use axum::routing::{get, post};
use common::*;
use sha2::{Digest, Sha256};
use std::path::Path;
use std::process::Command;

fn run(script: &str, args: &[&str], dir: &Path, env: &[(&str, &str)]) -> (i32, String) {
    let file = dir.join("install.sh");
    std::fs::write(&file, script).unwrap();
    let mut command = Command::new("bash");
    command
        .arg(&file)
        .args(args)
        .env_remove("SUAR_AGENT_TOKEN")
        .envs(env.iter().copied());
    if !args.contains(&"--dir") {
        command.arg("--dir").arg(dir.join("agent"));
    }
    let out = command.output().unwrap();
    (
        out.status.code().unwrap_or(-1),
        format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ),
    )
}

#[test]
fn https_is_required_unless_insecure() {
    let tmp = tempfile::tempdir().unwrap();
    let script = suar::installer::script("", "v1.0.0");
    let go = |args: &[&str]| run(&script, args, tmp.path(), &[]);
    let base = ["--token", "abc", "--no-service", "--no-deps"];
    let with = |extra: &[&'static str]| [&base[..], extra].concat();

    let (code, out) = go(&with(&["--url", "http://127.0.0.1:1"]));
    assert!(
        code != 0 && out.contains("https") && out.contains("--insecure"),
        "{out}"
    );
    assert!(!out.contains("Downloading"));
    let (_, out) = go(&with(&["--url", "http://127.0.0.1:1", "--insecure"]));
    assert!(out.contains("Downloading the agent from http://127.0.0.1:1"), "{out}");
    assert!(out.contains("warning") && out.contains("plain http"));
    let (code, out) = go(&with(&["--url", "https://127.0.0.1:1"]));
    assert!(
        code != 0 && out.contains("Downloading the agent from https://127.0.0.1:1"),
        "{out}"
    );
    assert!(!out.contains("plain http"));
    let baked = suar::installer::script("http://dash.example", "v1.0.0");
    let (code, out) = run(&baked, &base, tmp.path(), &[]);
    assert!(code != 0 && out.contains("--insecure"), "{out}");
    let (code, out) = go(&["--update", "--no-service", "--url", "http://127.0.0.1:1"]);
    assert!(code != 0 && out.contains("--insecure"), "{out}");
    assert_eq!(go(&["--uninstall", "--no-service", "--url", "http://127.0.0.1:1"]).0, 0);
}

#[test]
fn arguments_are_checked() {
    let tmp = tempfile::tempdir().unwrap();
    let script = suar::installer::script("https://d.example", "v1.0.0");
    for (args, message) in [
        (vec!["--no-service"], "a token is required"),
        (vec!["--token", "a b", "--no-service"], "the token looks invalid"),
        (vec!["--token", "t", "--interval", "0"], "--interval must be at least 1"),
        (vec!["--token", "t", "--interval", "x"], "--interval must be a number"),
        (
            vec!["--token", "t", "--dir", "relative"],
            "--dir must be an absolute path",
        ),
        (vec!["--bogus"], "unknown option"),
    ] {
        let (code, out) = run(&script, &args, tmp.path(), &[]);
        assert!(code == 1 && out.contains(message), "{args:?}: {out}");
    }
    let (code, out) = run(&script, &["--help"], tmp.path(), &[]);
    assert!(code == 0 && out.contains("--uninstall") && out.contains("https://d.example"));
    if rustix::process::geteuid().is_root() {
        return;
    }
    let (_, out) = run(&script, &["--token", "spk_x"], tmp.path(), &[]);
    assert!(out.contains("run this as root"), "{out}");
}

#[test]
fn uninstall_leaves_other_files_alone() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("shared");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("keep"), "x").unwrap();
    std::fs::write(dir.join("suar"), "x").unwrap();
    std::fs::write(dir.join("agent.env"), "x").unwrap();
    let script = suar::installer::script("", "dev");
    let (code, out) = run(
        &script,
        &["--uninstall", "--no-service", "--dir", dir.to_str().unwrap()],
        tmp.path(),
        &[],
    );
    assert_eq!(code, 0, "{out}");
    assert!(dir.join("keep").exists() && !dir.join("suar").exists() && !dir.join("agent.env").exists());
}

#[tokio::test]
async fn installer_is_served_with_the_dashboard_url() {
    let app = TestApp::new(&[]).await;
    let mut c = Client::default();
    let fetch = |host: &'static str, proto: &'static str| {
        let app = &app;
        async move {
            app.send(
                &mut Client::default(),
                "GET",
                "/install/agent.sh",
                &[("host", host), ("x-forwarded-proto", proto)],
                "",
            )
            .await
        }
    };
    let r = fetch("dash.example:8443", "https").await;
    assert_eq!(r.header("content-type"), "text/plain; charset=utf-8");
    assert!(r.body.contains("\nURL=\"https://dash.example:8443\"\n"));
    assert!(r.body.contains(&format!("\nVERSION=\"{}\"\n", suar::VERSION)));
    assert!(!r.body.contains("__URL__") && !r.body.contains("__VERSION__"));
    assert!(
        fetch("[::1]:8000", "")
            .await
            .body
            .contains("\nURL=\"http://[::1]:8000\"\n")
    );
    for hostile in ["a\"$(id)\"", "a;b", "a b", "`id`"] {
        assert!(fetch(hostile, "").await.body.contains("\nURL=\"\"\n"), "{hostile}");
    }
    let r = app.get(&mut c, "/download/agent?arch=sparc").await;
    assert_eq!(r.status, 404);
    let r = app
        .get(
            &mut c,
            &format!("/download/agent?arch={}", suar::installer::host_arch()),
        )
        .await;
    assert_eq!(r.status, 200);
    assert_eq!(r.header("content-type"), "application/octet-stream");
    assert_eq!(
        r.header("content-length").parse::<u64>().unwrap(),
        std::fs::metadata(std::env::current_exe().unwrap()).unwrap().len()
    );
}

/// A dashboard of another architecture: its binary does not fit, so the release is used.
async fn foreign_dashboard(checksum_ok: bool) -> String {
    let binary = std::fs::read(env!("CARGO_BIN_EXE_suar")).unwrap();
    let mut digest: String = Sha256::digest(&binary).iter().map(|b| format!("{b:02x}")).collect();
    if !checksum_ok {
        digest = "0".repeat(64);
    }
    let arch = suar::installer::host_arch();
    let sum = format!("{digest}  suar-{arch}\n");
    let router = Router::new()
        .route(&format!("/rel/v9.9.9/suar-{arch}"), get(move || async move { binary }))
        .route(
            &format!("/rel/v9.9.9/suar-{arch}.sha256"),
            get(move || async move { sum }),
        )
        .route("/api/agent/report", post(|| async { r#"{"ok":true}"# }))
        .fallback(|| async { axum::http::StatusCode::NOT_FOUND });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    url
}

#[tokio::test(flavor = "multi_thread")]
async fn other_architectures_come_from_the_release() {
    for checksum_ok in [true, false] {
        let url = foreign_dashboard(checksum_ok).await;
        let tmp = tempfile::tempdir().unwrap();
        let release = format!("{url}/rel");
        let script = suar::installer::script(&url, "v9.9.9");
        let (code, out) = run(
            &script,
            &["--token", "spk_x", "--no-service", "--no-deps", "--insecure"],
            tmp.path(),
            &[("SUAR_RELEASE_URL", &release)],
        );
        let agent = tmp.path().join("agent");
        if checksum_ok {
            assert_eq!(code, 0, "{out}");
            assert!(out.contains("Reported OK"));
            let env = std::fs::read_to_string(agent.join("agent.env")).unwrap();
            assert_eq!(
                env,
                format!("SUAR_URL={url}\nSUAR_AGENT_TOKEN=spk_x\nSUAR_INTERVAL=5\n")
            );
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(agent.join("agent.env")).unwrap().permissions().mode() & 0o777,
                0o600
            );
            assert_eq!(
                std::fs::metadata(agent.join("suar")).unwrap().permissions().mode() & 0o777,
                0o755
            );
        } else {
            assert!(code != 0 && out.contains("checksum"), "{out}");
            assert!(!agent.join("suar").exists() && !agent.join("agent.env").exists());
            assert_eq!(
                std::fs::read_dir(&agent).unwrap().count(),
                0,
                "no partial download left"
            );
        }
    }
    let url = foreign_dashboard(true).await;
    let tmp = tempfile::tempdir().unwrap();
    let script = suar::installer::script(&url, "0a1b2c-dirty");
    let (code, out) = run(
        &script,
        &["--token", "spk_x", "--no-service", "--no-deps", "--insecure"],
        tmp.path(),
        &[],
    );
    assert!(code != 0 && out.contains("not a release"), "{out}");
}
