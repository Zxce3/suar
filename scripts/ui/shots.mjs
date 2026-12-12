// Screenshots every page at two widths in both themes, and fails on any console or CSP error.
// Plain Node (22+) driving headless Chrome over the DevTools protocol; no packages.
// usage: node shots.mjs OUT_DIR DEMO_URL EMPTY_URL FRESH_URL CHROME_PORT
import { writeFileSync, mkdirSync } from 'node:fs';
const [, , out, demo, empty, fresh, port] = process.argv;
const EMAIL = 'admin@example.com', PASSWORD = 'demo-password-1';
mkdirSync(out, { recursive: true });

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const target = await (await fetch(`http://127.0.0.1:${port}/json/new?about:blank`, { method: 'PUT' })).json();
const ws = new WebSocket(target.webSocketDebuggerUrl);
await new Promise((r) => ws.addEventListener('open', r));
let id = 0, where = '';
const waiting = new Map(), problems = [];
ws.addEventListener('message', (event) => {
    const m = JSON.parse(event.data);
    if (m.id) { waiting.get(m.id)?.(m); waiting.delete(m.id); return; }
    const p = m.params;
    if (m.method === 'Runtime.exceptionThrown') problems.push(`${where}: ${p.exceptionDetails.exception?.description}`);
    if (m.method === 'Runtime.consoleAPICalled' && ['error', 'warning'].includes(p.type)) problems.push(`${where}: console.${p.type} ${p.args.map((a) => a.value ?? a.description).join(' ')}`);
    if (m.method === 'Log.entryAdded' && ['error', 'warning'].includes(p.entry.level)) {
        // The not-found page is meant to answer 404.
        if (!(where.startsWith('404') && p.entry.url?.endsWith('/nope'))) problems.push(`${where}: ${p.entry.text} ${p.entry.url || ''}`);
    }
});
const send = (method, params = {}) => new Promise((resolve) => { waiting.set(++id, resolve); ws.send(JSON.stringify({ id, method, params })); });
const js = async (expression) => (await send('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true })).result.result?.value;
for (const domain of ['Page', 'Runtime', 'Log', 'Network']) await send(`${domain}.enable`);

const go = async (url) => { await send('Page.navigate', { url }); await sleep(1800); };
const login = async (base) => {
    await send('Network.clearBrowserCookies');
    await go(`${base}/login`);
    await js(`document.querySelector('[name=email]').value='${EMAIL}';document.querySelector('[name=password]').value='${PASSWORD}';document.querySelector('[name=password]').form.submit()`);
    await sleep(1500);
};

const pages = [
    ['login', demo, '/login', false],
    ['install', fresh, '/install', false],
    ['404', demo, '/nope', true],
    ['dashboard', demo, '/dashboard', true],
    ['dashboard-empty', empty, '/dashboard', true],
    ['server', demo, '/server?id=demo00000000002', true],
    ['server-offline', demo, '/server?id=demo00000000007', true],
    ['monitors', demo, '/monitors', true],
    ['settings', demo, '/settings', true],
    ['status', demo, '/status', false],
];
let signedInTo = null;
for (const [name, base, path, auth] of pages) {
    if (auth && signedInTo !== base) { where = `${name} login`; await login(base); signedInTo = base; }
    if (!auth) { await send('Network.clearBrowserCookies'); signedInTo = null; }
    for (const width of [1440, 390]) {
        for (const theme of ['light', 'dark']) {
            where = `${name} ${width} ${theme}`;
            const mobile = width < 500;
            await send('Emulation.setDeviceMetricsOverride', { width, height: mobile ? 844 : 900, deviceScaleFactor: 1, mobile });
            await send('Emulation.setTouchEmulationEnabled', { enabled: mobile });
            await send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value: theme }] });
            await go(base + path);
            await js(`try { localStorage.removeItem('theme') } catch (e) {}`);
            const size = (await send('Page.getLayoutMetrics')).result.cssContentSize;
            const shot = await send('Page.captureScreenshot', { format: 'jpeg', quality: 72, captureBeyondViewport: true, clip: { x: 0, y: 0, width, height: Math.max(size.height, mobile ? 844 : 900), scale: 1 } });
            writeFileSync(`${out}/${name}-${width}-${theme}.jpg`, Buffer.from(shot.result.data, 'base64'));
            const overflow = await js('document.documentElement.scrollWidth - innerWidth');
            if (overflow > 0) console.log(`note: ${where} scrolls sideways by ${overflow}px`);
        }
    }
}
await fetch(`http://127.0.0.1:${port}/json/close/${target.id}`);
console.log(`${pages.length * 4} screenshots in ${out}`);
console.log(`console/CSP problems: ${problems.length}`);
for (const p of [...new Set(problems)]) console.log('  ' + p);
process.exit(problems.length ? 1 : 0);
