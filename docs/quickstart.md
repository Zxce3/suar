# From nothing to two monitored servers

You need one Linux server for the dashboard, a second one to monitor, and for HTTPS a domain name
whose DNS points at the first. The examples use `status.example.com`.

## 1. Install the dashboard

```bash
curl -fsSLO https://raw.githubusercontent.com/Zxce3/suar/master/scripts/install.sh
less install.sh          # read what you are about to run
sudo bash install.sh
sudo -u suar env SUAR_DATA_DIR=/var/lib/suar suar install
sudo systemctl enable --now suar
```

## 2. Add HTTPS

[Caddy](https://caddyserver.com/docs/install) obtains and renews the certificate itself.
Ports 80 and 443 must be reachable. Put this in `/etc/caddy/Caddyfile`:

```
status.example.com {
    reverse_proxy 127.0.0.1:8000
}
```

```bash
sudo systemctl reload caddy
```

Open `https://status.example.com` and sign in. If you use nginx instead, see the README.

## 3. Add the servers

In the dashboard choose **Add server**, give it a name and copy the command. Run it on that server:

```bash
curl -fsSL https://status.example.com/install/agent.sh | sudo bash -s -- --token spk_...
```

It turns online within seconds. Repeat for each server, the dashboard host included.

## 4. Turn on alerts

**Settings → Notifications**: choose a channel, save, then **Send a test**. An alert that cannot
be delivered is retried for a day, and the settings page shows the last error.

The dashboard cannot report its own outage. Watch it from somewhere else.

## Without a domain: a private network only

On a VPN or a LAN you trust (WireGuard, Tailscale), you can skip HTTPS. Set the listen address to the
private IP with `sudo systemctl edit suar`:

```ini
[Service]
Environment=SUAR_LISTEN=10.0.0.1:8000
```

Restart with `sudo systemctl restart suar`. The command shown by **Add server** then includes
`--insecure`. Over plain HTTP the agent token and your password are not encrypted by Suar, so do not
do this on a public address.

## Restore a backup

```bash
sudo systemctl stop suar
sudo install -o suar -g suar -m 0600 backup.db /var/lib/suar/suar.db
sudo rm -f /var/lib/suar/suar.db-wal /var/lib/suar/suar.db-shm
sudo systemctl start suar
```

Back up with `sudo sqlite3 /var/lib/suar/suar.db ".backup /root/suar-backup.db"`.

## Update and uninstall

- Dashboard: run `sudo bash install.sh` again. Uninstall with `sudo bash install.sh --uninstall`;
  the data in `/var/lib/suar` stays until you delete it yourself.
- Agents: `curl -fsSL https://status.example.com/install/agent.sh | sudo bash -s -- --update`
  (or `--uninstall`).
