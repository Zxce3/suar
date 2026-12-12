// A time-series chart readable by hover, tap and arrow keys; shared by server and monitor pages.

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

/** `data` is {from, to, points}; `def` names the series; `empty` is said when there are none. */
function drawChart(host, def, data, empty) {
    const points = data.points || [];
    if (!points.length) {
        host.innerHTML = '<div class="nodata">' + esc(empty) + '</div>';
        return;
    }
    const W = host.clientWidth || 400, H = 170;
    const from = data.from, to = Math.max(data.to, from + 1);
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
        if (cursors.get(def.id) !== best) { cursors.set(def.id, best); drawChart(host, def, data, empty); }
    };
    el.addEventListener('pointermove', move);
    el.addEventListener('pointerdown', move);
    el.addEventListener('pointerleave', (event) => { if (event.pointerType === 'mouse' && document.activeElement !== el) { cursors.delete(def.id); drawChart(host, def, data, empty); } });
    el.addEventListener('keydown', (event) => {
        const step = { ArrowLeft: -1, ArrowRight: 1, Home: -points.length, End: points.length }[event.key];
        if (!step) return;
        event.preventDefault();
        cursors.set(def.id, (cursors.get(def.id) ?? points.length - 1) + step);
        cursors.set(def.id, Math.max(0, Math.min(points.length - 1, cursors.get(def.id))));
        drawChart(host, def, data, empty);
    });
}
