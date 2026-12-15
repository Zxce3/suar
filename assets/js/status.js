// The public page. It never knows the alert thresholds; the server only says whether one is passed.
app.innerHTML = '<p class="loading" role="status">Loading status…</p>';
const view = { data: null };

function render() {
    const d = view.data;
    const rank = (s) => (serverState(s) === 'offline' ? 'bad' : s.last_seen ? 'ok' : 'idle');
    const monitorRank = (m) => (!m.checked ? 'idle' : m.ok ? 'ok' : 'bad');
    const problems = d.servers.filter((s) => serverState(s) === 'offline').map((s) => ({ key: s.name, name: s.name, kind: 'off', text: 'offline, last seen ' + ago(s.last_seen) }))
        .concat(d.servers.filter((s) => s.over_limit).map((s) => ({ key: 'o' + s.name, name: s.name, kind: 'bad', text: 'high resource use' })))
        .concat(d.monitors.filter((m) => m.checked && !m.ok).map((m) => ({ key: 'm' + m.name, name: m.name, kind: 'bad', text: 'is down' })));
    const nothing = !d.servers.length && !d.monitors.length;
    const services = problemsFirst(d.monitors, monitorRank).map((m) => {
        const kind = monitorRank(m);
        return '<div class="panel monitor p-' + kind + '" data-key="' + esc(m.name) + '"><div class="monitor-head"><div><h3>' + esc(m.name) + '</h3></div>' + state(kind, kind === 'idle' ? 'Not checked yet' : m.ok ? 'Up' : 'Down') + '</div>'
            + ticks(m.name, m.name, m.recent)
            + '<dl class="facts"><dt>Uptime, 24 hours</dt><dd>' + (m.uptime24 === null ? '–' : m.uptime24 + '%') + '</dd><dt>Response</dt><dd>' + (m.checked && m.ok ? m.latency + ' ms' : '–') + '</dd></dl></div>';
    }).join('');
    morph(app, '<div class="page-head" data-key="head"><h1>' + esc(d.title) + '</h1><span class="dim small">Updated ' + new Date(d.time * 1000).toLocaleTimeString() + '</span></div>'
        + signal(problems, nothing ? 'Nothing is published yet' : 'All systems are up')
        + (d.servers.length ? '<div class="section-head" data-key="sh"><h2>Servers</h2></div><div class="servers" data-key="servers">' + problemsFirst(d.servers, rank).map((s) => serverCard(s, null, false)).join('') + '</div>' : '')
        + (services ? '<div class="section-head" data-key="mh"><h2>Services</h2></div><div class="monitors" data-key="monitors">' + services + '</div>' : ''));
}

bindTicks(app, (name) => (view.data.monitors.find((m) => m.name === name) || {}).recent || [], render);

poll(15000, async () => {
    try {
        const d = await api('GET', '/api/public');
        // The public payload has no ids, so names key the cards.
        d.servers.forEach((s) => { s.id = s.id || s.name; });
        view.data = d;
        render();
    } catch (e) {
        if (e.status === 404) {
            view.data = null;
            app.innerHTML = '<div class="panel empty"><h2>The status page is turned off</h2><p>The administrator can turn it on in Settings.</p><a class="btn primary" href="/login">Sign in</a></div>';
            return;
        }
        if (!view.data) app.innerHTML = failure('the status page', e);
        throw e;
    }
});
