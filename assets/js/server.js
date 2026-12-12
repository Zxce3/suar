const id = new URLSearchParams(location.search).get('id') || '';
const path = '/api/servers/' + encodeURIComponent(id);
const RANGES = [['1h', 3600], ['6h', 21600], ['24h', 86400], ['7d', 604800]];
let range = '', server = null, limits = null, history = null;

app.innerHTML = '<div id="head"><p class="loading" role="status">Loading server…</p></div><div id="body" hidden>'
    + '<div id="live"></div>'
    + '<div class="section-head"><h2>History</h2><div class="seg" id="range" role="group" aria-label="History range">' + RANGES.map(([r]) => '<button type="button" data-v="' + r + '">' + r + '</button>').join('') + '</div></div>'
    + '<div class="charts" id="charts"></div><div class="panel" style="margin-top:12px"><h2>Host</h2><dl class="info" id="info"></dl></div></div>';

const whole = (v) => v.toFixed(0) + '%';
const defs = [
    { id: 'cpu', title: 'CPU', series: [['cpu', 'CPU']], max: 100, fmt: whole },
    { id: 'mem', title: 'Memory', series: [['mem', 'Memory'], ['swap', 'Swap']], max: 100, fmt: whole },
    { id: 'net', title: 'Network', series: [['rx_speed', 'Down'], ['tx_speed', 'Up']], unit: 1024, fmt: fmtSpeed },
    { id: 'load', title: 'Load, 1 minute', series: [['load1', 'Load']], fmt: (v) => v.toFixed(2) },
    { id: 'disk', title: 'Disk', series: [['disk', 'Disk']], max: 100, fmt: whole },
];
$('#charts').innerHTML = defs.map((d) => '<div class="panel chart"><h3>' + d.title + '<span class="legend">'
    + (d.series.length > 1 ? d.series.map(([, name], i) => '<span><i class="' + (i ? 'alt' : '') + '"></i>' + name + '</span>').join('') : '') + '</span></h3><div id="c-' + d.id + '"></div></div>').join('');

function renderLive() {
    const s = server, l = s.live || {}, h = s.host || {}, kind = serverState(s), rank = serverRank(s, limits), old = kind === 'offline';
    document.title = s.name + ' · Suar';
    const label = kind === 'on' ? (rank === 'bad' ? 'Over limit' : rank === 'warn' ? 'Near limit' : 'Online') : old ? 'Offline' : 'Waiting for first report';
    morph($('#head'), '<a class="back" href="/dashboard" data-key="back">All servers</a><div class="page-head" data-key="head"><div class="title"><h1>' + flag(s.country_code) + ' ' + esc(s.name) + '</h1>'
        + state(kind === 'on' ? rank : old ? 'off' : 'idle', label) + '</div><span class="dim small">Last report ' + ago(s.last_seen) + '</span></div>');
    $('#body').hidden = false;
    const level = (key, text) => {
        const found = old ? '' : levelOf(l[key], limits && limits[key]);
        return (found ? glyph(found, found === 'bad' ? 'over the limit' : 'close to the limit') + ' ' : '') + text;
    };
    const tile = (term, value, sub) => '<div class="stat"><dt>' + term + '</dt><dd>' + value + '<small>' + (sub || '') + '</small></dd></div>';
    const problems = old ? [] : serverProblems(s, limits);
    morph($('#live'), (old ? '<div class="notice" data-key="notice">' + glyph('off') + ' <b>This server is offline.</b> It last reported ' + esc(when(s.last_seen)) + '. The values below are the last known ones.</div>' : '')
        + (problems.length ? '<div class="notice" data-key="over">' + glyph('bad') + ' <b>Over limit:</b> ' + esc(problems[0].text) + '</div>' : '')
        + (kind === 'waiting' ? '<div class="panel empty" data-key="waiting"><h2>No report yet</h2><p>Run the install command on the server. If you no longer have it, make a new token in Settings.</p></div>' :
            '<dl class="stats four' + (old ? ' stale-data' : '') + '" data-key="tiles">'
            + tile('CPU', level('cpu', fmtPct(l.cpu))) + tile('Memory', level('mem', fmtPct(l.mem)), fmtBytes(l.mem_used) + ' of ' + fmtBytes(l.mem_total))
            + tile('Swap', fmtPct(l.swap)) + tile('Disk', level('disk', fmtPct(l.disk)), fmtBytes(l.disk_used) + ' of ' + fmtBytes(l.disk_total))
            + tile('Load', fmtNum(l.load1), fmtNum(l.load5) + ' · ' + fmtNum(l.load15) + ' (5, 15 min)')
            + tile('Network down', old ? '–' : fmtSpeed(l.rx_speed), old ? '' : fmtSpeed(l.tx_speed) + ' up')
            + tile('Processes', Math.round(l.procs || 0)) + tile(old ? 'Uptime when last seen' : 'Uptime', fmtUptime(l.uptime)) + '</dl>'));
    const rows = [
        ['Hostname', h.hostname], ['OS', h.platform], ['Kernel', h.kernel], ['Architecture', h.arch], ['Processor', h.cpu_model],
        ['Cores', h.cores], ['Memory', h.mem_total ? fmtBytes(h.mem_total) : ''], ['Swap', h.swap_total ? fmtBytes(h.swap_total) : ''], ['Disk', h.disk_total ? fmtBytes(h.disk_total) : ''],
        ['Booted', h.boot_time ? when(h.boot_time) : ''], ['Agent', h.agent], ['Received', l.rx_total ? fmtBytes(l.rx_total) : ''], ['Sent', l.tx_total ? fmtBytes(l.tx_total) : ''], ['Note', s.note],
    ].filter(([, v]) => v);
    morph($('#info'), rows.map(([k, v]) => '<div data-key="' + k + '"><dt>' + k + '</dt><dd>' + esc(v) + '</dd></div>').join(''));
}

// ---- charts ------------------------------------------------------------------------------

function niceMax(v, unit) {
    if (v <= 0) return unit || 1;
    // Rates get round numbers in their own unit (KB, MB), not in bytes.
    const scale = unit ? Math.pow(unit, Math.max(0, Math.floor(Math.log(v) / Math.log(unit)))) : 1;
    const p = Math.pow(10, Math.floor(Math.log10(v / scale)));
    const n = v / scale / p;
    return (n <= 1 ? 1 : n <= 2 ? 2 : n <= 4 ? 4 : n <= 8 ? 8 : 10) * p * scale;
}

/** Index of the point the reader is on, per chart. */
const cursors = new Map();

function drawChart(def) {
    const host = $('#c-' + def.id), points = history.points || [];
    if (!points.length) {
        host.innerHTML = '<div class="nodata">No reports in the last ' + range + '.' + (server && server.last_seen ? ' Last one ' + ago(server.last_seen) + '.' : '') + '</div>';
        return;
    }
    const W = host.clientWidth || 400, H = 170;
    const from = history.from, to = Math.max(history.to, from + 1);
    const values = points.flatMap((p) => def.series.map(([key]) => Number(p[key]) || 0));
    const yMax = def.max || niceMax(Math.max(...values), def.unit);
    const labels = [0, 1, 2, 3, 4].map((i) => def.fmt((yMax * i) / 4));
    const pad = { l: Math.max(...labels.map((t) => t.length)) * 6.5 + 10, r: 8, t: 8, b: 20 };
    const x = (ts) => pad.l + ((ts - from) / (to - from)) * (W - pad.l - pad.r);
    const y = (v) => pad.t + (1 - Math.min(v, yMax) / yMax) * (H - pad.t - pad.b);

    let svg = '';
    labels.forEach((label, i) => {
        const yy = y((yMax * i) / 4);
        svg += '<line class="grid-line" x1="' + pad.l + '" x2="' + (W - pad.r) + '" y1="' + yy + '" y2="' + yy + '"/><text class="axis" x="' + (pad.l - 6) + '" y="' + (yy + 4) + '" text-anchor="end">' + esc(label) + '</text>';
    });
    const span = to - from, steps = W < 420 ? 2 : 4;
    for (let i = 0; i <= steps; i++) {
        const ts = from + (span * i) / steps, d = new Date(ts * 1000);
        const label = span > 172800 ? d.toLocaleDateString([], { month: 'short', day: 'numeric' }) : d.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
        svg += '<text class="axis" x="' + x(ts) + '" y="' + (H - 4) + '" text-anchor="' + (i === 0 ? 'start' : i === steps ? 'end' : 'middle') + '">' + label + '</text>';
    }
    def.series.forEach(([key], i) => {
        const line = points.map((p, j) => (j ? 'L' : 'M') + x(p.ts).toFixed(1) + ' ' + y(Number(p[key]) || 0).toFixed(1)).join(' ');
        if (i === 0) svg += '<path class="area" d="' + line + ' L' + x(points[points.length - 1].ts).toFixed(1) + ' ' + y(0) + ' L' + x(points[0].ts).toFixed(1) + ' ' + y(0) + ' Z"/>';
        svg += '<path class="line' + (i ? ' alt' : '') + '" d="' + line + '"/>';
        if (points.length === 1) svg += '<circle class="dot" cx="' + x(points[0].ts) + '" cy="' + y(Number(points[0][key]) || 0) + '" r="3"/>';
    });
    const describe = (p) => new Date(p.ts * 1000).toLocaleString() + ': ' + def.series.map(([key, name]) => name + ' ' + def.fmt(Number(p[key]) || 0)).join(', ');
    const at = cursors.has(def.id) ? Math.max(0, Math.min(points.length - 1, cursors.get(def.id))) : null;
    if (at !== null) svg += '<line class="cursor" x1="' + x(points[at].ts) + '" x2="' + x(points[at].ts) + '" y1="' + pad.t + '" y2="' + (H - pad.b) + '"/>';
    const focused = document.activeElement === host.firstElementChild;
    host.innerHTML = '<svg viewBox="0 0 ' + W + ' ' + H + '" tabindex="0" role="slider" aria-label="' + esc(def.title) + ' history" aria-valuemin="1" aria-valuemax="' + points.length
        + '" aria-valuenow="' + ((at ?? points.length - 1) + 1) + '" aria-valuetext="' + esc(describe(points[at ?? points.length - 1])) + '">' + svg + '</svg>'
        + (at === null ? '' : '<div class="chart-tip">' + esc(describe(points[at])) + '</div>');
    const el = host.firstElementChild;
    if (focused) el.focus({ preventScroll: true });
    if (at !== null) {
        const tip = $('.chart-tip', host);
        tip.style.left = Math.max(0, Math.min(x(points[at].ts) / W * host.clientWidth + 10, host.clientWidth - tip.offsetWidth)) + 'px';
    }
    const move = (event) => {
        const rect = el.getBoundingClientRect();
        const ts = from + (((event.clientX - rect.left) / rect.width * W - pad.l) / (W - pad.l - pad.r)) * (to - from);
        let best = 0;
        points.forEach((p, i) => { if (Math.abs(p.ts - ts) < Math.abs(points[best].ts - ts)) best = i; });
        if (cursors.get(def.id) !== best) { cursors.set(def.id, best); drawChart(def); }
    };
    el.addEventListener('pointermove', move);
    el.addEventListener('pointerdown', move);
    el.addEventListener('pointerleave', (event) => { if (event.pointerType === 'mouse' && document.activeElement !== el) { cursors.delete(def.id); drawChart(def); } });
    el.addEventListener('keydown', (event) => {
        const step = { ArrowLeft: -1, ArrowRight: 1, Home: -points.length, End: points.length }[event.key];
        if (!step) return;
        event.preventDefault();
        cursors.set(def.id, (cursors.get(def.id) ?? points.length - 1) + step);
        cursors.set(def.id, Math.max(0, Math.min(points.length - 1, cursors.get(def.id))));
        drawChart(def);
    });
}

const drawAll = () => { if (history) defs.forEach(drawChart); };
let resizeTimer;
window.addEventListener('resize', () => { clearTimeout(resizeTimer); resizeTimer = setTimeout(drawAll, 120); });

async function loadHistory() {
    history = await api('GET', path + '/history?range=' + range);
    drawAll();
}

function chooseRange(value) {
    range = value;
    cursors.clear();
    $$('#range button').forEach((b) => b.setAttribute('aria-pressed', b.dataset.v === range));
}
$('#range').addEventListener('click', (e) => {
    if (!e.target.dataset.v) return;
    chooseRange(e.target.dataset.v);
    loadHistory().catch((err) => toast(err.message, true));
});

let historyAt = 0;
poll(5000, async () => {
    try {
        server = await api('GET', path);
    } catch (e) {
        if (e.status === 404) {
            app.innerHTML = '<div class="panel empty"><h2>Server not found</h2><p>It may have been deleted.</p><a class="btn primary" href="/dashboard">Back to servers</a></div>';
            return;
        }
        if (!server) $('#head').innerHTML = failure('this server', e);
        throw e;
    }
    if (!limits) limits = (await api('GET', '/api/settings')).alerts;
    renderLive();
    if (!range) {
        // For a server that went quiet, open a range that still has its data.
        const quiet = server.last_seen ? Date.now() / 1000 - server.last_seen : 0;
        chooseRange((RANGES.find(([, seconds]) => quiet < seconds * 0.9) || RANGES[3])[0]);
    }
    if (Date.now() - historyAt > 30000) {
        await loadHistory();
        historyAt = Date.now();
    }
});
