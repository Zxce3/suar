// Pieces several pages share: state glyphs, meters, server cards, the problem summary,
// uptime ticks and the add-server flow.

const SHAPES = {
    ok: '<circle cx="6" cy="6" r="5"/>',
    warn: '<path d="M6 0.5 11.8 11H.2z"/>',
    bad: '<path d="M6 0 12 6 6 12 0 6z"/>',
    off: '<circle cx="6" cy="6" r="4" fill="none" stroke="currentColor" stroke-width="2.5"/>',
    idle: '<circle cx="6" cy="6" r="4.5" fill="none" stroke="currentColor" stroke-width="1.5" stroke-dasharray="2.4 2"/>',
};
const glyph = (kind, label) => '<svg class="glyph s-' + kind + '" viewBox="0 0 12 12"' + (label ? ' role="img" aria-label="' + esc(label) + '"' : ' aria-hidden="true"') + '>' + SHAPES[kind] + '</svg>';
const state = (kind, text) => '<span class="state s-' + kind + '">' + glyph(kind) + esc(text) + '</span>';
const BEACON = '<svg viewBox="0 0 24 24" aria-hidden="true" fill="currentColor"><circle cx="12" cy="8" r="2.6"/><path d="M10.6 11.6h2.8L16 22H8z"/><path d="M7 13a7 7 0 0 1 0-10M17 3a7 7 0 0 1 0 10" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"/></svg>';

// ---- levels ------------------------------------------------------------------------------

const METRICS = [['cpu', 'CPU'], ['mem', 'Mem'], ['disk', 'Disk']];
const NAMES = { cpu: 'CPU', mem: 'Memory', disk: 'Disk' };
/** How far below a limit a value already counts as close to it. */
const NEAR = 10;

/** `limits` are the alert thresholds; without them (the public page) nothing is judged. */
function levelOf(value, limit) {
    limit = Number(limit) || 0;
    if (!limit) return '';
    return value >= limit ? 'bad' : value >= limit - NEAR ? 'warn' : '';
}

const serverState = (s) => (s.online ? 'on' : s.last_seen ? 'offline' : 'waiting');

/** bad, warn, ok or idle. */
function serverRank(s, limits) {
    if (serverState(s) !== 'on') return s.last_seen ? 'bad' : 'idle';
    const levels = METRICS.map(([key]) => levelOf((s.live || {})[key], limits && limits[key]));
    return levels.includes('bad') ? 'bad' : levels.includes('warn') ? 'warn' : 'ok';
}
const RANK = { bad: 0, warn: 1, ok: 2, idle: 3 };
/** Problems first; otherwise the order the admin chose (the API's). */
const problemsFirst = (list, rank) => list.map((item, i) => [item, i]).sort((a, b) => RANK[rank(a[0])] - RANK[rank(b[0])] || a[1] - b[1]).map(([item]) => item);

function meter(name, key, value, limits, old) {
    value = Number(value) || 0;
    const limit = Number(limits && limits[key]) || 0;
    const level = old ? '' : levelOf(value, limit);
    const note = level === 'bad' ? 'over the limit' : level === 'warn' ? 'close to the limit' : '';
    return '<div class="meter"><span class="name">' + name + '</span><div class="bar"><i class="' + level + '" style="width:' + Math.min(100, value).toFixed(1) + '%"></i>'
        + (limit ? '<b style="left:' + Math.min(99, limit) + '%"></b>' : '') + '</div><span class="val">' + (level ? glyph(level, note) : '') + value.toFixed(0) + '%</span></div>';
}

/** A server as a card, which narrow screens show as a compact row. */
function serverCard(s, limits, linked) {
    const l = s.live || {}, host = s.host || {}, kind = serverState(s), rank = serverRank(s, limits);
    const label = kind === 'on' ? (rank === 'bad' ? 'Over limit' : rank === 'warn' ? 'Near limit' : 'Online')
        : kind === 'offline' ? 'Offline · ' + ago(s.last_seen) : 'Waiting for first report';
    const icon = kind === 'on' ? (rank === 'idle' ? 'ok' : rank) : kind === 'offline' ? 'off' : 'idle';
    const old = kind === 'offline';
    const fact = (term, value) => '<dt>' + term + '</dt><dd>' + value + '</dd>';
    let body = '';
    if (kind !== 'waiting') {
        body = '<div class="meters">' + METRICS.map(([key, name]) => meter(name, key, l[key], limits, old)).join('') + '</div><dl class="facts">'
            + fact('Down', old ? '–' : fmtSpeed(l.rx_speed)) + fact('Up', old ? '–' : fmtSpeed(l.tx_speed))
            + fact(old ? 'Last load' : 'Load', fmtNum(l.load1)) + (old ? fact('Last seen', ago(s.last_seen)) : fact('Uptime', fmtUptime(l.uptime))) + '</dl>';
    }
    const tag = linked ? 'a' : 'div';
    return '<' + tag + ' class="panel server p-' + (kind === 'on' ? rank : old ? 'bad' : 'idle') + (old ? ' stale-data' : '') + '" data-key="' + esc(s.id) + '"'
        + (linked ? ' href="/server?id=' + encodeURIComponent(s.id) + '"' : '') + '>'
        + '<div class="server-head"><span aria-hidden="true">' + flag(s.country_code) + '</span><span class="server-name">' + esc(s.name) + '</span>' + state(icon, label) + '</div>'
        + '<div class="server-sub">' + (old ? 'Last known values' : esc([host.platform, host.arch].filter(Boolean).join(' · ') || s.note || ' ')) + '</div>' + body + '</' + tag + '>';
}

// ---- problems ----------------------------------------------------------------------------

function serverProblems(s, limits) {
    const link = '/server?id=' + encodeURIComponent(s.id);
    if (serverState(s) === 'offline') return [{ key: s.id, name: s.name, link, kind: 'off', text: 'offline, last seen ' + ago(s.last_seen) }];
    if (serverState(s) !== 'on' || !limits) return [];
    const over = METRICS.filter(([key]) => levelOf((s.live || {})[key], limits[key]) === 'bad')
        .map(([key]) => NAMES[key] + ' ' + Math.round((s.live || {})[key]) + '% (limit ' + limits[key] + '%)');
    return over.length ? [{ key: s.id, name: s.name, link, kind: 'bad', text: over.join(', ') }] : [];
}

/** The first thing on the page: what is wrong, by name, or that nothing is. */
function signal(problems, calm) {
    const item = (p) => '<li data-key="' + esc(p.key) + '">' + glyph(p.kind) + (p.link ? '<a href="' + p.link + '">' + esc(p.name) + '</a>' : '<b>' + esc(p.name) + '</b>') + '<span>' + esc(p.text) + '</span></li>';
    if (!problems.length) return '<section class="signal" data-key="signal">' + BEACON + '<div><h2>' + esc(calm) + '</h2></div></section>';
    const shown = problems.slice(0, 6), rest = problems.slice(6);
    return '<section class="signal bad" data-key="signal">' + BEACON + '<div><h2>' + problems.length + (problems.length === 1 ? ' thing needs' : ' things need') + ' attention</h2><ul>' + shown.map(item).join('') + '</ul>'
        + (rest.length ? '<details data-key="more"><summary>' + rest.length + ' more</summary><ul>' + rest.map(item).join('') + '</ul></details>' : '') + '</div></section>';
}

const plural = (n, word) => n + ' ' + word + (n === 1 ? '' : 's');

// ---- uptime ticks ------------------------------------------------------------------------

const TICKS = 60;
/** The check each reader picked, by monitor; none means the latest. */
const picked = new Map();

const resultText = (r) => when(r.ts) + ': ' + (r.ok ? 'up, ' + r.latency + ' ms' : 'failed, no response time');

/** One focusable strip per monitor (arrow keys move through it) with the chosen check spelled out. */
function ticks(key, name, recent) {
    const list = (recent || []).slice(-TICKS);
    if (!list.length) return '<div class="ticks" data-key="ticks">' + '<i class="none"></i>'.repeat(TICKS) + '</div><p class="readout">No checks yet</p>';
    let index = list.findIndex((r) => r.ts === picked.get(key));
    if (index < 0) index = list.length - 1;
    const cells = '<i class="none"></i>'.repeat(TICKS - list.length)
        + list.map((r, i) => '<i class="' + (r.ok ? 'ok' : 'fail') + (picked.has(key) && i === index ? ' sel' : '') + '"></i>').join('');
    const text = resultText(list[index]);
    return '<div class="ticks" data-key="ticks" data-ticks="' + esc(key) + '" tabindex="0" role="slider" aria-label="Recent checks of ' + esc(name) + '" aria-valuemin="1" aria-valuemax="' + list.length
        + '" aria-valuenow="' + (index + 1) + '" aria-valuetext="' + esc(text) + '">' + cells + '</div><p class="readout">' + esc(text) + '</p>';
}

/** Hover, tap and arrow keys on any strip under `root`. `results(key)` gives its checks. */
function bindTicks(root, results, redraw) {
    const choose = (key, index) => {
        const list = results(key).slice(-TICKS);
        const r = list[Math.max(0, Math.min(list.length - 1, index))];
        if (r) picked.set(key, r.ts);
        redraw();
    };
    const fromPointer = (event) => {
        const strip = event.target.closest('[data-ticks]');
        if (!strip) return;
        const rect = strip.getBoundingClientRect();
        const cell = Math.floor((event.clientX - rect.left) / rect.width * TICKS);
        choose(strip.dataset.ticks, cell - (TICKS - results(strip.dataset.ticks).slice(-TICKS).length));
    };
    root.addEventListener('pointerdown', fromPointer);
    root.addEventListener('pointermove', (event) => { if (event.pointerType === 'mouse') fromPointer(event); });
    root.addEventListener('pointerout', (event) => {
        const strip = event.target.closest('[data-ticks]');
        if (strip && event.pointerType === 'mouse' && !strip.contains(event.relatedTarget) && document.activeElement !== strip) {
            picked.delete(strip.dataset.ticks);
            redraw();
        }
    });
    root.addEventListener('keydown', (event) => {
        const strip = event.target.closest('[data-ticks]');
        const step = { ArrowLeft: -1, ArrowDown: -1, ArrowRight: 1, ArrowUp: 1, Home: -TICKS, End: TICKS }[event.key];
        if (!strip || !step) return;
        event.preventDefault();
        choose(strip.dataset.ticks, Number(strip.getAttribute('aria-valuenow')) - 1 + step);
    });
}

// ---- adding a server ---------------------------------------------------------------------

function serverForm(s = {}) {
    return '<label>Name</label><input type="text" name="name" required maxlength="64" autocomplete="off" value="' + esc(s.name) + '">'
        + '<div class="row"><div><label>Country code, for the flag</label><input type="text" name="country_code" maxlength="2" placeholder="DE" value="' + esc(s.country_code) + '"></div>'
        + '<div><label>Order in the list</label><input type="number" name="sort" value="' + esc(s.sort || 0) + '"></div></div>'
        + '<label>Note</label><input type="text" name="note" maxlength="200" value="' + esc(s.note) + '">'
        + '<label class="check"><input type="checkbox" name="public"' + (s.public ? ' checked' : '') + '> Show on the public status page</label>';
}

const serverPayload = (f) => ({ name: f.name, country_code: f.country_code, note: f.note, sort: +f.sort, public: !!f.public });

function addServer(changed) {
    modal('Add a server', serverForm(), { submit: 'Add server', cancel: 'Cancel', onSubmit: async (form) => {
        const f = formData(form);
        const res = await api('POST', '/api/servers', serverPayload(f));
        // After this dialog has closed, so the next one keeps the focus.
        setTimeout(() => showToken(f.name, res.id, res.token, changed));
        changed();
    } });
}

/** The install command, shown once, then a live wait for the first report. */
function showToken(name, id, token, changed) {
    const origin = location.origin;
    const insecure = origin.startsWith('http://') ? ' --insecure' : '';
    const one = 'curl -fsSL ' + origin + '/install/agent.sh | sudo bash -s -- --token ' + token + insecure;
    const manual = 'curl -fsSL ' + origin + '/download/agent -o suar\nchmod +x suar\n./suar agent --url=' + origin + ' --token=' + token;
    const unit = '[Unit]\nDescription=Suar agent\nAfter=network-online.target\n\n[Service]\nExecStart=/opt/suar/suar agent --url=' + origin + ' --token=' + token + '\nRestart=always\nRestartSec=5\n\n[Install]\nWantedBy=multi-user.target';
    let timer = 0;
    const dlg = modal('Install the agent on ' + name, '<p>Run this as root on the Linux server. The token is shown only now.</p><pre><code id="install-command">' + esc(one) + '</code></pre>'
        + '<button type="button" class="primary" data-copy>Copy command</button>'
        + '<p class="small dim">The script downloads one static binary, tests the token and starts a systemd service. To read it first: <code>curl -fsSL ' + esc(origin) + '/install/agent.sh | less</code></p>'
        + '<details><summary class="small">Install by hand instead</summary><pre><code>' + esc(manual) + '</code></pre>'
        + '<p class="small dim">To keep it running, save this as <code>/etc/systemd/system/suar-agent.service</code>:</p><pre><code>' + esc(unit) + '</code></pre></details>'
        + '<p id="first-report" role="status">' + state('idle', 'Waiting for the first report…') + '</p>',
    { onClose: () => clearInterval(timer) });
    $('[data-copy]', dlg).addEventListener('click', () => copyText(one, $('#install-command', dlg)));
    $('[data-copy]', dlg).focus();
    // A new token keeps the old last_seen, so wait for a report newer than now.
    let before;
    const check = async () => {
        try {
            const s = await api('GET', '/api/servers/' + encodeURIComponent(id));
            if (before === undefined) before = s.last_seen;
            if (s.last_seen > before) {
                clearInterval(timer);
                $('#first-report', dlg).innerHTML = state('ok', name + ' is online') + ' <a href="/server?id=' + encodeURIComponent(id) + '">Open its page</a>';
                changed();
            }
        } catch (e) { /* the page's own refresh reports a lost connection */ }
    };
    check();
    timer = setInterval(check, 2000);
}
