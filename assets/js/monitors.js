let monitors = null;
app.innerHTML = '<div class="page-head"><h1>Monitors</h1><button type="button" class="primary" id="add">Add monitor</button></div><div id="out"><p class="loading" role="status">Loading monitors…</p></div>';
const out = $('#out');

const kindOf = (m) => (!m.enabled || !m.last_run ? 'idle' : m.last_ok ? 'ok' : 'bad');
const labelOf = (m) => (!m.enabled ? 'Paused' : !m.last_run ? 'Not checked yet' : m.last_ok ? 'Up' : 'Down');
const TYPES = { http: 'HTTP', tcp: 'TCP port', ping: 'Ping' };

function card(m) {
    const kind = kindOf(m), up = kind === 'ok';
    return '<article class="panel monitor p-' + kind + '" data-key="' + esc(m.id) + '" data-id="' + esc(m.id) + '">'
        + '<div class="monitor-head"><div><h3>' + esc(m.name) + '</h3><p class="small dim">' + (TYPES[m.type] || esc(m.type)) + ' · ' + esc(m.target) + '</p></div>' + state(kind, labelOf(m)) + '</div>'
        + ticks(m.id, m.name, m.recent)
        + '<dl class="facts"><dt>' + (kind === 'bad' ? 'Failed checks in a row' : 'Response') + '</dt><dd>' + (kind === 'bad' ? m.fail_streak : up ? m.last_latency + ' ms' : '–') + '</dd>'
        + '<dt>Uptime, 24 hours</dt><dd>' + (m.uptime24 === null || m.uptime24 === undefined ? '–' : m.uptime24 + '%') + '</dd></dl>'
        + '<div class="monitor-actions"><button type="button" data-act="chart" data-key="chart">Response chart</button>'
        + '<details class="menu" data-key="menu"><summary class="btn" aria-label="More actions for ' + esc(m.name) + '">More</summary><div>'
        + '<button type="button" data-act="edit">Edit</button><button type="button" data-act="toggle">' + (m.enabled ? 'Pause' : 'Resume') + '</button><button type="button" class="danger" data-act="delete">Delete…</button></div></details></div></article>';
}

function render() {
    if (!monitors.length) {
        morph(out, '<div class="panel empty" data-key="empty"><h2>No monitors yet</h2><p>A monitor checks a website, a TCP port or a host, and tells you when it stops answering.</p><button type="button" class="primary" data-add>Add monitor</button></div>');
        return;
    }
    const down = monitors.filter((m) => kindOf(m) === 'bad').map((m) => ({ key: m.id, name: m.name, kind: 'bad', text: 'down for ' + plural(m.fail_streak, 'check') }));
    morph(out, signal(down, 'All clear. ' + plural(monitors.length, 'monitor') + ' with nothing to report.')
        + '<div class="monitors" data-key="list">' + problemsFirst(monitors, kindOf).map(card).join('') + '</div>');
}

function monitorForm(m = {}) {
    return '<label>Name</label><input type="text" name="name" required maxlength="64" autocomplete="off" value="' + esc(m.name) + '">'
        + '<div class="row"><div><label>Type</label><select name="type"><option value="http">HTTP(S)</option><option value="tcp">TCP port</option><option value="ping">Ping</option></select></div>'
        + '<div><label>Check every (seconds)</label><input type="number" name="interval" min="10" max="86400" value="' + esc(m.interval || 60) + '"></div></div>'
        + '<label>Target</label><input type="text" name="target" required placeholder="https://example.com, host:port or hostname" value="' + esc(m.target) + '">'
        + '<div class="row"><div><label>Timeout (seconds)</label><input type="number" name="timeout" min="1" max="60" value="' + esc(m.timeout || 10) + '"></div>'
        + '<div><label>Expected HTTP status (0: any 2xx or 3xx)</label><input type="number" name="expect_status" min="0" max="599" value="' + esc(m.expect_status || 0) + '"></div></div>'
        + '<div class="row for-http"><div><label>Page must contain (optional)</label><input type="text" name="keyword" maxlength="200" value="' + esc(m.keyword) + '"></div>'
        + '<div><label>Warn when the certificate has fewer days left (0: off)</label><input type="number" name="cert_days" min="0" max="365" value="' + esc(m.cert_days || 0) + '"></div></div>'
        + '<label class="check"><input type="checkbox" name="enabled"' + (m.enabled === false ? '' : ' checked') + '> Enabled</label>'
        + '<label class="check"><input type="checkbox" name="public"' + (m.public ? ' checked' : '') + '> Show on the public status page</label>';
}

function monitorPayload(form) {
    const f = formData(form);
    return { name: f.name, type: f.type, target: f.target, interval: +f.interval, timeout: +f.timeout, expect_status: +f.expect_status, keyword: f.keyword, cert_days: +f.cert_days, enabled: !!f.enabled, public: !!f.public };
}

const reload = poll(10000, async () => {
    try {
        monitors = (await api('GET', '/api/monitors')).monitors;
        render();
    } catch (e) {
        if (monitors === null) out.innerHTML = failure('your monitors', e);
        throw e;
    }
});

function edit(m) {
    const dlg = modal(m ? 'Edit monitor' : 'Add a monitor', monitorForm(m || {}), {
        submit: m ? 'Save' : 'Add monitor', cancel: 'Cancel',
        onSubmit: async (form) => {
            const payload = monitorPayload(form);
            if (m) await api('PATCH', '/api/monitors/' + m.id, payload); else await api('POST', '/api/monitors', payload);
            toast(m ? 'Saved' : 'Monitor added');
            reload();
        },
    });
    if (m) $('select[name=type]', dlg).value = m.type;
}

/** Response times as bars of the checks in a range, with failures marked. */
function showChart(m) {
    const dlg = modal('Response time of ' + m.name, '<div class="seg modal-range" role="group" aria-label="Range">' + ['1h', '6h', '24h', '7d'].map((r) => '<button type="button" data-v="' + r + '">' + r + '</button>').join('') + '</div><div class="chart" id="latency"></div><div id="results"><p class="loading">Loading…</p></div>');
    let results = [], series = null;
    const def = { id: 'latency', title: 'Response time', series: [['latency', 'Response']], fmt: (v) => Math.round(v) + ' ms' };
    const key = 'chart-' + m.id;
    const draw = () => {
        const host = $('#results', dlg);
        const good = results.filter((r) => r.ok).map((r) => r.latency);
        morph(host, results.length
            ? '<div data-key="strip">' + ticks(key, m.name, results) + '</div><dl class="facts" data-key="f"><dt>Checks shown</dt><dd>' + Math.min(results.length, TICKS) + '</dd><dt>Failed</dt><dd>' + results.slice(-TICKS).filter((r) => !r.ok).length + '</dd>'
                + '<dt>Fastest</dt><dd>' + (good.length ? Math.min(...good) + ' ms' : '–') + '</dd><dt>Slowest</dt><dd>' + (good.length ? Math.max(...good) + ' ms' : '–') + '</dd></dl>'
            : '<p class="dim">No checks in this range.</p>');
    };
    const load = async (range) => {
        $$('.modal-range button', dlg).forEach((b) => b.setAttribute('aria-pressed', b.dataset.v === range));
        try {
            const rows = (await api('GET', '/api/monitors/' + m.id + '/results?range=' + range)).results;
            const to = Math.floor(Date.now() / 1000);
            // Failed checks have no response time, so the line only holds the ones that answered.
            series = { from: to - { '1h': 3600, '6h': 21600, '24h': 86400, '7d': 604800 }[range], to, points: rows.filter((r) => r.ok) };
            cursors.delete(def.id);
            drawChart($('#latency', dlg), def, series, 'No successful checks in this range.');
            // Evenly spaced samples, so a long range still fits one strip.
            const step = Math.max(1, rows.length / TICKS);
            results = rows.length <= TICKS ? rows : Array.from({ length: TICKS }, (_, i) => {
                const part = rows.slice(Math.floor(i * step), Math.floor((i + 1) * step));
                return part.find((r) => !r.ok) || part[part.length - 1];
            });
            draw();
        } catch (e) { toast(e.message, true); }
    };
    bindTicks(dlg, () => results, draw);
    $('.modal-range', dlg).addEventListener('click', (e) => { if (e.target.dataset.v) load(e.target.dataset.v); });
    load('1h');
}

bindTicks(out, (id) => (monitors.find((m) => m.id === id) || {}).recent || [], render);
app.addEventListener('click', async (event) => {
    if (event.target.closest('#add, [data-add]')) return edit(null);
    const button = event.target.closest('button[data-act]');
    if (!button) return;
    const m = monitors.find((x) => x.id === button.closest('.monitor').dataset.id);
    const act = button.dataset.act;
    try {
        if (act === 'edit') edit(m);
        else if (act === 'chart') showChart(m);
        else if (act === 'toggle') { await api('PATCH', '/api/monitors/' + m.id, { enabled: !m.enabled }); toast(m.enabled ? 'Paused' : 'Resumed'); reload(); }
        else if (act === 'delete') confirmBox('Delete ' + m.name + '?', 'The monitor and its history are removed. This cannot be undone.', 'Delete monitor', async () => { await api('DELETE', '/api/monitors/' + m.id); toast('Deleted'); reload(); });
    } catch (e) { toast(e.message, true); }
});
