CREATE TABLE admin (
    id            INTEGER PRIMARY KEY CHECK (id = 1),
    email         TEXT NOT NULL,
    password_hash TEXT NOT NULL
);

-- Server-wide secrets, such as the key that signs the login form token.
CREATE TABLE secrets (
    name  TEXT PRIMARY KEY,
    value BLOB NOT NULL
);

CREATE TABLE sessions (
    id_hash TEXT PRIMARY KEY,
    csrf    TEXT NOT NULL,
    expires INTEGER NOT NULL
);

CREATE TABLE login_failures (
    key TEXT NOT NULL,
    ts  INTEGER NOT NULL
);
CREATE INDEX idx_login_failures ON login_failures (key, ts);

CREATE TABLE servers (
    id           TEXT PRIMARY KEY,
    name         TEXT NOT NULL,
    token_hash   TEXT NOT NULL,
    country_code TEXT NOT NULL DEFAULT '',
    note         TEXT NOT NULL DEFAULT '',
    public       INTEGER NOT NULL DEFAULT 0,
    sort         INTEGER NOT NULL DEFAULT 0,
    last_seen    INTEGER NOT NULL DEFAULT 0,
    last_history INTEGER NOT NULL DEFAULT 0,
    host         TEXT,
    live         TEXT
);
CREATE UNIQUE INDEX idx_servers_token ON servers (token_hash);

CREATE TABLE metrics (
    server   TEXT NOT NULL REFERENCES servers (id) ON DELETE CASCADE,
    ts       INTEGER NOT NULL,
    cpu      REAL NOT NULL DEFAULT 0,
    mem      REAL NOT NULL DEFAULT 0,
    swap     REAL NOT NULL DEFAULT 0,
    disk     REAL NOT NULL DEFAULT 0,
    load1    REAL NOT NULL DEFAULT 0,
    load5    REAL NOT NULL DEFAULT 0,
    load15   REAL NOT NULL DEFAULT 0,
    rx_speed REAL NOT NULL DEFAULT 0,
    tx_speed REAL NOT NULL DEFAULT 0,
    rx_total REAL NOT NULL DEFAULT 0,
    tx_total REAL NOT NULL DEFAULT 0,
    uptime   REAL NOT NULL DEFAULT 0,
    procs    REAL NOT NULL DEFAULT 0
);
CREATE INDEX idx_metrics_server_ts ON metrics (server, ts);
CREATE INDEX idx_metrics_ts ON metrics (ts);

CREATE TABLE monitors (
    id            TEXT PRIMARY KEY,
    name          TEXT NOT NULL,
    type          TEXT NOT NULL,
    target        TEXT NOT NULL,
    interval      INTEGER NOT NULL DEFAULT 60,
    timeout       INTEGER NOT NULL DEFAULT 10,
    expect_status INTEGER NOT NULL DEFAULT 0,
    enabled       INTEGER NOT NULL DEFAULT 1,
    public        INTEGER NOT NULL DEFAULT 0,
    last_run      INTEGER NOT NULL DEFAULT 0,
    last_ok       INTEGER NOT NULL DEFAULT 0,
    last_latency  REAL NOT NULL DEFAULT 0,
    fail_streak   INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE monitor_results (
    monitor TEXT NOT NULL REFERENCES monitors (id) ON DELETE CASCADE,
    ts      INTEGER NOT NULL,
    ok      INTEGER NOT NULL,
    latency REAL NOT NULL DEFAULT 0,
    status  INTEGER NOT NULL DEFAULT 0,
    error   TEXT NOT NULL DEFAULT ''
);
CREATE INDEX idx_results_monitor_ts ON monitor_results (monitor, ts);
CREATE INDEX idx_results_ts ON monitor_results (ts);

CREATE TABLE alert_events (
    id       TEXT PRIMARY KEY,
    kind     TEXT NOT NULL,
    ref      TEXT NOT NULL,
    subject  TEXT NOT NULL,
    message  TEXT NOT NULL,
    ts       INTEGER NOT NULL,
    resolved INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX idx_alerts_ts ON alert_events (ts);
CREATE INDEX idx_alerts_ref ON alert_events (kind, ref);

CREATE TABLE settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
