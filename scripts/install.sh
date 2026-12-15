#!/usr/bin/env bash
# Installs or updates the Suar dashboard as a systemd service.
#
#   curl -fsSLO https://raw.githubusercontent.com/Zxce3/suar/master/scripts/install.sh
#   sudo bash install.sh
#
# Run it again to update. `--uninstall` removes the service and binary and keeps the data.
# SUAR_ROOT=/some/dir installs into that folder without touching users or systemd (for testing).
set -euo pipefail

BASE="${SUAR_RELEASE_URL:-https://github.com/Zxce3/suar/releases/latest/download}"
ROOT="${SUAR_ROOT:-}"
BIN="$ROOT/usr/local/bin/suar"
DATA="$ROOT/var/lib/suar"
UNIT="$ROOT/etc/systemd/system/suar.service"

say() { printf '==> %s\n' "$*"; }
die() { printf 'error: %s\n' "$*" >&2; exit 1; }

case "${1:-}" in
    ''|--uninstall) ;;
    *) die "unknown option: $1 (only --uninstall)" ;;
esac
[ -n "$ROOT" ] || [ "$(id -u)" -eq 0 ] || die "run this as root, for example with sudo"

if [ "${1:-}" = --uninstall ]; then
    if [ -z "$ROOT" ]; then
        systemctl disable --now suar >/dev/null 2>&1 || true
    fi
    rm -f "$UNIT" "$BIN"
    [ -n "$ROOT" ] || systemctl daemon-reload
    say "Removed the service and binary. Your data is still in $DATA"
    exit 0
fi

case "$(uname -m)" in
    x86_64|amd64) arch=x86_64 ;;
    aarch64|arm64) arch=aarch64 ;;
    armv7*|armv8l) arch=armv7 ;;
    *) die "unsupported architecture: $(uname -m)" ;;
esac
command -v curl >/dev/null || die "curl is required"
[ -n "$ROOT" ] || [ -d /run/systemd/system ] || die "this script needs systemd"

tmp="$(mktemp -d)"
trap 'rm -f "$tmp/suar-$arch" "$tmp/suar-$arch.sha256"; rmdir "$tmp"' EXIT
say "Downloading suar for $arch"
curl -fsSL "$BASE/suar-$arch" -o "$tmp/suar-$arch"
curl -fsSL "$BASE/suar-$arch.sha256" -o "$tmp/suar-$arch.sha256"
(cd "$tmp" && sha256sum -c "suar-$arch.sha256" >/dev/null) || die "checksum mismatch: not installing"

mkdir -p "$(dirname "$BIN")" "$(dirname "$UNIT")" "$DATA"
chmod 0700 "$DATA"
install -m 0755 "$tmp/suar-$arch" "$BIN"

if [ -z "$ROOT" ]; then
    id suar >/dev/null 2>&1 || useradd --system --no-create-home --shell /usr/sbin/nologin suar
    chown suar:suar "$DATA"
fi

# An existing unit is kept, so your edits survive an update.
if [ ! -f "$UNIT" ]; then
    cat > "$UNIT" <<'EOF'
[Unit]
Description=Suar dashboard
After=network-online.target
Wants=network-online.target

[Service]
User=suar
Environment=SUAR_DATA_DIR=/var/lib/suar
# Behind a reverse proxy on the same machine:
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
EOF
fi

if [ -n "$ROOT" ]; then
    say "Installed into $ROOT"
    exit 0
fi

systemctl daemon-reload
if [ -f "$DATA/suar.db" ]; then
    systemctl enable suar >/dev/null 2>&1
    systemctl restart suar
    say "Updated and restarted suar"
else
    cat <<EOF

Installed. Create the administrator, then start the service:

  sudo -u suar env SUAR_DATA_DIR=/var/lib/suar suar install
  sudo systemctl enable --now suar

The dashboard listens on http://127.0.0.1:8000. For HTTPS and other servers, see
https://github.com/Zxce3/suar/blob/master/docs/quickstart.md
EOF
fi
