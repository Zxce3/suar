// Behaviour and accessibility checks in headless Chrome, on top of the demo instances.
// usage: scripts/ui/run.sh node scripts/ui/check.mjs
import { execSync } from 'node:child_process';
const { DEMO, EMPTY, CHROME_PORT } = process.env;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const target = await (await fetch(`http://127.0.0.1:${CHROME_PORT}/json/new?about:blank`, { method: 'PUT' })).json();
const ws = new WebSocket(target.webSocketDebuggerUrl);
await new Promise((r) => ws.addEventListener('open', r));
let id = 0, offline = false;
const waiting = new Map(), problems = [];
ws.addEventListener('message', (event) => {
    const m = JSON.parse(event.data);
    if (m.id) { waiting.get(m.id)?.(m); waiting.delete(m.id); return; }
    const p = m.params;
    // While the network is switched off on purpose, failed requests are the point.
    if (offline) return;
    if (m.method === 'Runtime.exceptionThrown') problems.push(p.exceptionDetails.exception?.description);
    if (m.method === 'Log.entryAdded' && ['error', 'warning'].includes(p.entry.level)) problems.push(`${p.entry.text} ${p.entry.url || ''}`);
});
const send = (method, params = {}) => new Promise((resolve) => { waiting.set(++id, resolve); ws.send(JSON.stringify({ id, method, params })); });
const js = async (expression) => {
    const r = (await send('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true })).result;
    if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description + '\n' + expression);
    return r.result.value;
};
for (const domain of ['Page', 'Runtime', 'Log', 'Network']) await send(`${domain}.enable`);
await send('Emulation.setFocusEmulationEnabled', { enabled: true });
let failures = 0;
const check = (name, ok, detail = '') => { if (!ok) failures++; console.log(`${ok ? 'ok  ' : 'FAIL'} ${name}${detail ? `  (${detail})` : ''}`); };
const size = (width) => send('Emulation.setDeviceMetricsOverride', { width, height: width < 500 ? 844 : 900, deviceScaleFactor: 1, mobile: width < 500 });
const go = async (url, ms = 1800) => { await send('Page.navigate', { url }); await sleep(ms); };
const login = async (base) => {
    await send('Network.clearBrowserCookies');
    await go(`${base}/login`, 1200);
    await js(`document.querySelector('#email').value='admin@example.com';document.querySelector('#password').value='demo-password-1';document.querySelector('#password').form.submit()`);
    await sleep(1800);
};
const KEYS = { Tab: 9, Enter: 13, Escape: 27, ArrowLeft: 37, ArrowRight: 39, Home: 36, ' ': 32 };
const press = async (key) => {
    const base = { key, code: key === ' ' ? 'Space' : key, windowsVirtualKeyCode: KEYS[key] };
    await send('Input.dispatchKeyEvent', { type: 'keyDown', ...base, text: key === 'Enter' ? '\r' : key === ' ' ? ' ' : undefined });
    await send('Input.dispatchKeyEvent', { type: 'keyUp', ...base });
    await sleep(60);
};

// ---- first run: empty dashboard to an online server -------------------------------------
await size(1440);
await login(EMPTY);
check('empty dashboard offers to add a server', await js(`document.querySelector('[data-add]')?.textContent === 'Add server'`));
await js(`document.querySelector('[data-add]').click()`);
await js(`document.querySelector('dialog [name=name]').value='first-box'; document.querySelector('dialog button[type=submit]').click()`);
await sleep(1500);
const command = await js(`document.querySelector('#install-command')?.textContent`);
check('install command shown in place', /curl -fsSL .*install\/agent\.sh \| sudo bash -s -- --token spk_[0-9a-f]+ --insecure/.test(command));
check('waits for the first report', (await js(`document.querySelector('#first-report').textContent`)).includes('Waiting'));
check('focus is on Copy command', await js(`document.activeElement.textContent === 'Copy command'`));
await send('Browser.grantPermissions', { permissions: ['clipboardReadWrite', 'clipboardSanitizedWrite'] });
await js(`document.querySelector('[data-copy]').click()`);
await sleep(400);
check('Copy puts the command on the clipboard', (await js(`navigator.clipboard.readText()`)) === command);
const token = command.match(/spk_[0-9a-f]+/)[0];
execSync(`"$SUAR_BIN" agent --url=${EMPTY} --token=${token} --once`, { stdio: 'pipe' });
await sleep(3000);
check('turns online without reloading', (await js(`document.querySelector('#first-report').textContent`)).includes('first-box is online'));
await press('Escape');
await sleep(400);
check('the card is on the dashboard behind it', await js(`[...document.querySelectorAll('.server-name')].some((e) => e.textContent === 'first-box')`));

// ---- dashboard: order, focus, keyboard, stale --------------------------------------------
await login(DEMO);
check('problems are named first', await js(`['db-primary','mail-nyc','Checkout'].every((n) => document.querySelector('.signal').textContent.includes(n))`));
check('problem servers sort to the top', await js(`[...document.querySelectorAll('.server-name')].slice(0, 2).map((e) => e.textContent).join() === 'db-primary,mail-nyc'`));
check('offline server shows no live speeds', await js(`/Down–.*Up–/.test([...document.querySelectorAll('.server')].find((c) => c.textContent.includes('mail-nyc')).querySelector('.facts').textContent)`));
await js(`window.kept = document.querySelectorAll('.server')[3]; kept.focus()`);
await sleep(6000);
check('focus survives a refresh', await js(`document.activeElement === kept && kept.isConnected`));

const tabbed = [];
await go(`${DEMO}/dashboard`);
for (let i = 0; i < 34; i++) {
    await press('Tab');
    tabbed.push(await js(`(() => { const e = document.activeElement; const s = getComputedStyle(e); return { tag: e.tagName, w: s.outlineStyle + ' ' + s.outlineWidth + ' ' + e.matches(':focus-visible'), n: (e.getAttribute('aria-label') || e.textContent || e.placeholder || '').trim().slice(0, 18), o: s.outlineStyle !== 'none' && parseFloat(s.outlineWidth) >= 2 }; })()`));
}
const inPage = tabbed.filter((t) => t.tag !== 'BODY');
check('every Tab stop has a visible focus ring', inPage.every((t) => t.o), inPage.filter((t) => !t.o).map((t) => t.tag + ' ' + t.n + ' ' + t.w).join(', '));
check('Tab reaches skip link, nav, filters and server cards', ['Skip to content', 'Monitors', 'Offline', 'Add server'].every((n) => tabbed.some((t) => t.n.startsWith(n))) && tabbed.some((t) => t.n.includes('db-primary')), tabbed.map((t) => t.n.split('\n')[0]).join(' | '));

await js(`document.querySelector('#view [data-v=table]').click()`);
check('table rows are links', await js(`document.querySelectorAll('td a[href^="/server?id="]').length === ${process.env.COUNT || 8}`));
check('table meters stay on one line', await js(`[...document.querySelectorAll('td .meter')].every((m) => { const [b, v] = [m.querySelector('.bar'), m.querySelector('.val')].map((e) => e.getBoundingClientRect()); return v.left >= b.right && Math.abs((v.top + v.bottom) - (b.top + b.bottom)) < 8; })`));
await js(`document.querySelector('#view [data-v=cards]').click()`);

offline = true;
await send('Network.emulateNetworkConditions', { offline: true, latency: 0, downloadThroughput: -1, uploadThroughput: -1 });
await sleep(6500);
check('says when live updates stop', await js(`!document.querySelector('#stale').hidden && document.querySelector('#stale').textContent.includes('Live updates stopped')`));
await send('Network.emulateNetworkConditions', { offline: false, latency: 0, downloadThroughput: -1, uploadThroughput: -1 });
await js(`document.querySelector('#stale button').click()`);
await sleep(1500);
offline = false;
check('recovers on retry', await js(`document.querySelector('#stale').hidden`));

// ---- monitors: ticks and menu ------------------------------------------------------------
await go(`${DEMO}/monitors`);
check('down monitor is first and shows no 0 ms', await js(`(() => { const c = document.querySelector('.monitor'); return c.textContent.includes('Checkout') && !/\\b0 ms/.test(c.textContent); })()`));
check('Delete is behind a menu', await js(`[...document.querySelectorAll('[data-act=delete]')].every((b) => !b.checkVisibility())`));
const readout = () => js(`document.querySelector('.monitor .readout').textContent`);
await js(`document.querySelector('.monitor [data-ticks]').focus()`);
const latest = await readout();
for (let i = 0; i < 8; i++) await press('ArrowLeft');
const earlier = await readout();
check('arrow keys read earlier checks: time, result, latency', earlier !== latest && /\d:\d\d.*: (up, [\d.]+ ms|failed)/.test(earlier), earlier);
await sleep(11000);
check('chosen check survives a refresh', (await readout()) === earlier && await js(`document.activeElement.matches('[data-ticks]')`));
await js(`document.activeElement.blur()`);
const box = await js(`(() => { const r = document.querySelectorAll('.monitor [data-ticks]')[1].getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
await send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: box.x, y: box.y });
await sleep(200);
check('hover reads a check', await js(`!!document.querySelectorAll('.monitor')[1].querySelector('.ticks i.sel')`));
await js(`document.querySelector('.monitor summary').focus()`);
await press('Enter');
check('menu opens from the keyboard', await js(`document.querySelector('[data-act=delete]').checkVisibility()`));
await press('Escape');
check('Escape closes it and returns focus', await js(`!document.querySelector('.menu[open]') && document.activeElement.matches('summary')`));
await js(`document.querySelector('[data-act=chart]').click()`);
await sleep(800);
check('response chart dialog lists the checks', await js(`!!document.querySelector('dialog [data-ticks]') && document.querySelector('dialog').textContent.includes('Slowest')`));
check('response time is drawn as a line', await js(`!!document.querySelector('dialog #latency path.line')`));
await js(`document.querySelector('dialog #latency svg').focus()`);
await press('ArrowLeft');
check('arrow keys read response times off the chart', await js(`/Response \\d+ ms/.test(document.querySelector('dialog .chart-tip')?.textContent)`));
await press('Escape');

// ---- phones: tap targets, one-line navigation, touch ------------------------------------
await size(390);
await send('Emulation.setTouchEmulationEnabled', { enabled: true });
for (const path of ['/dashboard', '/monitors', '/settings', '/server?id=demo00000000002', '/status']) {
    await go(DEMO + path);
    const small = await js(`[...document.querySelectorAll('button, .btn, input, select, summary, .nav a, label.check, a.server, [data-ticks]')]
        .filter((e) => e.checkVisibility() && !e.matches('[type=hidden], label.check input'))
        .map((e) => ({ n: (e.getAttribute('aria-label') || e.textContent || e.name || e.tagName).trim().slice(0, 20), w: e.getBoundingClientRect().width, h: e.getBoundingClientRect().height }))
        .filter((r) => r.h < (r.n.startsWith('Recent checks') || r.n.startsWith('Response time') ? 30 : 44) || r.w < 44).map((r) => r.n + ' ' + Math.round(r.w) + 'x' + Math.round(r.h))`);
    check(`tap targets on ${path}`, small.length === 0, small.slice(0, 5).join('; '));
    // Phones up to 480px give the links a row of their own; they must never clip or overlap.
    check(`navigation fits on ${path}`, await js(`document.querySelector('.topbar').getBoundingClientRect().height <= (innerWidth <= 480 ? 100 : 53) && new Set([...document.querySelectorAll('.nav a')].map((a) => Math.round(a.getBoundingClientRect().top))).size === 1 && [...document.querySelectorAll('.nav a')].every((a) => a.scrollWidth <= a.clientWidth)`));
    check(`no sideways scroll on ${path}`, await js(`document.documentElement.scrollWidth <= innerWidth`));
}
await go(`${DEMO}/monitors`);
const strip = await js(`(() => { const e = document.querySelector('.monitor [data-ticks]'); e.scrollIntoView({ block: 'center' }); const r = e.getBoundingClientRect(); return { x: r.left + r.width / 3, y: r.top + r.height / 2 }; })()`);
await send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [strip] });
await send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
await sleep(300);
check('tap reads a check', await js(`!!document.querySelector('.monitor .ticks i.sel')`));
await go(`${DEMO}/dashboard`);
check('server rows are compact on a phone', await js(`Math.max(...[...document.querySelectorAll('.server')].map((e) => e.getBoundingClientRect().height)) <= 80`));

// ---- every width in between: whole stat rows, unwrapped values, full chart grid ----------
await send('Emulation.setTouchEmulationEnabled', { enabled: false });
for (const path of ['/dashboard', '/server?id=demo00000000002']) {
    await size(1440);
    await go(DEMO + path);
    const bad = [];
    for (const width of [320, 360, 390, 480, 600, 720, 721, 800, 900, 1024, 1100, 1280, 1440]) {
        await size(width);
        await sleep(350);
        bad.push(...await js(`(() => {
            const out = [], w = innerWidth;
            if (document.documentElement.scrollWidth > w) out.push(w + ': page scrolls sideways');
            if (document.querySelector('.topbar').getBoundingClientRect().height > (w <= 480 ? 100 : 61)) out.push(w + ': navigation wraps');
            const rows = (items) => { const m = new Map(); for (const e of items) { const r = e.getBoundingClientRect(); const k = Math.round(r.top); m.set(k, (m.get(k) || 0) + r.width); } return [...m.values()]; };
            for (const grid of document.querySelectorAll('.stats, .charts')) {
                const full = grid.getBoundingClientRect().width, gap = 16;
                const columns = getComputedStyle(grid).gridTemplateColumns.split(' ').length;
                if (rows(grid.children).some((sum) => sum < full - gap * columns)) out.push(w + ': incomplete row in ' + grid.className);
            }
            for (const e of document.querySelectorAll('.stat dd, .stat dd small')) {
                const lines = new Set([...e.childNodes].filter((n) => n.nodeType === 3 && n.nodeValue.trim()).flatMap((n) => { const range = document.createRange(); range.selectNodeContents(n); return [...range.getClientRects()].map((r) => Math.round(r.top)); }));
                if (lines.size > 1 || e.scrollWidth > e.clientWidth + 1 && e.clientWidth) out.push(w + ': value wraps or is cut: ' + e.textContent);
            }
            return out;
        })()`));
    }
    check(`layout holds from 320 to 1440 px on ${path}`, bad.length === 0, bad.slice(0, 6).join('; '));
}
await size(390);

// ---- contrast (WCAG AA), names, reduced motion ------------------------------------------
await send('Emulation.setTouchEmulationEnabled', { enabled: false });
await size(1440);
const audit = `(() => {
    const rgb = (c) => { const m = c.match(/[\\d.]+/g).map(Number); return { r: m[0], g: m[1], b: m[2], a: m[3] ?? 1 }; };
    const lum = ({ r, g, b }) => { const f = (v) => (v /= 255) <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b); };
    const behind = (e) => { for (; e; e = e.parentElement) { const c = rgb(getComputedStyle(e).backgroundColor); if (c.a > 0.5) return c; } return rgb(getComputedStyle(document.body).backgroundColor); };
    const bad = [];
    for (const e of document.querySelectorAll('body *')) {
        if (!e.checkVisibility() || e.closest('.sr, .skip, script, style') || ![...e.childNodes].some((n) => n.nodeType === 3 && n.nodeValue.trim())) continue;
        const s = getComputedStyle(e), svg = e instanceof SVGElement;
        const [a, b] = [lum(rgb(svg ? s.fill : s.color)), lum(behind(svg ? e.ownerSVGElement.parentElement : e))].sort((x, y) => y - x);
        const ratio = (a + 0.05) / (b + 0.05);
        const large = parseFloat(s.fontSize) >= 24 || (parseFloat(s.fontSize) >= 18.6 && Number(s.fontWeight) >= 700);
        if (ratio < (large ? 3 : 4.5)) bad.push(e.textContent.trim().slice(0, 20) + ' ' + ratio.toFixed(2));
    }
    const nameless = [...document.querySelectorAll('a[href], button, input, select, summary, [role=slider]')]
        .filter((e) => e.checkVisibility() && !e.matches('[type=hidden]') && !(e.getAttribute('aria-label') || e.textContent.trim() || e.labels?.[0]?.textContent.trim())).map((e) => e.outerHTML.slice(0, 60));
    return { bad, nameless };
})()`;
for (const theme of ['light', 'dark']) {
    for (const path of ['/dashboard', '/monitors', '/settings', '/server?id=demo00000000002', '/server?id=demo00000000007', '/status']) {
        await send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value: theme }] });
        await go(DEMO + path);
        await js(`localStorage.removeItem('theme')`);
        const { bad, nameless } = await js(audit);
        check(`contrast AA, ${theme} ${path}`, bad.length === 0, bad.slice(0, 4).join('; '));
        if (theme === 'light') check(`every control has a name on ${path}`, nameless.length === 0, nameless.slice(0, 3).join(' '));
    }
}
await send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-reduced-motion', value: 'reduce' }] });
await go(`${DEMO}/dashboard`);
check('reduced motion turns transitions off', await js(`getComputedStyle(document.querySelector('.bar > i')).transitionDuration === '0s'`));

// ---- 50 servers --------------------------------------------------------------------------
if (process.env.COUNT === '50') {
    await size(1440);
    await go(`${DEMO}/dashboard`, 4000);
    check('50 servers render', await js(`document.querySelectorAll('.server').length === 50`));
    const ms = await js(`(() => { const q = document.querySelector('#q'); const t = performance.now(); for (const v of ['w', 'we', 'web', '']) { q.value = v; q.dispatchEvent(new Event('input')); } document.body.offsetHeight; return (performance.now() - t) / 4; })()`);
    check('filtering stays quick', ms < 100, ms.toFixed(1) + ' ms per keystroke');
    check('long problem list is folded', await js(`document.querySelectorAll('.signal > div > ul > li').length === 6 && !!document.querySelector('.signal details')`));
    await size(390);
    await go(`${DEMO}/dashboard`, 3000);
    const height = await js(`document.documentElement.scrollHeight`);
    check('50 servers fit in a short phone page', height < 5000, height + ' px');
}

check('no console or CSP errors', problems.length === 0, [...new Set(problems)].slice(0, 3).join(' | '));
await fetch(`http://127.0.0.1:${CHROME_PORT}/json/close/${target.id}`);
console.log(failures ? `${failures} failed` : 'all checks passed');
process.exit(failures ? 1 : 0);
