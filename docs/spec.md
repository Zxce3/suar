# Suar specification

**Suar** (Server Uptime, Alerts and Resources): *one binary, every server in sight.*

A Rust rewrite of [SIMPEDA](https://github.com/Zxce3/simpeda) v3.2.0. Where this
document is silent, the PHP behaviour is the specification.

## Principles

Self-hosted, one file is the whole product (dashboard, API, worker, agent,
installer), tiny, easy to install, secure by default, Nezha-inspired,
monitoring only.

Non-goals: remote shell or command execution, multi-user, a Docker
requirement, a SPA, importing PocketBase data.

## Binary and commands

One static musl binary, `suar`.

| Command | Behaviour |
| --- | --- |
| `suar install [--email=E]` | Create the data dir, database and the single admin. Refuses to run twice. |
| `suar migrate` | Apply embedded migrations. Needs an installed instance. |
| `suar serve [--listen=ADDR]` | Web UI, API and the worker. Applies pending migrations first. |
| `suar agent --url=U --token=T [--interval=5] [--once]` | Report this machine. |

`install` prompts for the password without echo and asks twice on a terminal;
when stdin is piped it reads one line. The password is never an argument.
Minimum 8 characters.

## Configuration

| Variable | Default | Purpose |
| --- | --- | --- |
| `SUAR_DATA_DIR` | `suar-data` | Database folder (mode 0700, database 0600) |
| `SUAR_LISTEN` | `127.0.0.1:8000` | Listen address |
| `SUAR_RETENTION_DAYS` | `7` | History kept, 1 to 90 |
| `SUAR_STATUS_CACHE_TTL` | `10` | Public status cache seconds, 0 off, max 300 |
| `SUAR_LOGIN_MAX` | `5` | Failed logins per address (per account: 4x) |
| `SUAR_LOGIN_WINDOW` | `900` | Seconds a failure counts |
| `SUAR_TRUSTED_PROXIES` | empty | Comma list of IPs/CIDRs whose `X-Forwarded-For` is believed |
| `SUAR_URL`, `SUAR_AGENT_TOKEN`, `SUAR_INTERVAL` | | Agent settings |
| `SUAR_VERSION` | `git describe` | Version, at build time |

Dropped with PocketBase: `PB_DIR` (replaced by `SUAR_DATA_DIR`), `PB_PORT`,
`POCKETBASE_URL`, `VERIFY_INTERVAL`.

## HTTP

Every response carries `X-Content-Type-Options: nosniff`, `X-Frame-Options:
DENY`, `Referrer-Policy: same-origin` and the PHP Content-Security-Policy with a
per-request script nonce.

Before an admin exists: `/api/*` answers 503 `{"error":"Not installed. Run:
suar install"}`, `/install` shows instructions, every other path redirects to
`/install`. There is no web installer: `POST /install` is 403.

### Pages

`/dashboard`, `/server?id=`, `/monitors`, `/settings` (signed in, else 302
`/login`), `/status`, `/login`, `/install` (302 `/` once installed). `/` goes to
`/dashboard` or `/status`. `/?dashboard` and `/?login` keep working. Unknown GET
is the 404 page, unknown POST is 404 `{"message":"Invalid POST request"}`, other
methods 405. `GET /download/agent` and `GET /install/agent.sh` are public.

### API

Same routes and payloads as PHP, `Cache-Control: no-store`:

- `POST /api/agent/report` (agent token: `Authorization: Bearer` or `X-Agent-Token`)
- `GET /api/public` (open; 404 while disabled)
- Session required, plus `X-CSRF-Token` for non-GET:
  `GET /api/session`; `GET|POST /api/servers`; `GET|PATCH|DELETE /api/servers/{id}`;
  `POST /api/servers/{id}/token`; `GET /api/servers/{id}/history?range=`;
  `GET|POST /api/monitors`; `PATCH|DELETE /api/monitors/{id}`;
  `GET /api/monitors/{id}/results?range=`; `GET|PUT|PATCH /api/settings`;
  `POST /api/settings/test`; `GET /api/alerts`.

Request bodies are read up to 64 KiB; a longer or invalid body counts as empty.
Loose input typing matches PHP (numeric strings are numbers, `"0"` is false).
Whole numbers serialize without a fraction. Agent tokens are `spk_` + 48 hex
characters and only their SHA-256 is stored.

## Data

SQLite (WAL, foreign keys on) with tables `admin`, `sessions`,
`login_failures`, `servers`, `metrics`, `monitors`, `monitor_results`,
`alert_events`, `settings`. Record ids are 15 characters `[a-z0-9]`. Deleting a
server or monitor cascades to its history.

## Behaviour carried over unchanged

- Online window 45 s. One history sample per server per 60 s.
- History is averaged into at most 240 buckets; ranges 1h, 6h, 24h, 7d.
- Alert defaults: offline after 60 s, CPU/memory/disk 90 % (0 disables),
  sustain 120 s for CPU and memory (disk immediate), monitor down after 3
  failures. Alerts are keyed by record id, sent once, followed by a recovery.
- Channels: Discord, Telegram, generic JSON webhook; secrets masked as `********`.
- Monitors: HTTP(S) (3 redirects, expected status or any 2xx/3xx), TCP
  connect, system `ping`. Due checks run concurrently, at most 10, each with a
  deadline of its timeout plus 10 s.
- Worker: monitors every 2 s when due, alerts every 10 s, pruning hourly in
  batches of 500 with a 30 s budget; only resolved alerts are pruned.
- Public status shows only items marked public, never IPs, hostnames, targets
  or notes, cached for the TTL and dropped on any admin write.
- Agent: the PHP `/proc` formulas and interface filters, host facts every
  600 s, backoff doubling to 60 s, exit 1 on a 401.

## Security

- Password hashed with Argon2id. Login checks run one at a time, which also
  bounds memory.
- Server-side sessions; the cookie holds a random id, only its SHA-256 is
  stored. `HttpOnly`, `SameSite=Strict`, `Secure` when the request came over
  HTTPS (`X-Forwarded-Proto: https`). 24 h, or 30 days with "remember me".
- CSRF: per-session token. The login form, which has no session yet, uses a
  signed double-submit cookie.
- Login rate limit per client address and per account, persisted in the
  database with hashed keys.
- The client address is the peer. Only if the peer is a trusted proxy is the
  right-most untrusted `X-Forwarded-For` entry used instead.

## Agent installer

Same flags as PHP (`--token --url --interval --dir --user --no-service
--no-deps --insecure --update --uninstall --help`), https required unless
`--insecure`, same systemd hardening. Defaults `/opt/suar`, user `suar`, unit
`suar-agent`. Dependencies are `curl` and CA certificates. It downloads
`/download/agent?arch=`; if the dashboard's architecture differs (404) it
fetches the same version from GitHub Releases and verifies the SHA-256.
Targets: x86_64, aarch64, armv7.

## Deliberate differences from PHP

| Change | Reason |
| --- | --- |
| A failed notification with no HTTP response counts as not sent | PHP reported it as delivered |
| Unknown ids on `DELETE` and token reset are 404 | PHP answered 500 |
| Ping targets may not start with `-` | Would be read as a `ping` option |
| Lists are not capped at 200 rows | PocketBase paging artefact |
| Alerts without a record id are not adopted | Only needed when upgrading PocketBase data |
| Empty `live`/`host` are `{}` instead of `[]` | PHP array encoding artefact |
| `migrate` needs no credentials | The database is local |
