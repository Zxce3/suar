#!/usr/bin/env python3
"""Demo data for UI work: 8 servers (one offline, one at its limits), 5 monitors (one down).

    seed.py DATA_DIR            fill an installed database
    seed.py --feed URL          keep the online servers reporting
    add --count 50 to either for a crowded dashboard
"""
import argparse, hashlib, json, math, sqlite3, time, urllib.request

GB = 1024 ** 3
# name, country, platform, cpu, mem, disk, public
SERVERS = [
    ("web-fra-1", "DE", "Debian GNU/Linux 12", 23, 41, 37, 1),
    ("web-fra-2", "DE", "Debian GNU/Linux 12", 31, 48, 39, 1),
    ("db-primary", "NL", "Ubuntu 24.04.5 LTS", 64, 87, 96, 1),
    ("cache-1", "NL", "Alpine Linux v3.21", 9, 62, 18, 0),
    ("worker-sgp", "SG", "Ubuntu 22.04.5 LTS", 47, 55, 61, 1),
    ("edge-jkt", "ID", "Armbian 25.2 bookworm", 12, 34, 44, 0),
    ("backup-hel", "FI", "Rocky Linux 9.5", 4, 22, 71, 0),
    ("mail-nyc", "US", "Debian GNU/Linux 11", 18, 57, 66, 1),
]
OFFLINE = "mail-nyc"
# name, type, target, up, latency, public
MONITORS = [
    ("Website", "http", "https://example.com", 1, 142, 1),
    ("API health", "http", "https://api.example.com/health", 1, 88, 1),
    ("Postgres", "tcp", "db.internal.example:5432", 1, 3.2, 0),
    ("Gateway", "ping", "gw.example.net", 1, 12.4, 0),
    ("Checkout", "http", "https://shop.example.com/checkout", 0, 10000, 1),
]

def servers(count):
    for i in range(count):
        base = SERVERS[i % len(SERVERS)]
        name = base[0] if i < len(SERVERS) else f"{base[0]}-{i // len(SERVERS) + 1}"
        yield (name,) + base[1:]

def token(name):
    return "spk_demo_" + name

def live(cpu, mem, disk, t=0.0):
    wobble = math.sin(t / 7 + cpu)
    cpu = max(1, cpu + wobble * 3)
    return dict(cpu=round(cpu, 1), mem=mem, mem_used=mem / 100 * 16 * GB, mem_total=16 * GB,
                swap=4, swap_used=0.16 * GB, swap_total=4 * GB, disk=disk,
                disk_used=disk / 100 * 160 * GB, disk_total=160 * GB,
                load1=round(cpu / 25, 2), load5=round(cpu / 27, 2), load15=round(cpu / 30, 2),
                rx_speed=int(40000 + cpu * 2100 + wobble * 9000), tx_speed=int(12000 + cpu * 900),
                rx_total=(20 + cpu) * GB, tx_total=(6 + cpu / 3) * GB, uptime=350000 + int(cpu) * 9000, procs=180 + int(cpu))

def host(name, platform):
    return dict(hostname=name + ".example.net", platform=platform, kernel="6.8.0-51-generic", arch="x86_64",
                cpu_model="AMD EPYC 7543 32-Core Processor", cores=8, mem_total=16 * GB, swap_total=4 * GB,
                disk_total=160 * GB, boot_time=int(time.time()) - 350000, agent="v0.1.0")

def seed(data_dir, count):
    db = sqlite3.connect(data_dir + "/suar.db", timeout=20)
    now = int(time.time())
    for i, (name, cc, platform, cpu, mem, disk, public) in enumerate(servers(count)):
        sid = f"demo{i:011d}"
        seen = now - 11500 if name == OFFLINE else now
        db.execute("INSERT INTO servers (id,name,token_hash,country_code,note,public,sort,last_seen,last_history,host,live)"
                   " VALUES (?,?,?,?,?,?,?,?,?,?,?)",
                   (sid, name, hashlib.sha256(token(name).encode()).hexdigest(), cc, "", public, i, seen, now,
                    json.dumps(host(name, platform)), json.dumps(live(cpu, mem, disk))))
        for minute in range(0, 24 * 60 if i < 8 else 0):
            ts = seen - minute * 60
            m = live(cpu, mem, disk, minute * 1.3)
            cols = "cpu mem swap disk load1 load5 load15 rx_speed tx_speed rx_total tx_total uptime procs".split()
            db.execute(f"INSERT INTO metrics (server,ts,{','.join(cols)}) VALUES (?,?,{','.join('?' * len(cols))})",
                       (sid, ts, *[m[c] for c in cols]))
    for i, (name, kind, target, up, latency, public) in enumerate(MONITORS):
        mid = f"mon{i:012d}"
        # A long interval and a fresh last_run keep the worker from replacing the made-up results.
        db.execute("INSERT INTO monitors (id,name,type,target,interval,timeout,public,last_run,last_ok,last_latency,fail_streak)"
                   " VALUES (?,?,?,?,86400,10,?,?,?,?,?)",
                   (mid, name, kind, target, public, now, up, latency if up else 0, 0 if up else 6))
        for n in range(90):
            ok = 1 if up and n != 37 + i else int(n > 5 and up == 0)
            db.execute("INSERT INTO monitor_results (monitor,ts,ok,latency,status,error) VALUES (?,?,?,?,?,?)",
                       (mid, now - n * 60, ok, round(latency * (1 + 0.2 * math.sin(n / 3 + i)), 1) if ok else 0,
                        200 if ok else 0, "" if ok else "Connection timed out"))
    for key, value in [("public_status", True), ("site_title", "Example Status"),
                       ("alerts", dict(offline_after=60, cpu=80, mem=90, disk=95, sustain=60, monitor_fails=3))]:
        db.execute("INSERT OR REPLACE INTO settings (key,value) VALUES (?,?)", (key, json.dumps(value)))
    db.commit()

def feed(url, count):
    t = 0
    while True:
        for name, _cc, platform, cpu, mem, disk, _public in servers(count):
            if name == OFFLINE:
                continue
            body = json.dumps(dict(metrics=live(cpu, mem, disk, t), host=host(name, platform))).encode()
            request = urllib.request.Request(url + "/api/agent/report", body, {"Authorization": "Bearer " + token(name)})
            urllib.request.urlopen(request, timeout=10).read()
        t += 3
        time.sleep(3)

if __name__ == "__main__":
    args = argparse.ArgumentParser()
    args.add_argument("target")
    args.add_argument("--feed", action="store_true")
    args.add_argument("--count", type=int, default=8)
    a = args.parse_args()
    (feed if a.feed else seed)(a.target, a.count)
