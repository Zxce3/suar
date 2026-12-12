//! The agent installer script and what it needs from the dashboard.

use rust_embed::Embed;

#[derive(Embed)]
#[folder = "assets/"]
#[include = "agent-install.sh"]
struct Script;

/// The installer with the dashboard address as the default `--url`.
pub fn script(url: &str, version: &str) -> String {
    let file = Script::get("agent-install.sh").expect("embedded installer");
    String::from_utf8_lossy(&file.data)
        .replace("__URL__", url)
        .replace("__VERSION__", version)
}

/// This build's architecture, as release files and the installer name it.
pub fn host_arch() -> &'static str {
    match std::env::consts::ARCH {
        "arm" => "armv7",
        arch => arch,
    }
}

/// The dashboard address as the visitor reached it, empty when the `Host` header cannot be
/// trusted inside a shell script.
pub fn base_url(host: &str, https: bool) -> String {
    let port_ok = |port: &str| {
        port.is_empty()
            || port
                .strip_prefix(':')
                .is_some_and(|p| (1..=5).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit()))
    };
    let valid = if let Some(rest) = host.strip_prefix('[') {
        rest.split_once(']').is_some_and(|(address, port)| {
            !address.is_empty() && address.bytes().all(|b| b.is_ascii_hexdigit() || b == b':') && port_ok(port)
        })
    } else {
        let at = host.find(':').unwrap_or(host.len());
        let (name, port) = host.split_at(at);
        !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b)) && port_ok(port)
    };
    if !valid {
        return String::new();
    }
    format!("{}://{host}", if https { "https" } else { "http" })
}
