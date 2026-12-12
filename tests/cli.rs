use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

const PASSWORD: &str = r#"p&ss<word>"\1234"#;

fn suar(data: &Path, args: &[&str], stdin: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_suar"))
        .args(args)
        .env("SUAR_DATA_DIR", data)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let _ = child.stdin.take().unwrap().write_all(stdin.as_bytes());
    child.wait_with_output().unwrap()
}

#[test]
fn install_validates_and_runs_once() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("d");
    let install = |email: &str, password: &str| {
        suar(
            &data,
            &["install", &format!("--email={email}")],
            &format!("{password}\n"),
        )
    };

    let out = suar(&data, &["migrate"], "");
    assert_eq!(out.status.code(), Some(1), "migrate before install");
    assert!(!data.exists(), "migrate must not create an instance");

    for (email, password) in [
        ("admin@example.com", "short"),
        ("not-an-email", PASSWORD),
        ("a@localhost", PASSWORD),
        ("a b@example.com", PASSWORD),
    ] {
        assert_eq!(install(email, password).status.code(), Some(1), "{email} {password}");
    }

    let out = install("admin@example.com", PASSWORD);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(String::from_utf8_lossy(&out.stdout).contains("admin@example.com"));

    let out = install("admin@example.com", PASSWORD);
    assert_eq!(out.status.code(), Some(1), "second install");
    assert!(String::from_utf8_lossy(&out.stderr).contains("already installed"));

    let out = suar(&data, &["migrate"], "");
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "Schema is up to date.");

    for entry in std::fs::read_dir(&data).unwrap() {
        let bytes = std::fs::read(entry.unwrap().path()).unwrap();
        assert!(
            !bytes.windows(PASSWORD.len()).any(|w| w == PASSWORD.as_bytes()),
            "password stored in clear"
        );
    }
}

#[test]
fn password_is_not_an_argument() {
    let dir = tempfile::tempdir().unwrap();
    let out = suar(
        dir.path(),
        &["install", "--email=a@example.com", &format!("--password={PASSWORD}")],
        "",
    );
    assert!(!out.status.success());
}

#[tokio::test]
async fn passwords_verify() {
    let dir = tempfile::tempdir().unwrap();
    let db = suar::db::open(dir.path()).await.unwrap();
    assert!(!suar::auth::admin_exists(&db).await.unwrap());
    suar::auth::create_admin(&db, "Admin@Example.com", PASSWORD)
        .await
        .unwrap();
    assert!(suar::auth::admin_exists(&db).await.unwrap());
    assert!(
        suar::auth::check_credentials(&db, "admin@example.com", PASSWORD)
            .await
            .unwrap()
    );
    assert!(
        !suar::auth::check_credentials(&db, "admin@example.com", "wrong-password")
            .await
            .unwrap()
    );
    assert!(
        !suar::auth::check_credentials(&db, "other@example.com", PASSWORD)
            .await
            .unwrap()
    );
}

#[tokio::test]
async fn passwd_replaces_the_password_and_ends_sessions() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("d");
    let out = suar(&data, &["passwd"], "a-new-password\n");
    assert_eq!(out.status.code(), Some(1), "passwd before install");
    assert!(!data.exists(), "passwd must not create an instance");

    let email = "--email=admin@example.com";
    assert!(
        suar(&data, &["install", email], &format!("{PASSWORD}\n"))
            .status
            .success()
    );
    let db = suar::db::open(&data).await.unwrap();
    let session = suar::session::create(&db, 1_000_000, 3600).await.unwrap();
    let check = |password: &'static str| suar::auth::check_credentials(&db, "admin@example.com", password);

    let out = suar(&data, &["passwd"], "short\n");
    assert_eq!(out.status.code(), Some(1));
    assert!(check(PASSWORD).await.unwrap(), "a rejected password changes nothing");
    assert!(suar::session::find(&db, &session, 1_000_001).await.unwrap().is_some());

    let out = suar(&data, &["passwd"], "a-new-password\n");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(check("a-new-password").await.unwrap());
    assert!(!check(PASSWORD).await.unwrap());
    assert!(suar::session::find(&db, &session, 1_000_001).await.unwrap().is_none());

    assert!(!suar(&data, &["passwd", "--password=x"], "").status.success());
}
