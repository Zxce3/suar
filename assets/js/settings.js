let servers = [], settings = null, alerts = [], delivery = {}, version = '';
app.innerHTML = '<div class="settings"><div class="page-head"><h1>Settings</h1></div><div id="content"><p class="loading" role="status">Loading settings…</p></div></div>';
const content = $('#content');

function serverList() {
    if (!servers.length) return '<li data-key="none"><span class="dim">No servers yet. Add one to get the command that installs its agent.</span></li>';
    return servers.map((s) => '<li data-key="' + esc(s.id) + '" data-id="' + esc(s.id) + '"><span class="grow"><b>' + flag(s.country_code) + ' ' + esc(s.name) + '</b><br><span class="small dim">'
        + (s.online ? state('ok', 'Online') : s.last_seen ? state('off', 'Offline') : state('idle', 'Waiting'))
        + ' ' + (s.last_seen ? 'last report ' + ago(s.last_seen) : 'no report yet') + (s.public ? ' · public' : '') + '</span></span>'
        + '<span class="actions"><button type="button" data-act="edit">Edit</button><details class="menu" data-key="menu"><summary class="btn" aria-label="More actions for ' + esc(s.name) + '">More</summary><div>'
        + '<button type="button" data-act="token">New token…</button><button type="button" class="danger" data-act="delete">Delete…</button></div></details></span></li>').join('');
}

function alertList() {
    if (!alerts.length) return '<li data-key="none"><span class="dim">No alerts yet.</span></li>';
    return alerts.map((e) => '<li data-key="' + esc(e.id || e.ts + e.message) + '">' + (e.resolved ? state('ok', 'Resolved') : state('bad', 'Open')) + '<span class="grow">' + esc(e.message) + '<br><span class="small dim">' + esc(when(e.ts)) + '</span></span></li>').join('');
}

const MAX_CHANNELS = 5;

function channel(c = {}) {
    return '<fieldset class="channel"><label>Send alerts to</label><select name="type"><option value="">Nowhere</option><option value="webhook">A webhook (JSON)</option><option value="discord">Discord</option><option value="telegram">Telegram</option></select>'
        + '<div class="for-url"><label>Webhook URL</label><input type="text" name="url" autocomplete="off" value="' + esc(c.url) + '"></div>'
        + '<div class="for-tg row"><div><label>Bot token</label><input type="text" name="token" autocomplete="off" value="' + esc(c.token) + '"></div><div><label>Chat ID</label><input type="text" name="chat_id" value="' + esc(c.chat_id) + '"></div></div></fieldset>';
}

/** The forms are built once, so a refresh never overwrites what is being typed. */
function build() {
    const a = settings.alerts, n = settings.notify;
    const number = (name, label, min, max) => '<div><label>' + label + '</label><input type="number" name="' + name + '" min="' + min + '"' + (max ? ' max="' + max + '"' : '') + ' value="' + a[name] + '"></div>';
    content.innerHTML =
        '<section class="panel"><div class="panel-head"><h2>Servers</h2><button type="button" class="primary" id="add-server">Add server</button></div><ul class="list" id="server-list"></ul></section>'
        + '<form class="panel" id="public-form"><div class="panel-head"><h2>Public status page</h2><a href="/status">View the status page</a></div>'
        + '<label class="check"><input type="checkbox" name="public_status"' + (settings.public_status ? ' checked' : '') + '> Anyone can open the status page</label>'
        + '<p class="hint">It shows the servers and monitors you mark public: name, state, CPU, memory, disk, network and uptime. Never IP addresses, hostnames, targets or notes.</p>'
        + '<label>Title</label><input type="text" name="site_title" maxlength="80" value="' + esc(settings.site_title) + '"><div class="dialog-actions"><button class="primary" type="submit">Save status page</button></div></form>'
        + '<form class="panel" id="alerts-form"><h2>Alerts</h2><div class="fields">'
        + number('cpu', 'CPU limit, %', 0, 100) + number('mem', 'Memory limit, %', 0, 100) + number('disk', 'Disk limit, %', 0, 100)
        + number('sustain', 'Over for, seconds', 0) + number('offline_after', 'Offline after, seconds', 15) + number('monitor_fails', 'Failed checks', 1) + '</div>'
        + '<p class="hint">A limit of 0 turns that alert off. Meters turn amber within 10 points of a limit and red at the limit.</p><div class="dialog-actions"><button class="primary" type="submit">Save alerts</button></div></form>'
        + '<form class="panel" id="notify-form"><h2>Notifications</h2><div id="channels">' + [n, ...(settings.notify_extra || [])].map(channel).join('') + '</div>'
        + '<div class="dialog-actions"><button type="button" id="add-channel">Add channel</button><button type="button" id="test-notify">Send a test</button><button class="primary" type="submit">Save notifications</button></div></form>'
        + '<section class="panel"><h2>Two-factor sign-in</h2><p class="hint" id="totp-state"></p><div class="dialog-actions"><button type="button" id="totp-toggle"></button></div></section>'
        + '<section class="panel"><h2>Recent alerts</h2><p class="notice" id="delivery" role="status" hidden></p><ul class="list" id="alert-list"></ul></section>'
        + '<p class="hint">History is kept for ' + settings.retention_days + ' days (SUAR_RETENTION_DAYS).</p>';
    [n, ...(settings.notify_extra || [])].forEach((c, i) => { $$('#channels select', content)[i].value = c.type; });
    linkLabels(content);
    syncNotify();
    syncTotp();
}

function renderLists() {
    morph($('#server-list'), serverList());
    morph($('#alert-list'), alertList());
    const note = $('#delivery');
    note.hidden = !delivery.error;
    note.textContent = delivery.error ? plural(delivery.pending, 'notification') + ' not delivered yet, retrying. Last error: ' + delivery.error : '';
}

function syncNotify() {
    for (const box of $$('.channel', content)) {
        const type = $('select', box).value;
        $('.for-url', box).hidden = type !== 'webhook' && type !== 'discord';
        $('.for-tg', box).hidden = type !== 'telegram';
    }
    $('#add-channel', content).hidden = $$('.channel', content).length >= MAX_CHANNELS;
}

const channelValues = () => $$('.channel', content).map((box) => Object.fromEntries(['type', 'url', 'token', 'chat_id'].map((k) => [k, $('[name=' + k + ']', box).value])));

let totpOn = false;

async function syncTotp() {
    totpOn = (await api('GET', '/api/settings/totp')).enabled;
    $('#totp-state', content).textContent = totpOn ? 'On. Signing in needs a code from your authenticator app.' : 'Off. Turn it on to require a code from an authenticator app when you sign in.';
    $('#totp-toggle', content).textContent = totpOn ? 'Turn off' : 'Set up';
}

async function toggleTotp() {
    const password = '<label>Your password</label><input type="password" name="password" required autocomplete="current-password">';
    if (totpOn) {
        modal('Turn off two-factor sign-in', password, { submit: 'Turn off', cancel: 'Cancel', onSubmit: async (form) => {
            await api('POST', '/api/settings/totp/disable', formData(form));
            toast('Two-factor sign-in is off'); syncTotp();
        } });
        return;
    }
    const { secret, uri } = await api('POST', '/api/settings/totp/start', {});
    modal('Set up two-factor sign-in', '<p>Add this key to your authenticator app, or <a href="' + esc(uri) + '">open it on this device</a>.</p><pre>' + esc(secret.replace(/(.{4})/g, '$1 ').trim()) + '</pre>'
        + '<label>Code from the app</label><input type="text" name="code" required inputmode="numeric" autocomplete="one-time-code" maxlength="6">' + password
        + '<p class="hint">Lost the device? Run suar passwd on the server.</p>', { submit: 'Turn on', cancel: 'Cancel', onSubmit: async (form) => {
        await api('POST', '/api/settings/totp/enable', { secret, ...formData(form) });
        toast('Two-factor sign-in is on'); syncTotp();
    } });
}

const reload = poll(15000, async () => {
    try {
        const [s, al] = await Promise.all([api('GET', '/api/servers'), api('GET', '/api/alerts')]);
        servers = s.servers;
        alerts = al.alerts;
        delivery = al.delivery || {};
        if (!settings) {
            settings = await api('GET', '/api/settings');
            build();
        }
        renderLists();
    } catch (e) {
        if (!settings) content.innerHTML = failure('the settings', e);
        throw e;
    }
});

async function save(body, message) {
    try { settings = await api('PATCH', '/api/settings', body); toast(message); build(); renderLists(); }
    catch (e) { toast(e.message, true); }
}

content.addEventListener('change', (e) => { if (e.target.matches('#notify-form select')) syncNotify(); });
content.addEventListener('submit', (event) => {
    event.preventDefault();
    const f = formData(event.target);
    if (event.target.id === 'public-form') save({ public_status: !!f.public_status, site_title: f.site_title }, 'Status page saved');
    if (event.target.id === 'alerts-form') save({ alerts: f }, 'Alerts saved');
    if (event.target.id === 'notify-form') {
        // Extra channels set to "Nowhere" are removed.
        const [first, ...rest] = channelValues();
        save({ notify: first, notify_extra: rest.filter((c) => c.type) }, 'Notifications saved');
    }
});
content.addEventListener('click', async (event) => {
    if (event.target.id === 'test-notify') {
        try { await api('POST', '/api/settings/test', {}); toast('Test sent'); } catch (e) { toast('The test was not sent. Save the channel, then check the URL or token.', true); }
        return;
    }
    if (event.target.id === 'add-channel') {
        $('#channels', content).insertAdjacentHTML('beforeend', channel());
        linkLabels(content);
        syncNotify();
        return;
    }
    if (event.target.id === 'totp-toggle') return toggleTotp().catch((e) => toast(e.message, true));
    if (event.target.id === 'add-server') return addServer(reload);
    const button = event.target.closest('button[data-act]');
    if (!button) return;
    const s = servers.find((x) => x.id === button.closest('li').dataset.id);
    if (button.dataset.act === 'edit') {
        modal('Edit ' + s.name, serverForm(s), { submit: 'Save', cancel: 'Cancel', onSubmit: async (form) => {
            await api('PATCH', '/api/servers/' + s.id, serverPayload(formData(form)));
            toast('Saved'); reload();
        } });
    } else if (button.dataset.act === 'token') {
        confirmBox('New token for ' + s.name + '?', 'The current token stops working at once, and the agent must be installed again.', 'Make new token', async () => {
            const res = await api('POST', '/api/servers/' + s.id + '/token', {});
            setTimeout(() => showToken(s.name, s.id, res.token, reload));
        });
    } else if (button.dataset.act === 'delete') {
        confirmBox('Delete ' + s.name + '?', 'The server and all its history are removed. This cannot be undone.', 'Delete server', async () => { await api('DELETE', '/api/servers/' + s.id); toast('Deleted'); reload(); });
    }
});
