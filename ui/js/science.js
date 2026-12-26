// The viewer for scientific data (HDF5, NetCDF, FITS): what is in the file at
// the left; at the right a picture or line of the values, the values, and notes.
const VIRIDIS = [[68, 1, 84], [71, 44, 122], [59, 81, 139], [44, 113, 142], [33, 144, 141], [39, 173, 129], [92, 200, 99], [170, 220, 50], [253, 231, 37]];
const SCIENCE_PAGE = 200, SCIENCE_COLUMNS = 100;
const el = (tag, name, text) => { const e = document.createElement(tag); if (name) e.className = name; if (text !== undefined) e.textContent = text; return e; };
const short = (v) => v === null || v === undefined || Number.isNaN(v) ? '–' : typeof v !== 'number' ? String(v) : v !== 0 && (Math.abs(v) >= 1e7 || Math.abs(v) < 1e-4) ? v.toExponential(3) : String(+v.toPrecision(6));
// "hours since 1900-01-01" → a date; other values as they are.
function placeName(v, axis) {
  const m = /^\s*(second|sec|s|minute|min|hour|hr|h|day|d)s?\s+since\s+(-?\d{1,4})-(\d{1,2})-(\d{1,2})(?:[T\s]+(\d{1,2}):(\d{1,2})(?::(\d{1,2}))?)?/i.exec(axis?.units || '');
  if (!m || !Number.isFinite(v) || (axis.calendar && !/^(standard|gregorian|proleptic_gregorian)$/i.test(axis.calendar)) || +m[2] < 1583) return short(v) + (axis?.units && !m ? ' ' + axis.units : '');
  const from = Date.UTC(+m[2], m[3] - 1, +m[4], +m[5] || 0, +m[6] || 0, +m[7] || 0), t = new Date(from + v * { s: 1e3, m: 6e4, h: 36e5, d: 864e5 }[m[1][0].toLowerCase()]);
  return Number.isNaN(+t) ? short(v) : t.toISOString().slice(0, 16).replace('T', ' ').replace(' 00:00', '');
}

async function openScience(path, me, current) {
  if (docSize > 1.2e9) throw new Error('This file is too large to be shown here (over 1.2 GB).');
  const worker = new Worker(new URL('js/science-worker.js', document.baseURI)), waiting = new Map();
  let asked = 0;
  me.close = () => { worker.terminate(); seen?.disconnect(); };
  worker.onmessage = ({ data }) => { const w = waiting.get(data.id); waiting.delete(data.id); if (data.error) w?.fail(new Error(data.error)); else w?.ok(data.result); };
  worker.onerror = (e) => { e.preventDefault?.(); for (const w of waiting.values()) w.fail(new Error('damaged')); waiting.clear(); };
  const ask = (op, more, move = []) => new Promise((ok, fail) => { const id = ++asked; waiting.set(id, { ok, fail }); worker.postMessage({ id, op, ...more }, move); });
  let seen = null, file;
  const type = typeKey(path).toUpperCase();
  try {
    const bytes = await bytesOf(path);
    file = await ask('open', { bytes }, [bytes]);
  } catch (e) { me.close(); throw /^This /.test(e.message) ? e : new Error(`This ${type} file is damaged or incomplete.`); }
  if (!current()) return me.close();

  const view = el('div', 'science'), side = el('nav', 'science-list'), main = el('div', 'science-main');
  side.setAttribute('aria-label', 'Data in this file');
  view.append(side, main);
  const colors = () => themeColors();
  const sizeOf = (i) => i.columns ? `${i.count.toLocaleString()} ${i.count === 1 ? 'row' : 'rows'}` : i.shape?.length ? i.shape.join(' × ') : '';
  const drawable = (i) => i.numeric && i.shape.length > 0 && i.shape.every(n => n > 0);
  const empty = (i) => i.shape?.some(n => n === 0) || (i.columns && !i.count);

  // ---- One array or table ----
  let turn = 0;
  const show = async (index) => {
    const mine = ++turn, item = file.items[index], now = () => current() && mine === turn;
    setPosition(path, { item: item?.path ?? '' });
    side.querySelectorAll('button').forEach(b => { const on = +b.dataset.index === index; b.classList.toggle('active', on); if (on) b.setAttribute('aria-current', 'true'); else b.removeAttribute('aria-current'); });
    seen?.disconnect();
    main.replaceChildren();
    main.scrollTop = 0;
    const attributes = (list, title) => {
      if (!list.length) return;
      const table = el('table', 'science-notes');
      for (const [k, v] of list) { const tr = el('tr'); tr.append(el('th', '', k), el('td', '', v)); table.append(tr); }
      main.append(el('h3', '', title), table);
    };
    if (!item) { main.append(el('h2', '', path.split(/[\\/]/).pop()), el('p', 'science-about', `${file.format} · ${file.items.filter(i => !i.group).length.toLocaleString()} ${file.items.filter(i => !i.group).length === 1 ? 'item' : 'items'}${file.more ? ', more are not listed' : ''}`)); attributes(file.attrs, 'About the file'); if (!file.attrs.length) main.append(el('p', 'science-about', 'The file says nothing more about itself.')); return; }
    main.append(el('h2', '', item.path));
    const about = [item.title && item.title !== item.path && item.title, item.group ? 'Group' : item.type, !item.group && item.shape?.length && !item.columns && item.shape.map((n, i) => (item.dims[i] ? item.dims[i] + ' ' : '') + n.toLocaleString()).join(' × '), item.columns && sizeOf(item), item.units && `in ${item.units}`].filter(Boolean).join(' · ');
    main.append(el('p', 'science-about', about));
    if (item.note) main.append(el('p', 'science-about', item.note));
    else if (empty(item)) main.append(el('p', 'science-about', 'There are no values in it.'));
    else if (!item.group) {
      const n = item.shape.length, free = item.columns || item.color ? 0 : Math.max(0, n - 2), fixed = new Array(free).fill(0), sliders = el('div', 'science-sliders'), picture = el('div', 'science-picture'), values = el('div', 'science-values');
      main.append(sliders, picture, values);
      const fail = (box, e) => { if (now()) box.replaceChildren(el('p', 'science-about', e.message)); };
      let from = 0, drawn = 0, read = 0;

      const table = async () => {
        const my = ++read;
        try {
          const t = await ask('values', { index, fixed, from, count: SCIENCE_PAGE, columns: SCIENCE_COLUMNS });
          if (!now() || my !== read) return;
          const box = el('div', 'table-scroll'), grid = el('table'), head = el('tr'), body = el('tbody');
          const names = item.columns ? item.columns.map(c => [c.name, c.units || c.type]) : n < 2 ? [...(t.along ? [[t.along.name, t.along.units]] : []), ['Value', item.units]] : Array.from({ length: t.shown || 0 }, (_, i) => [String(i), '']);
          head.append(el('th'), ...names.map(([a, b]) => { const th = el('th', '', a); if (b) th.append(el('small', '', b)); return th; }));
          for (const [i, row] of t.rows.entries()) {
            const tr = el('tr');
            tr.append(el('th', '', n || item.columns ? String(from + i) : ''), ...row.map((v, k) => {
              const date = v !== null && t.along && k === 0 && placeName(+v, t.along), td = el('td', v === null ? 'null' : /^-?[\d.]/.test(v) ? 'number' : '', v === null ? '–' : date && /^\d{4}-/.test(date) ? date : v);
              if (v?.length > 40) td.title = v;
              return td;
            }));
            body.append(tr);
          }
          const top = el('thead');
          top.append(head);
          grid.append(top, body);
          box.append(grid);
          box.tabIndex = 0;
          const bar = el('div', 'science-pages'), last = Math.min(t.total, from + SCIENCE_PAGE);
          if (t.total > SCIENCE_PAGE) {
            for (const [label, to, title] of [['◀', from - SCIENCE_PAGE, 'Rows before'], ['▶', from + SCIENCE_PAGE, 'Next rows']]) {
              const b = el('button', '', label);
              b.title = title;
              b.setAttribute('aria-label', title);
              b.disabled = to < 0 || to >= t.total;
              b.onclick = () => { from = to; table(); };
              bar.append(b);
            }
            bar.append(` Rows ${from.toLocaleString()} to ${(last - 1).toLocaleString()} of ${t.total.toLocaleString()}`);
          }
          if (n > 1 && !item.columns && item.shape[n - 1] > SCIENCE_COLUMNS) bar.append(`${bar.childNodes.length ? ', ' : ''}the first ${SCIENCE_COLUMNS} of ${item.shape[n - 1].toLocaleString()} columns`);
          values.replaceChildren(el('h3', '', n || item.columns ? 'Values' : 'Value'), ...(bar.childNodes.length ? [bar] : []), box);
        } catch (e) { fail(values, e); }
      };

      const plot = async () => {
        const my = ++drawn;
        try {
          if (n === 1) { const p = await ask('line', { index, most: 4000 }); if (now() && my === drawn) drawLine(picture, p, item, colors()); } else { const p = await ask('picture', { index, fixed, most: 1200 }); if (now() && my === drawn) drawPicture(picture, p, item, colors()); }
        } catch (e) { fail(picture, e); }
      };
      const draws = drawable(item) && item.shape.some(n => n > 1);
      if (draws) { picture.append(el('p', 'science-about', 'Drawing…')); seen = new ResizeObserver(() => picture.redraw?.()); seen.observe(picture); }

      for (let d = 0; d < free; d++) {
        const row = el('label'), slider = el('input'), say = el('output');
        slider.type = 'range';
        slider.max = item.shape[d] - 1;
        slider.value = 0;
        slider.disabled = item.shape[d] < 2;
        let axis = null, later;
        const tell = () => { say.textContent = `${+slider.value + 1} of ${item.shape[d]}${axis ? ' · ' + placeName(axis.values[slider.value], axis) : ''}`; };
        slider.oninput = () => { fixed[d] = +slider.value; tell(); clearTimeout(later); later = setTimeout(() => { if (!now()) return; from = 0; if (draws) plot(); table(); }, 120); };
        tell();
        row.append(el('span', '', item.dims[d] || `Dimension ${d + 1}`), slider, say);
        sliders.append(row);
        ask('axis', { index, dim: d }).then(a => { axis = a; tell(); }).catch(() => {});
      }
      await Promise.all([draws && plot(), !item.color && table()]);
      if (!now()) return;
    }
    attributes(item.attrs, item.group ? 'About this group' : type.startsWith('FI') ? 'Header' : 'Notes');
  };

  // ---- The list ----
  const entry = (label, small, index, depth) => {
    const b = el('button');
    b.dataset.index = index;
    b.style.paddingLeft = 10 + depth * 14 + 'px';
    b.append(el('span', '', label), el('small', '', small));
    b.title = label + (file.items[index]?.title ? `: ${file.items[index].title}` : '');
    b.onclick = () => show(index);
    return b;
  };
  side.append(entry('About the file', file.format, -1, 0));
  file.items.forEach((item, i) => { const parts = file.format === 'FITS' ? [item.path] : item.path.split('/'); const b = entry(parts.at(-1), item.group ? '' : sizeOf(item) || (item.note ? '' : 'one value'), i, parts.length - 1); if (item.group) b.classList.add('group'); side.append(b); });
  side.onkeydown = (e) => {
    const all = [...side.children], at = all.indexOf(document.activeElement), to = { ArrowDown: at + 1, ArrowUp: at - 1, Home: 0, End: all.length - 1 }[e.key];
    if (to === undefined || at < 0) return;
    e.preventDefault();
    all[to]?.focus();
    all[to]?.click();
  };
  viewerWrap.replaceChildren(view);
  if (file.cut) { const w = el('div', 'incomplete-warning', 'This file is incomplete: its end is missing. Only what is left of it is shown.'); w.setAttribute('role', 'alert'); viewerWrap.prepend(w); }
  // First what was seen last, or else what makes the best picture.
  const last = getPosition(path)?.item, names = new Set(file.items.flatMap(i => i.dims || []));
  let first = last === undefined ? -1 : file.items.findIndex(i => i.path === last);
  if (last === undefined) {
    const score = (i) => i.group || i.note || empty(i) ? 0 : i.color ? 5 : drawable(i) && i.shape.length > 1 && i.shape.slice(-2).every(n => n > 1) ? (/(^|\/|_)(lat|lon|latitude|longitude|bounds|bnds)(_|$)/i.test(i.path) ? 3 : 6) : i.columns ? 4 : names.has(i.path) ? 1 : 2;
    const best = Math.max(0, ...file.items.map(score));
    if (best) first = file.items.findIndex(i => score(i) === best);
  }
  show(first).catch(e => console.warn(e));
}

const canvasFor = (box, height) => {
  const canvas = el('canvas'), ratio = Math.min(devicePixelRatio || 1, 2), w = Math.max(240, box.clientWidth);
  canvas.width = Math.round(w * ratio);
  canvas.height = Math.round(height * ratio);
  canvas.style.height = height + 'px';
  const to = canvas.getContext('2d');
  to.scale(ratio, ratio);
  to.font = '11px system-ui, sans-serif';
  return { canvas, to, w };
};
const edge = (axis, i, by) => axis ? placeName(axis.values[i], axis) : short(i * by);

function drawPicture(box, p, item, c) {
  if (p.channels === 1 && !Number.isFinite(p.min)) { box.replaceChildren(el('p', 'science-about', 'All values are missing.')); box.redraw = null; return; }
  // North, and the first line of FITS pictures' last, is up.
  const flip = item.up || (p.y && /lat|north|^y$/i.test(p.y.name) && p.y.values.at(-1) > p.y.values[0]), { width: w, height: h, channels } = p;
  const image = document.createElement('canvas');
  image.width = w;
  image.height = h;
  const pixels = new ImageData(w, h), out = pixels.data, span = p.high - p.low || 1;
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) {
    const o = ((flip ? h - 1 - y : y) * w + x) * 4, v = p.values[(y * w + x) * channels];
    if (channels > 1) { for (let k = 0; k < 3; k++) out[o + k] = p.values[(y * w + x) * channels + k]; out[o + 3] = channels === 4 ? p.values[(y * w + x) * 4 + 3] : 255; continue; }
    if (!Number.isFinite(v)) continue;
    const t = Math.max(0, Math.min(1, (v - p.low) / span));
    if (item.gray) out[o] = out[o + 1] = out[o + 2] = t * 255;
    else { const s = t * (VIRIDIS.length - 1), i = Math.min(VIRIDIS.length - 2, Math.floor(s)), f = s - i; for (let k = 0; k < 3; k++) out[o + k] = VIRIDIS[i][k] * (1 - f) + VIRIDIS[i + 1][k] * f; }
    out[o + 3] = 255;
  }
  image.getContext('2d').putImageData(pixels, 0, 0);
  const canvas = el('canvas'), say = el('div', 'science-hover', ' '), scale = el('div', 'science-scale');
  const paint = () => {
    // Real proportions, but never a thin strip.
    const wide = Math.max(200, box.clientWidth - 2), shape = Math.max(.25, Math.min(6, w * p.by[1] / (h * p.by[0]))), most = Math.max(260, Math.min(560, innerHeight * .6)), cw = Math.min(wide, most * shape), ch = cw / shape, ratio = Math.min(devicePixelRatio || 1, 2);
    canvas.width = Math.round(cw * ratio);
    canvas.height = Math.round(ch * ratio);
    canvas.style.width = cw + 'px';
    canvas.style.height = ch + 'px';
    const to = canvas.getContext('2d');
    to.imageSmoothingEnabled = canvas.width < w;
    to.drawImage(image, 0, 0, canvas.width, canvas.height);
  };
  canvas.setAttribute('role', 'img');
  canvas.setAttribute('aria-label', `Picture of ${item.path}`);
  canvas.onpointermove = (e) => {
    const r = canvas.getBoundingClientRect(), x = Math.min(w - 1, Math.max(0, Math.floor((e.clientX - r.left) / r.width * w))), row = Math.min(h - 1, Math.max(0, Math.floor((e.clientY - r.top) / r.height * h))), y = flip ? h - 1 - row : row;
    const v = channels > 1 ? Array.from(p.values.slice((y * w + x) * channels, (y * w + x + 1) * channels)).join(', ') : short(p.values[y * w + x]);
    say.textContent = `${p.y?.name || item.dims[item.shape.length - 2 - (channels > 1 ? 1 : 0)] || 'row'} ${edge(p.y, y, p.by[0])}, ${p.x?.name || item.dims[item.shape.length - 1 - (channels > 1 ? 1 : 0)] || 'column'} ${edge(p.x, x, p.by[1])}: ${v}${item.units && v !== '–' ? ' ' + item.units : ''}`;
  };
  canvas.onpointerleave = () => { say.textContent = ' '; };
  if (channels === 1) {
    const bar = el('i');
    bar.style.background = item.gray ? 'linear-gradient(90deg, #000, #fff)' : `linear-gradient(90deg, ${VIRIDIS.map(v => `rgb(${v})`).join(', ')})`;
    scale.append(short(p.low), bar, short(p.high) + (item.units ? ' ' + item.units : ''));
    if (p.min < p.low || p.max > p.high) scale.append(el('small', '', `all values: ${short(p.min)} to ${short(p.max)}`));
  }
  const note = p.by.some(b => b > 1) ? [el('p', 'science-about', `Large: one point of every ${p.by[0]} × ${p.by[1]} is drawn.`)] : [];
  box.replaceChildren(canvas, say, scale, ...note);
  box.redraw = paint;
  paint();
}

function drawLine(box, p, item, c) {
  const n = p.values.length, say = el('div', 'science-hover', ' '), H = 260;
  if (!Number.isFinite(p.min)) { box.replaceChildren(el('p', 'science-about', 'All values are missing.')); box.redraw = null; return; }
  const holder = el('div');
  box.replaceChildren(holder, say);
  let was = 0;
  const xs = p.x && p.x.values.every((v, i, a) => Number.isFinite(v) && (!i || (v - a[i - 1]) * (a[1] - a[0]) > 0)) ? p.x.values : null;
  const paint = () => {
    if (box.clientWidth === was) return;
    was = box.clientWidth;
    const { canvas, to, w } = canvasFor(box, H), left = 74, top = 12, right = w - 14, bottom = H - 26, low = p.min, span = p.max - p.min || 1, base = p.max === p.min ? p.min - .5 : low;
    const X = (i) => left + (xs ? (xs[i] - xs[0]) / (xs[n - 1] - xs[0]) : i / (n - 1)) * (right - left), Y = (v) => bottom - (v - base) / span * (bottom - top);
    to.strokeStyle = c.grid;
    to.fillStyle = c.muted;
    to.textBaseline = 'middle';
    to.textAlign = 'right';
    for (let i = 0; i <= 4; i++) { const v = base + span * i / 4, y = Y(v); to.beginPath(); to.moveTo(left, y); to.lineTo(right, y); to.stroke(); to.fillText(short(v), left - 8, y); }
    to.textBaseline = 'alphabetic';
    const marks = Math.max(1, Math.min(5, Math.floor((right - left) / 130)));
    for (let m = 0; m <= marks; m++) {
      const i = Math.round((n - 1) * m / marks);
      to.textAlign = m === 0 ? 'left' : m === marks ? 'right' : 'center';
      to.fillText(edge(p.x, i, p.by), X(i), H - 8);
    }
    to.strokeStyle = to.fillStyle = c.accent;
    to.lineWidth = 1.5;
    to.lineJoin = 'round';
    to.beginPath();
    let on = false;
    for (let i = 0; i < n; i++) { const v = p.values[i]; if (!Number.isFinite(v)) { on = false; continue; } if (on) to.lineTo(X(i), Y(v)); else to.moveTo(X(i), Y(v)); on = true; }
    to.stroke();
    if (n <= 60) for (let i = 0; i < n; i++) if (Number.isFinite(p.values[i])) { to.beginPath(); to.arc(X(i), Y(p.values[i]), 2.5, 0, 7); to.fill(); }
    canvas.setAttribute('role', 'img');
    canvas.setAttribute('aria-label', `Line of ${item.path}`);
    canvas.onpointermove = (e) => {
      const at = e.clientX - canvas.getBoundingClientRect().left;
      let i = Math.max(0, Math.min(n - 1, Math.round((at - left) / (right - left) * (n - 1))));
      if (xs) { let a = 0, b = n - 1; while (b - a > 1) { const m = (a + b) >> 1; if (X(m) < at) a = m; else b = m; } i = at - X(a) < X(b) - at ? a : b; }
      say.textContent = `${p.x?.name || item.dims[0] || 'place'} ${edge(p.x, i, p.by)}: ${short(p.values[i])}${item.units ? ' ' + item.units : ''}`;
    };
    canvas.onpointerleave = () => { say.textContent = ' '; };
    holder.replaceChildren(canvas);
  };
  if (p.by > 1) box.append(el('p', 'science-about', `Long: one value of every ${p.by} is drawn.`));
  box.redraw = paint;
  paint();
}
