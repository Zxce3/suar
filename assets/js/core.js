const $ = (selector, root = document) => root.querySelector(selector);
const $$ = (selector, root = document) => [...root.querySelectorAll(selector)];
const esc = (value) => String(value ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
const csrf = ($('meta[name=csrf-token]') || {}).content || '';
const app = $('#app');
const page = app ? app.dataset.page : '';

const themeButton = $('#theme-toggle');
themeButton.addEventListener('click', () => {
    const next = document.documentElement.getAttribute('data-theme') === 'dark' ? 'light' : 'dark';
    document.documentElement.setAttribute('data-theme', next);
    try { localStorage.setItem('theme', next); } catch (e) {}
});

function toast(message, isError) {
    const el = document.createElement('div');
    el.className = 'toast' + (isError ? ' error' : '');
    el.textContent = message;
    $('#toasts').appendChild(el);
    setTimeout(() => el.remove(), isError ? 6000 : 3000);
}

async function api(method, url, body) {
    const options = { method, headers: { 'Accept': 'application/json', 'X-CSRF-Token': csrf }, signal: AbortSignal.timeout(15000) };
    if (body !== undefined) {
        options.headers['Content-Type'] = 'application/json';
        options.body = JSON.stringify(body);
    }
    let res;
    try { res = await fetch(url, options); } catch (e) { throw new Error('The dashboard cannot be reached'); }
    const data = await res.json().catch(() => ({}));
    if (res.status === 401 && !url.startsWith('/api/public')) {
        location.href = '/login';
        throw new Error('Signed out');
    }
    if (!res.ok) {
        const error = new Error(data.error || res.statusText);
        error.status = res.status;
        throw error;
    }
    return data;
}

// ---- formats -----------------------------------------------------------------------------

const fmtBytes = (n) => {
    n = Number(n) || 0;
    const units = ['B', 'KB', 'MB', 'GB', 'TB', 'PB'];
    let i = 0;
    while (n >= 1024 && i < units.length - 1) { n /= 1024; i++; }
    return (i ? n.toFixed(n >= 100 ? 0 : 1) : Math.round(n)) + ' ' + units[i];
};
const fmtSpeed = (n) => fmtBytes(n) + '/s';
const fmtPct = (n) => (Number(n) || 0).toFixed(1) + '%';
const fmtNum = (n) => (Number(n) || 0).toFixed(2);
const fmtUptime = (s) => {
    s = Number(s) || 0;
    const d = Math.floor(s / 86400), h = Math.floor((s % 86400) / 3600), m = Math.floor((s % 3600) / 60);
    return d ? d + 'd ' + h + 'h' : h ? h + 'h ' + m + 'm' : m + 'm';
};
const ago = (ts) => {
    if (!ts) return 'never';
    const d = Math.max(0, Math.floor(Date.now() / 1000) - ts);
    if (d < 5) return 'just now';
    if (d < 60) return d + 's ago';
    if (d < 3600) return Math.floor(d / 60) + 'm ago';
    if (d < 86400) return Math.floor(d / 3600) + 'h ago';
    return Math.floor(d / 86400) + 'd ago';
};
const when = (ts) => new Date(ts * 1000).toLocaleString();
const flag = (cc) => /^[A-Za-z]{2}$/.test(cc || '')
    ? String.fromCodePoint(...[...cc.toUpperCase()].map((c) => 127397 + c.charCodeAt(0))) : '';

// ---- live updates ------------------------------------------------------------------------

const pollers = [];
let lastUpdate = 0, stale = false;

function showStale() {
    const box = $('#stale');
    box.hidden = !stale;
    document.body.classList.toggle('is-stale', stale);
    if (stale) {
        const text = 'Live updates stopped.' + (lastUpdate ? ' Showing data from ' + ago(lastUpdate) + '.' : '');
        // Only written when it changes, so screen readers are not told every second.
        const span = $('span', box);
        if (span.textContent !== text) span.textContent = text;
    }
}

/** Runs `load` now and then every `ms`. It must throw when it could not get fresh data. */
function poll(ms, load) {
    let busy = false;
    const run = async () => {
        if (busy) return;
        busy = true;
        try {
            await load();
            lastUpdate = Math.floor(Date.now() / 1000);
            stale = false;
        } catch (e) {
            stale = true;
        } finally {
            busy = false;
            showStale();
        }
    };
    run();
    setInterval(() => { if (!document.hidden) run(); }, ms);
    pollers.push(run);
    return run;
}
const refreshAll = () => pollers.forEach((run) => run());
$('#stale button').addEventListener('click', refreshAll);
document.addEventListener('visibilitychange', () => { if (!document.hidden) refreshAll(); });
window.addEventListener('online', refreshAll);
window.addEventListener('offline', () => { stale = true; showStale(); });
setInterval(() => { if (stale) showStale(); }, 10000);

/** A first load that failed: say what happened and offer to try again. */
const failure = (what, e) => '<div class="panel empty" data-key="failure"><h2>Could not load ' + esc(what) + '</h2><p>' + esc(e.message) + '. Suar keeps trying.</p><button type="button" data-retry>Try again</button></div>';
document.addEventListener('click', (e) => { if (e.target.closest('[data-retry]')) refreshAll(); });

// ---- rendering ---------------------------------------------------------------------------

/**
 * Updates the children of `parent` to match `html`, keeping the nodes that stayed (matched by
 * data-key, else by position), so focus, open menus and hover survive a refresh.
 */
function morph(parent, html) {
    const focused = document.activeElement;
    const template = document.createElement('template');
    template.innerHTML = html;
    patch(parent, template.content);
    if (focused && focused !== document.body && focused.isConnected && document.activeElement !== focused) focused.focus({ preventScroll: true });
}

function patch(from, to) {
    const keyOf = (node) => (node.nodeType === 1 ? node.getAttribute('data-key') : null);
    const keyed = new Map([...from.childNodes].filter(keyOf).map((node) => [keyOf(node), node]));
    let cursor = from.firstChild;
    for (const next of [...to.childNodes]) {
        const key = keyOf(next);
        const match = key ? keyed.get(key) : cursor && !keyOf(cursor) && cursor.nodeName === next.nodeName ? cursor : null;
        if (!match || match.nodeName !== next.nodeName) {
            from.insertBefore(next, cursor);
            continue;
        }
        if (match === cursor) cursor = cursor.nextSibling;
        else from.insertBefore(match, cursor);
        if (match.nodeType !== 1) {
            if (match.nodeValue !== next.nodeValue) match.nodeValue = next.nodeValue;
            continue;
        }
        const keep = match.nodeName === 'DETAILS' ? 'open' : null;
        for (const { name } of [...match.attributes]) if (name !== keep && !next.hasAttribute(name)) match.removeAttribute(name);
        for (const { name, value } of [...next.attributes]) if (match.getAttribute(name) !== value) match.setAttribute(name, value);
        patch(match, next);
    }
    while (cursor) {
        const after = cursor.nextSibling;
        cursor.remove();
        cursor = after;
    }
}

// ---- dialogs and menus -------------------------------------------------------------------

function modal(title, bodyHtml, options = {}) {
    const dlg = document.createElement('dialog');
    const opener = document.activeElement;
    const headingId = 'd' + Math.random().toString(36).slice(2, 9);
    dlg.setAttribute('aria-labelledby', headingId);
    dlg.innerHTML = '<form method="dialog"><h2 id="' + headingId + '">' + esc(title) + '</h2><div>' + bodyHtml + '</div><p class="error-text" role="alert" hidden></p><div class="dialog-actions"><button type="button" data-close>' + esc(options.cancel || 'Close') + '</button>'
        + (options.onSubmit ? '<button class="primary" type="submit">' + esc(options.submit || 'Save') + '</button>' : '') + '</div></form>';
    document.body.appendChild(dlg);
    linkLabels(dlg);
    dlg.addEventListener('close', () => {
        dlg.remove();
        if (options.onClose) options.onClose();
        if (opener && opener.isConnected) opener.focus();
    });
    $('[data-close]', dlg).addEventListener('click', () => dlg.close());
    const form = $('form', dlg);
    form.addEventListener('submit', async (event) => {
        event.preventDefault();
        if (!options.onSubmit) return;
        const button = $('button[type=submit]', dlg);
        const errorBox = $('.error-text', dlg);
        button.disabled = true;
        errorBox.hidden = true;
        try {
            if ((await options.onSubmit(form)) !== false) dlg.close();
        } catch (e) {
            errorBox.textContent = e.message;
            errorBox.hidden = false;
        } finally {
            button.disabled = false;
        }
    });
    dlg.showModal();
    return dlg;
}

function confirmBox(title, message, label, action) {
    modal(title, '<p>' + esc(message) + '</p>', { submit: label, cancel: 'Cancel', onSubmit: async () => { await action(); } });
}

// Menus close on Escape, on a click elsewhere and after choosing an item.
document.addEventListener('click', (e) => {
    $$('details.menu[open]').forEach((menu) => { if (!menu.contains(e.target) || e.target.closest('.menu > div button')) menu.open = false; });
});
document.addEventListener('keydown', (e) => {
    const menu = e.key === 'Escape' && $('details.menu[open]');
    if (menu) { menu.open = false; $('summary', menu).focus(); }
});

// Associates each <label> with the field that follows it (labels are written without ids).
function linkLabels(root) {
    $$('label:not(.check)', root).forEach((label) => {
        const field = label.nextElementSibling;
        if (field && /^(INPUT|SELECT|TEXTAREA)$/.test(field.tagName)) {
            if (!field.id) field.id = 'f' + Math.random().toString(36).slice(2, 9);
            label.htmlFor = field.id;
        }
    });
}

const formData = (form) => Object.fromEntries(new FormData(form));

async function copyText(text, source) {
    try {
        await navigator.clipboard.writeText(text);
    } catch (e) {
        // Plain http has no clipboard API: select the text and copy the selection.
        const range = document.createRange();
        range.selectNodeContents(source);
        getSelection().removeAllRanges();
        getSelection().addRange(range);
        if (!document.execCommand('copy')) return toast('Select the command and copy it', true);
    }
    toast('Copied');
}
