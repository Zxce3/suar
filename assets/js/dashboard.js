const read = (key, fallback) => { try { return localStorage.getItem(key) || fallback; } catch (e) { return fallback; } };
const view = { servers: null, monitors: [], limits: null, filter: 'all', q: '', mode: read('view', 'cards') };
const narrow = window.matchMedia('(max-width: 720px)');

app.innerHTML = '<div class="page-head"><h1>Servers</h1><div class="toolbar">'
    + '<input class="search" type="search" id="q" placeholder="Search servers" aria-label="Search servers">'
    + '<div class="seg" id="filter" role="group" aria-label="Filter"><button type="button" data-v="all">All</button><button type="button" data-v="online">Online</button><button type="button" data-v="offline">Offline</button></div>'
    + '<div class="seg" id="view" role="group" aria-label="Layout"><button type="button" data-v="cards">Cards</button><button type="button" data-v="table">Table</button></div>'
    + '<button type="button" class="primary" id="add-server">Add server</button></div></div>'
    + '<div id="out"><p class="loading" role="status">Loading servers…</p></div>';
const out = $('#out');

function row(s) {
    const l = s.live || {}, kind = serverState(s), rank = serverRank(s, view.limits), old = kind === 'offline';
    const label = kind === 'on' ? (rank === 'bad' ? 'Over limit' : rank === 'warn' ? 'Near limit' : 'Online') : old ? 'Offline' : 'Waiting';
    const cell = (key) => '<td>' + (kind === 'waiting' ? '–' : meter('', key, l[key], view.limits, old)) + '</td>';
    return '<tr data-key="' + esc(s.id) + '"' + (old ? ' class="stale-data"' : '') + '><td><a href="/server?id=' + encodeURIComponent(s.id) + '">' + esc(s.name) + '</a></td><td>' + state(kind === 'on' ? rank : old ? 'off' : 'idle', label) + '</td>'
        + METRICS.map(([key]) => cell(key)).join('')
        + '<td>' + (kind === 'on' ? fmtSpeed(l.rx_speed) : '–') + '</td><td>' + (kind === 'on' ? fmtSpeed(l.tx_speed) : '–') + '</td><td>' + (kind === 'on' ? fmtNum(l.load1) : '–') + '</td><td>' + (kind === 'on' ? fmtUptime(l.uptime) : 'seen ' + ago(s.last_seen)) + '</td></tr>';
}

function stats(all) {
    const online = all.filter((s) => s.online);
    const sum = (list, key) => list.reduce((t, s) => t + (Number((s.live || {})[key]) || 0), 0);
    return '<dl class="stats six" data-key="stats">' + [
        ['Online', online.length + ' of ' + all.length], ['Offline', all.filter((s) => serverState(s) === 'offline').length],
        ['Download', fmtSpeed(sum(online, 'rx_speed'))], ['Upload', fmtSpeed(sum(online, 'tx_speed'))],
        ['Received', fmtBytes(sum(all, 'rx_total'))], ['Sent', fmtBytes(sum(all, 'tx_total'))],
    ].map(([term, value]) => '<div class="stat"><dt>' + term + '</dt><dd>' + value + '</dd></div>').join('') + '</dl>';
}

function render() {
    if (view.servers === null) return;
    $$('#filter button').forEach((b) => b.setAttribute('aria-pressed', b.dataset.v === view.filter));
    $$('#view button').forEach((b) => b.setAttribute('aria-pressed', b.dataset.v === view.mode));
    const all = view.servers;
    // With no servers yet the toolbar has nothing to act on, and the empty state holds the button.
    $('.toolbar').hidden = !all.length;
    if (!all.length) {
        morph(out, '<div class="panel empty" data-key="empty"><h2>Add your first server</h2><p>Name it, run one command on it, and watch it come online here. It takes about a minute.</p><button type="button" class="primary" data-add>Add server</button></div>');
        return;
    }
    const problems = all.flatMap((s) => serverProblems(s, view.limits))
        .concat(view.monitors.filter((m) => m.enabled && m.last_run && !m.last_ok).map((m) => ({ key: m.id, name: m.name, link: '/monitors', kind: 'bad', text: 'monitor is down' })));
    const calm = 'All clear. ' + plural(all.length, 'server') + (view.monitors.length ? ' and ' + plural(view.monitors.length, 'monitor') : '') + ' with nothing to report.';
    const q = view.q.toLowerCase();
    const shown = problemsFirst(all.filter((s) => (view.filter === 'all' || (view.filter === 'online') === s.online)
        && (!q || (s.name + ' ' + (s.note || '') + ' ' + ((s.host || {}).platform || '')).toLowerCase().includes(q))), (s) => serverRank(s, view.limits));
    let list;
    if (!shown.length) {
        list = '<div class="panel empty" data-key="none"><p>No servers match this search and filter.</p></div>';
    } else if (view.mode === 'table' && !narrow.matches) {
        list = '<div class="panel table-wrap" data-key="table"><table><thead><tr><th>Server</th><th>State</th><th>CPU</th><th>Memory</th><th>Disk</th><th>Down</th><th>Up</th><th>Load</th><th>Uptime</th></tr></thead><tbody>' + shown.map(row).join('') + '</tbody></table></div>';
    } else {
        list = '<div class="servers" data-key="cards">' + shown.map((s) => serverCard(s, view.limits, true)).join('') + '</div>';
    }
    morph(out, signal(problems, calm) + stats(all) + list);
}

$('#q').addEventListener('input', (e) => { view.q = e.target.value; render(); });
$('#filter').addEventListener('click', (e) => { if (e.target.dataset.v) { view.filter = e.target.dataset.v; render(); } });
$('#view').addEventListener('click', (e) => {
    if (!e.target.dataset.v) return;
    view.mode = e.target.dataset.v;
    try { localStorage.setItem('view', view.mode); } catch (err) {}
    render();
});
narrow.addEventListener('change', render);

const reload = poll(5000, async () => {
    try {
        const [s, m] = await Promise.all([api('GET', '/api/servers'), api('GET', '/api/monitors')]);
        view.servers = s.servers;
        view.monitors = m.monitors;
        // The thresholds rarely change: once per visit, then every half minute.
        if (!view.limits || Date.now() - view.limitsAt > 30000) {
            view.limits = (await api('GET', '/api/settings')).alerts;
            view.limitsAt = Date.now();
        }
        render();
    } catch (e) {
        if (view.servers === null) out.innerHTML = failure('your servers', e);
        throw e;
    }
});
app.addEventListener('click', (e) => { if (e.target.closest('#add-server, [data-add]')) addServer(reload); });
