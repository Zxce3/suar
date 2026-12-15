<p align="center">
  <img src="docs/img/logo.svg" alt="Suar logo: a signal beacon" width="120">
</p>

<h1 align="center">Suar</h1>

<p align="center">
  <b>Server Uptime, Alerts and Resources.</b><br>
  One binary, every server in sight.
</p>

<p align="center">
  <a href="https://github.com/Zxce3/suar/actions/workflows/ci.yml"><img src="https://github.com/Zxce3/suar/actions/workflows/ci.yml/badge.svg" alt="CI status"></a>
  <a href="https://github.com/Zxce3/suar/releases/latest"><img src="https://img.shields.io/github/v/release/Zxce3/suar" alt="Latest release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/Zxce3/suar" alt="MIT license"></a>
</p>

Self-hosted server monitoring in a single static binary: dashboard, API,
worker, agent and installer. A Rust rewrite of
[SIMPEDA](https://github.com/Zxce3/simpeda), inspired by
[Nezha](https://github.com/nezhahq/nezha). Monitoring only: no remote shell,
no command execution.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/img/dashboard-dark.jpg">
  <img src="docs/img/dashboard.jpg" alt="Dashboard: a summary of what needs attention, totals, and a card per server">
</picture>

## Features

- **Dashboard**: CPU, memory, disk, network, load, uptime and traffic, live.
- **History**: charts over 1h, 6h, 24h and 7d.
- **Agents**: one command per Linux server (x86_64, aarch64, armv7).
- **Monitors**: HTTP(S) with optional keyword and certificate expiry checks, TCP
  and ping, with latency and 24h uptime.
- **Alerts**: offline, high CPU/memory/disk, failing monitors, with recovery
  notices, to Discord, Telegram or webhooks, retried until delivered.
- **Sign-in**: optional two-factor codes from an authenticator app.
- **Status page**: optional and public, showing only what you mark public.

Data lives in an embedded SQLite database. Nothing else to install.

## How it works

```mermaid
flowchart LR
    subgraph servers["Your servers"]
        A1["suar agent"]
        A2["suar agent"]
        A3["suar agent"]
    end

    subgraph host["Dashboard host: one suar serve process"]
        WEB["Web UI + JSON API"]
        W["Worker<br/>monitors, alerts, pruning"]
        DB[("Embedded SQLite<br/>servers, metrics,<br/>monitors, alerts")]
    end

    U(["You<br/>browser"])
    V(["Visitors"])
    T["Websites, ports,<br/>hosts"]
    N["Discord / Telegram /<br/>webhook"]

    A1 & A2 & A3 -- "metrics every 5s<br/>(token, HTTPS)" --> WEB
    WEB <--> DB
    U -- "sign in" --> WEB
    V -. "/status (opt-in)" .-> WEB
    W <--> DB
    W -- "HTTP / TCP / ping" --> T
    W -- "offline, high load,<br/>monitor down, recovered" --> N
```

- Agents push metrics. The dashboard stores one sample per server per minute and keeps the latest values live.
- The worker runs inside `suar serve`: it checks the monitors and alert rules and deletes old data.
- The agent, the dashboard and the installer come from the same binary.

## Screenshots

| Server detail | Monitors |
| --- | --- |
| ![Server page: live values and history charts](docs/img/server.jpg) | ![Monitors: uptime ticks, latency and 24h uptime](docs/img/monitors.jpg) |

| Public status page | On a phone |
| --- | --- |
| ![Public status page](docs/img/status.jpg) | <img src="docs/img/mobile.jpg" width="260" alt="Dashboard on a phone, with compact server rows"> |

## Install

Download the binary for your machine from the releases and check it:

```bash
ARCH=x86_64        # or aarch64, armv7
BASE=https://github.com/Zxce3/suar/releases/latest/download
curl -fsSLO "$BASE/suar-$ARCH" -O "$BASE/suar-$ARCH.sha256"
sha256sum -c "suar-$ARCH.sha256"
gh attestation verify "suar-$ARCH" --repo Zxce3/suar   # optional: build provenance
sudo install -m 0755 "suar-$ARCH" /usr/local/bin/suar
```

Or build it: `cargo build --release` (Rust 1.94 or newer).

Try it:

```bash
suar install     # asks for an email and a hidden password
suar serve       # http://127.0.0.1:8000, worker included
```

There is no web installer, so nobody can claim a fresh instance from a browser.

For a service with HTTPS and a second server, follow the [quick start](docs/quickstart.md).

## Run it as a service

```bash
sudo useradd --system --no-create-home --shell /usr/sbin/nologin suar
sudo install -d -o suar -g suar -m 0700 /var/lib/suar
sudo -u suar env SUAR_DATA_DIR=/var/lib/suar suar install
```

`/etc/systemd/system/suar.service`:

```ini
[Unit]
Description=Suar dashboard
After=network-online.target
Wants=network-online.target

[Service]
User=suar
Environment=SUAR_DATA_DIR=/var/lib/suar
# Behind nginx on the same machine:
Environment=SUAR_TRUSTED_PROXIES=127.0.0.1
ExecStart=/usr/local/bin/suar serve
Restart=always
RestartSec=5
StateDirectory=suar
StateDirectoryMode=0700
NoNewPrivileges=true
ProtectSystem=strict
ProtectHome=true
PrivateTmp=true
# Ping monitors need ICMP:
AmbientCapabilities=CAP_NET_RAW

[Install]
WantedBy=multi-user.target
```

```bash
sudo systemctl daemon-reload && sudo systemctl enable --now suar
```

## HTTPS with nginx

Suar speaks plain HTTP on localhost; let the proxy terminate TLS.

```nginx
server {
    listen 443 ssl;
    server_name status.example.com;
    ssl_certificate     /etc/letsencrypt/live/status.example.com/fullchain.pem;
    ssl_certificate_key /etc/letsencrypt/live/status.example.com/privkey.pem;

    location / {
        proxy_pass http://127.0.0.1:8000;
        proxy_set_header Host              $http_host;
        proxy_set_header X-Forwarded-For   $proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto $scheme;
    }
}
```

`X-Forwarded-For` is only believed from the addresses in
`SUAR_TRUSTED_PROXIES`. Leave that unset behind a proxy and every visitor
shares the proxy's address for the login limit.

## Add a server

**Settings → Add server**, then run the command shown (the token appears once)
as root on that server:

```bash
curl -fsSL https://status.example.com/install/agent.sh | sudo bash -s -- --token spk_...
```

It downloads the agent, tests the token with one report and starts the
hardened `suar-agent` systemd service. The dashboard serves its own binary to
machines of its architecture; others get the same version from GitHub Releases,
checked against its SHA-256. Read the script first with
`curl -fsSL https://status.example.com/install/agent.sh | less`.

| Option | Meaning |
| --- | --- |
| `--token TOKEN` | Server token (or `SUAR_AGENT_TOKEN`) |
| `--url URL` | Dashboard address (default: where the script came from) |
| `--interval N` | Seconds between reports (default 5) |
| `--dir PATH`, `--user NAME` | Defaults `/opt/suar`, `suar` |
| `--insecure` | Allow plain `http://`; the token is then sent in clear text |
| `--no-service` | Install and test only |
| `--no-deps` | Do not install curl or CA certificates |
| `--update`, `--uninstall` | Update or remove the agent |

## Coming from SIMPEDA

Existing PHP agents keep working: point `SIMPEDA_URL` at Suar and set
`SIMPEDA_AGENT_TOKEN` to a token from Settings. The report API is unchanged.
PocketBase data is not imported.

## Commands

| Command | Purpose |
| --- | --- |
| `suar install [--email=EMAIL]` | Create the database and the administrator |
| `suar serve [--listen=ADDR]` | Dashboard, API and worker |
| `suar passwd` | Reset the admin password and sign out every session |
| `suar migrate` | Apply database changes (`serve` also does this) |
| `suar agent --url=URL --token=T [--interval=5] [--once]` | Report this machine |

## Configuration

| Variable | Default | Purpose |
| --- | --- | --- |
| `SUAR_DATA_DIR` | `suar-data` | Database folder |
| `SUAR_LISTEN` | `127.0.0.1:8000` | Listen address |
| `SUAR_RETENTION_DAYS` | `7` | Days of history, 1 to 90 |
| `SUAR_STATUS_CACHE_TTL` | `10` | Seconds the public status page is cached, 0 off |
| `SUAR_LOGIN_MAX` | `5` | Failed logins per address before blocking (per account 4x) |
| `SUAR_LOGIN_WINDOW` | `900` | Seconds a failure counts |
| `SUAR_TRUSTED_PROXIES` | | IPs or CIDRs whose `X-Forwarded-For` is believed |
| `SUAR_URL`, `SUAR_AGENT_TOKEN`, `SUAR_INTERVAL` | | Agent settings |
| `SUAR_VERSION` | `git describe` | Version shown in the UI (build time) |

Back up `SUAR_DATA_DIR` (stop the service, or use `sqlite3 suar.db ".backup copy.db"`).
Forgot the password? Run `suar passwd` on the server (with the same `SUAR_DATA_DIR`,
as the same user).

## Security

Argon2id password hash, server-side sessions, CSRF tokens on every write,
strict Content-Security-Policy, login limits per address and per account, agent
tokens stored as SHA-256. The public page never shows IPs, hostnames, monitor
targets or notes.

## Development

```bash
cargo test                                  # includes the end-to-end run
cargo fmt --check && cargo clippy --all-targets -- -D warnings
scripts/dist.sh                             # static x86_64, aarch64, armv7
```

`scripts/dist.sh` needs [zig](https://ziglang.org),
`cargo install cargo-zigbuild` and the three musl targets
(`rustup target add ...`). Design notes are in [docs/spec.md](docs/spec.md).

## License

MIT. See [LICENSE](LICENSE).
