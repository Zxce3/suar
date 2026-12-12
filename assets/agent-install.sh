#!/usr/bin/env bash
# Suar agent installer. Served by your dashboard at /install/agent.sh
#
#   curl -fsSL __URL__/install/agent.sh | sudo bash -s -- --token spk_...
#
# Downloads the agent (one static binary), tests the token and starts a
# systemd service. Run with --help for options.
set -euo pipefail

URL="__URL__"
VERSION="__VERSION__"
RELEASES="${SUAR_RELEASE_URL:-https://github.com/Zxce3/suar/releases/download}"
TOKEN="${SUAR_AGENT_TOKEN:-}"
INTERVAL="${SUAR_INTERVAL:-5}"
DIR="/opt/suar"
RUN_USER="suar"
UNIT="suar-agent"
SERVICE=1
DEPS=1
INSECURE=0
ACTION="install"

usage() {
    cat <<EOF
Suar agent installer

Usage: install.sh --token TOKEN [options]

  --token TOKEN     server token from Settings -> Add server (or SUAR_AGENT_TOKEN)
  --url URL         dashboard address (default: ${URL:-none, required})
  --interval N      seconds between reports (default: 5)
  --dir PATH        install folder (default: /opt/suar)
  --user NAME       user the service runs as (default: suar, created if missing)
  --no-service      do not create a systemd service, only install and test
  --no-deps         do not try to install curl or CA certificates
  --insecure        allow a plain http:// dashboard (the token is then sent in clear text)
  --update          download the latest agent and restart the service
  --uninstall       stop and remove the service and the agent
  -h, --help        show this help
EOF
}

say() { printf '==> %s\n' "$*"; }
warn() { printf 'warning: %s\n' "$*" >&2; }
die() { printf 'error: %s\n' "$*" >&2; exit 1; }

while [ $# -gt 0 ]; do
    case "$1" in
        --token) TOKEN="${2:-}"; shift 2 || die "--token needs a value" ;;
        --token=*) TOKEN="${1#*=}"; shift ;;
        --url) URL="${2:-}"; shift 2 || die "--url needs a value" ;;
        --url=*) URL="${1#*=}"; shift ;;
        --interval) INTERVAL="${2:-}"; shift 2 || die "--interval needs a value" ;;
        --interval=*) INTERVAL="${1#*=}"; shift ;;
        --dir) DIR="${2:-}"; shift 2 || die "--dir needs a value" ;;
        --dir=*) DIR="${1#*=}"; shift ;;
        --user) RUN_USER="${2:-}"; shift 2 || die "--user needs a value" ;;
        --user=*) RUN_USER="${1#*=}"; shift ;;
        --no-service) SERVICE=0; shift ;;
        --no-deps) DEPS=0; shift ;;
        --insecure) INSECURE=1; shift ;;
        --update) ACTION="update"; shift ;;
        --uninstall) ACTION="uninstall"; shift ;;
        -h|--help) usage; exit 0 ;;
        *) die "unknown option: $1 (try --help)" ;;
    esac
done

URL="${URL%/}"
case "$DIR" in /*) ;; *) die "--dir must be an absolute path" ;; esac
case "$INTERVAL" in ''|*[!0-9]*) die "--interval must be a number" ;; esac
[ "$INTERVAL" -ge 1 ] || die "--interval must be at least 1"

if [ "$SERVICE" -eq 1 ]; then
    ENV_FILE="/etc/${UNIT}.env"
    UNIT_FILE="/etc/systemd/system/${UNIT}.service"
else
    ENV_FILE="$DIR/agent.env"
    UNIT_FILE=""
fi

# The token and the agent code travel over this connection, so plain http needs an explicit opt-in.
require_https() {
    case "$URL" in
        http://*)
            [ "$INSECURE" -eq 1 ] || die "the dashboard URL must use https, or the token would be sent in clear text. Use an https:// address, or pass --insecure to allow plain http."
            warn "using plain http: the token and the agent download are not encrypted"
            ;;
    esac
}

need_root() {
    [ "$(id -u)" -eq 0 ] || die "run this as root (for example with sudo), or add --no-service to install without a system service"
}

has_systemd() {
    command -v systemctl >/dev/null 2>&1 && [ -d /run/systemd/system ]
}

has_ca_certificates() {
    [ -s /etc/ssl/certs/ca-certificates.crt ] || [ -s /etc/pki/tls/certs/ca-bundle.crt ] \
        || [ -s /etc/ssl/ca-bundle.pem ] || [ -s /etc/ssl/cert.pem ]
}

deps_ok() {
    command -v curl >/dev/null 2>&1 || return 1
    case "$URL" in https://*) has_ca_certificates ;; *) return 0 ;; esac
}

install_deps() {
    if command -v apt-get >/dev/null 2>&1; then
        apt-get update -qq
        DEBIAN_FRONTEND=noninteractive apt-get install -y -qq curl ca-certificates
    elif command -v dnf >/dev/null 2>&1; then
        dnf install -y -q curl ca-certificates
    elif command -v yum >/dev/null 2>&1; then
        yum install -y -q curl ca-certificates
    elif command -v apk >/dev/null 2>&1; then
        apk add --no-cache curl ca-certificates
    elif command -v zypper >/dev/null 2>&1; then
        zypper -n install curl ca-certificates
    else
        return 1
    fi
}

ensure_deps() {
    deps_ok && return 0
    if [ "$DEPS" -eq 1 ]; then
        need_root
        say "Installing curl and CA certificates"
        install_deps || die "no supported package manager found. Install curl and CA certificates, then run this again."
    fi
    deps_ok || die "curl and CA certificates are required"
}

remove_install() {
    if [ "$SERVICE" -eq 1 ] && has_systemd; then
        systemctl disable --now "$UNIT" >/dev/null 2>&1 || true
        rm -f "$UNIT_FILE"
        systemctl daemon-reload || true
    fi
    rm -f "$ENV_FILE" "$DIR/suar" "$DIR/agent.env" "$DIR"/.agent.*
    # Only an empty folder is removed, so --dir can never take other files with it.
    rmdir "$DIR" 2>/dev/null || true
    say "Removed the agent ($DIR${UNIT_FILE:+, $UNIT_FILE}, $ENV_FILE)."
    if [ "$SERVICE" -eq 1 ]; then
        say "The '$RUN_USER' user was left in place."
    fi
}

agent_arch() {
    case "$(uname -m)" in
        x86_64|amd64) echo x86_64 ;;
        aarch64|arm64) echo aarch64 ;;
        armv7*|armv8l) echo armv7 ;;
        *) die "unsupported architecture: $(uname -m) (x86_64, aarch64 and armv7 are supported)" ;;
    esac
}

# Prints the HTTP status, or 000 when nothing answered.
fetch() {
    local redirects="=https"
    [ "$INSECURE" -eq 1 ] && redirects="=http,https"
    curl -sSL --proto-redir "$redirects" --connect-timeout 10 --max-time 300 -o "$2" -w '%{http_code}' "$1" || true
}

# The dashboard only has its own build; other architectures come from the matching release.
download_release() {
    local arch="$1" tmp="$2" sums expected actual base
    case "$VERSION" in
        v[0-9]*) ;;
        *) die "the dashboard runs $VERSION, which is not a release, and has no $arch agent. Copy a suar binary for $arch to $DIR/suar yourself." ;;
    esac
    base="$RELEASES/$VERSION/suar-$arch"
    say "Downloading the $arch agent from $base"
    [ "$(fetch "$base" "$tmp")" = 200 ] || die "could not download $base"
    sums="$(mktemp "$DIR/.agent.XXXXXX")"
    [ "$(fetch "$base.sha256" "$sums")" = 200 ] || { rm -f "$sums"; die "could not download the checksum $base.sha256"; }
    expected="$(awk 'NR==1 {print $1}' "$sums")"
    rm -f "$sums"
    actual="$(sha256sum "$tmp" | awk '{print $1}')"
    [ -n "$expected" ] && [ "$expected" = "$actual" ] || die "checksum mismatch for $base: the download is damaged or not genuine"
}

download_agent() {
    [[ "$URL" =~ ^https?:// ]] || die "dashboard URL missing or invalid. Pass --url https://your-dashboard"
    local arch tmp status
    arch="$(agent_arch)"
    mkdir -p "$DIR"
    tmp="$(mktemp "$DIR/.agent.XXXXXX")"
    # shellcheck disable=SC2064
    trap "rm -f '$DIR'/.agent.*" EXIT
    say "Downloading the agent from $URL/download/agent"
    status="$(fetch "$URL/download/agent?arch=$arch" "$tmp")"
    case "$status" in
        200) ;;
        404) download_release "$arch" "$tmp" ;;
        *) die "could not download the agent (HTTP $status). Is $URL reachable from this server?" ;;
    esac
    [ "$(head -c 4 "$tmp" | od -An -tx1 | tr -d ' \n')" = 7f454c46 ] || die "the download is not the agent. Check the dashboard URL."
    chmod 0755 "$tmp"
    "$tmp" --version >/dev/null || die "the downloaded agent does not run on this machine"
    mv -f "$tmp" "$DIR/suar"
}

test_agent() {
    say "Testing the token with one report"
    SUAR_URL="$URL" SUAR_AGENT_TOKEN="$TOKEN" SUAR_INTERVAL="$INTERVAL" \
        "$DIR/suar" agent --once \
        || die "the test report failed (see the message above). Nothing was started."
}

# ---- uninstall ---------------------------------------------------------------------------
if [ "$ACTION" = "uninstall" ]; then
    [ "$SERVICE" -eq 0 ] || need_root
    remove_install
    exit 0
fi

umask 022

# ---- update ------------------------------------------------------------------------------
if [ "$ACTION" = "update" ]; then
    [ "$SERVICE" -eq 0 ] || need_root
    require_https
    ensure_deps
    download_agent
    if [ "$SERVICE" -eq 1 ] && has_systemd; then
        systemctl restart "$UNIT"
        say "Updated and restarted $UNIT."
    else
        say "Updated $DIR/suar."
    fi
    exit 0
fi

# ---- install -----------------------------------------------------------------------------
[ -n "$TOKEN" ] || die "a token is required. Pass --token TOKEN (Settings -> Add server)"
[[ "$TOKEN" =~ ^[A-Za-z0-9_-]+$ ]] || die "the token looks invalid"
[ "$(uname -s)" = "Linux" ] || die "the agent only supports Linux"
require_https
[ "$SERVICE" -eq 0 ] || need_root
ensure_deps

download_agent
test_agent

umask 077
mkdir -p "$(dirname "$ENV_FILE")"
{
    echo "SUAR_URL=$URL"
    echo "SUAR_AGENT_TOKEN=$TOKEN"
    echo "SUAR_INTERVAL=$INTERVAL"
} > "$ENV_FILE"
chmod 600 "$ENV_FILE"
umask 022

if [ "$SERVICE" -eq 0 ]; then
    say "Installed without a service."
    echo
    echo "Run it with:"
    echo "  set -a; . $ENV_FILE; set +a; $DIR/suar agent"
    exit 0
fi

has_systemd || die "systemd was not found. Re-run with --no-service and start the agent yourself."

if ! id "$RUN_USER" >/dev/null 2>&1; then
    if useradd --system --no-create-home --shell /usr/sbin/nologin "$RUN_USER" 2>/dev/null \
        || adduser -S -H -s /sbin/nologin "$RUN_USER" 2>/dev/null; then
        say "Created the '$RUN_USER' user"
    else
        warn "could not create the '$RUN_USER' user, the service will run as root"
        RUN_USER="root"
    fi
fi

cat > "$UNIT_FILE" <<EOF
[Unit]
Description=Suar agent
After=network-online.target
Wants=network-online.target

[Service]
User=$RUN_USER
EnvironmentFile=$ENV_FILE
ExecStart=$DIR/suar agent
Restart=always
RestartSec=5
NoNewPrivileges=true
ProtectSystem=strict
ProtectHome=true
PrivateTmp=true

[Install]
WantedBy=multi-user.target
EOF

systemctl daemon-reload
systemctl enable --now "$UNIT" >/dev/null
sleep 2
if systemctl is-active --quiet "$UNIT"; then
    say "The agent is running as the '$UNIT' service."
else
    systemctl --no-pager status "$UNIT" || true
    die "the service did not start. See: journalctl -u $UNIT"
fi

cat <<EOF

Done. The server should show as online on your dashboard within a few seconds.

  status:     systemctl status $UNIT
  logs:       journalctl -u $UNIT -f
  update:     curl -fsSL $URL/install/agent.sh | sudo bash -s -- --update$([ "$INSECURE" -eq 1 ] && echo ' --insecure')
  uninstall:  curl -fsSL $URL/install/agent.sh | sudo bash -s -- --uninstall
EOF
