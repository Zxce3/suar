# Suar Implementation Plan

> **For agentic workers:** executed natively in one session
> (superpowers:executing-plans). Steps are test first: write the test, see it
> fail, implement, see it pass, commit.

**Goal:** Rewrite SIMPEDA v3.2.0 as one static Rust binary with embedded SQLite.

**Architecture:** A library crate with a thin `main.rs`. axum serves
server-rendered askama shells whose behaviour is the ported JS; the worker is a
tokio task inside `serve`; the agent shares the binary and reads `/proc`.

**Tech Stack:** tokio, axum 0.8, sqlx 0.9 (bundled SQLite), askama, rust-embed,
reqwest 0.13 (rustls + aws-lc-rs), argon2 0.6, clap.

**Spec:** [spec.md](spec.md)

## Global Constraints

- Binary `suar`, env prefix `SUAR_`. Only the reference repo keeps the old name.
- Request paths, headers and the `spk_` prefix are unchanged.
- Targets: `x86_64-unknown-linux-musl`, `aarch64-unknown-linux-musl`,
  `armv7-unknown-linux-musleabihf`, built with `cargo zigbuild`.
- TLS provider is rustls with aws-lc-rs (verified to cross-compile to all three with zig).
- Aim: binary under 15 MB, idle RSS under 30 MB.
- Conventional commits, `git commit -s`, no other trailers, never push.

## Review Focus

1. `X-Forwarded-For` spoofed by a direct client: must not change the limited address (Task 3).
2. Agent report with junk, huge or string-typed numbers: clamped, never 500 (Task 4).
3. Database busy while worker and requests write: waits, never errors (Task 1).
4. Notification endpoint hanging or down: worker carries on, reports failure (Task 6).
5. A monitor or server deleted while being checked or reported: no worker crash (Task 6).

## Files

| File | Responsibility |
| --- | --- |
| `src/main.rs` | clap CLI, prompts |
| `src/config.rs` | environment variables |
| `src/loose.rs` | PHP-compatible input coercion and number output |
| `src/db.rs`, `migrations/` | pool, schema, ids |
| `src/store.rs` | queries for servers, monitors, alerts, settings |
| `src/auth.rs` | passwords, sessions, CSRF, rate limit, client address |
| `src/web/{mod,pages,api}.rs` | router, security headers, pages, JSON API |
| `src/worker/{mod,checks,alerts}.rs` | monitors, alerts, pruning |
| `src/notify.rs` | Discord, Telegram, webhook |
| `src/agent/{mod,metrics}.rs` | agent loop, `/proc` readers |
| `assets/{app.js,theme.js,style.css,agent-install.sh}` | ported front end and installer |
| `templates/*.html` | askama layout and pages |
| `tests/*.rs` | behaviours from `tests/unit` and `tests/e2e.sh` |

## Tasks

### Task 1: Crate, config, database
- Produces: `Config::from_env()`, `db::open(&Path) -> Db`, `db::new_id()`, `loose::{int,boolean,numeric,num}`.
- Tests: retention parsing (`""`, `"0"`, `"abc"`, `"200"` → 7, 7, 1, 90), coercions, migrations idempotent, cascade delete, 0600 database.
- Commit: `feat: add config, loose typing and sqlite schema`.

### Task 2: CLI install and migrate
- Produces: `auth::{hash_password,verify_password,create_admin,admin_exists}`.
- Tests (spawn the binary): short password and bad email rejected, install succeeds with `p&ss<word>"\1234`, second install refused, migrate idempotent, migrate before install fails, password not stored in clear.
- Commit: `feat(cli): add install and migrate`.

### Task 3: Web shell, sessions, rate limit
- Produces: `web::app(state) -> Router`, `AppState::new(db, config)`, `auth::client_ip`.
- Tests: ports of `smoke.sh` and `unit/login_limit.php`, not-installed behaviour, CSP nonce matches scripts, XFF trusted and untrusted.
- Commits: `feat(auth): add sessions, csrf and login rate limit`, `feat(web): port pages, styles and scripts`.

### Task 4: JSON API and agent ingest
- Produces: `store::*`, all routes in the spec.
- Tests: ports of the API checks in `e2e.sh`, `unit/status_cache.php`, hostile report payloads, public page leak check.
- Commits: `feat(api): add servers, monitors, settings and agent ingest`, `feat(api): add public status with cache`.

### Task 5: Agent
- Produces: `agent::run(AgentOpts) -> i32`, parsers over file contents.
- Tests: fixtures for `/proc/stat`, `net/dev`, `meminfo`, `cpuinfo`, `os-release`; bad token exits 1; `--once` prints `Reported OK`.
- Commit: `feat(agent): report metrics from /proc`.

### Task 6: Worker and notifications
- Produces: `worker::{run_due_monitors,evaluate_alerts,prune,run}`, `notify::send`.
- Tests: ports of `unit/{alerts,monitors,prune}.php`, sustain delay, webhook payloads, dead endpoint.
- Commit: `feat(worker): run monitors, alerts and pruning`.

### Task 7: Installer and download
- Tests: port of `unit/installer.php`, baked URL, hostile Host header, install/update/uninstall with `--no-service`, release fallback with checksum mismatch.
- Commit: `feat(installer): install the agent without PHP`.

### Task 8: End to end, CI, release, docs
- `tests/e2e.rs` drives the real binary through the whole flow.
- `.github/workflows/{ci,release}.yml`, actions pinned by SHA.
- README (install, nginx, systemd), LICENSE.
- Commits: `test: add end-to-end run`, `ci: ...`, `docs: ...`.

### Task 9: Verification
- fmt, clippy, test; three static builds with size; idle RSS; unmodified PHP agent reports to `suar serve`; code review of the whole branch.
