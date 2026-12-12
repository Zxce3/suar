use std::process::Command;

fn main() {
    println!("cargo:rerun-if-env-changed=SUAR_VERSION");
    println!("cargo:rerun-if-changed=.git/HEAD");
    println!("cargo:rerun-if-changed=.git/refs");
    println!("cargo:rerun-if-changed=migrations");
    let version = std::env::var("SUAR_VERSION")
        .ok()
        .filter(|v| !v.is_empty())
        .or_else(|| {
            let out = Command::new("git")
                .args(["describe", "--tags", "--always", "--dirty"])
                .output()
                .ok()?;
            out.status
                .success()
                .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
        })
        .unwrap_or_default();
    // The version ends up in HTML and in the installer script.
    let version: String = version
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || "._+-".contains(*c))
        .collect();
    let version = if version.is_empty() { "dev".into() } else { version };
    println!("cargo:rustc-env=SUAR_VERSION={version}");
}
