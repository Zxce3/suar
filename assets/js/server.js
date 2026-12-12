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

function drawServerChart(def) {
    drawChart($('#c-' + def.id), def, history, 'No reports in the last ' + range + '.' + (server && server.last_seen ? ' Last one ' + ago(server.last_seen) + '.' : ''));
}

const drawAll = () => { if (history) defs.forEach(drawServerChart); };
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
