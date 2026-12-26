// Reads scientific data away from the page: HDF5 and NetCDF-4 (with h5wasm),
// classic NetCDF, its text form CDL, and FITS.
//
// A reader has `items` (groups, arrays and tables) and gives parts of them:
//   slab(item, start, count, step) → values in a flat list, the last dimension fastest
//   rows(item, from, count) → rows of a table
const DAMAGED = (what) => new Error(`This ${what} file is damaged or incomplete.`);
const product = (list) => list.reduce((a, b) => a * b, 1);
const ascii = (bytes, from, count) => { let s = ''; for (let i = from; i < from + count && i < bytes.length; i++) s += String.fromCharCode(bytes[i]); return s; };
const decoder = new TextDecoder();

// Values that lie in the file at even distances. `strides`: bytes between
// neighbours in each dimension. What is beyond the end of the file is NaN.
function strided(view, at, strides, size, get, start, count, step) {
  const out = new Array(product(count)), n = count.length;
  let k = 0;
  const walk = (dim, offset) => {
    if (dim === n) { out[k++] = offset + size <= view.byteLength ? get(offset) : NaN; return; }
    for (let i = 0; i < count[dim]; i++) walk(dim + 1, offset + (start[dim] + i * step[dim]) * strides[dim]);
  };
  walk(0, at);
  return out;
}

// ---- Classic NetCDF ----
const NC_TYPES = { 1: ['int8', 1], 2: ['char', 1], 3: ['int16', 2], 4: ['int32', 4], 5: ['float32', 4], 6: ['float64', 8], 7: ['uint8', 1], 8: ['uint16', 2], 9: ['uint32', 4], 10: ['int64', 8], 11: ['uint64', 8] };
const getter = (view, type, little = false) => ({
  int8: (o) => view.getInt8(o), uint8: (o) => view.getUint8(o), char: (o) => view.getUint8(o), int16: (o) => view.getInt16(o, little), uint16: (o) => view.getUint16(o, little), int32: (o) => view.getInt32(o, little),
  uint32: (o) => view.getUint32(o, little), float32: (o) => view.getFloat32(o, little), float64: (o) => view.getFloat64(o, little), int64: (o) => view.getBigInt64(o, little), uint64: (o) => view.getBigUint64(o, little),
}[type]);

function openNetcdf(bytes) {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength), version = bytes[3];
  let at = 4;
  const whole = (wide) => { const v = wide ? Number(view.getBigUint64(at)) : view.getUint32(at); at += wide ? 8 : 4; return v; };
  const size = () => whole(version === 5);
  const name = () => { const n = size(); if (at + n > bytes.length) throw new RangeError(); const s = decoder.decode(bytes.subarray(at, at + n)).replace(/\0+$/, ''); at += Math.ceil(n / 4) * 4; return s; };
  const list = (read) => { const tag = whole(), n = size(); if (!tag && n) throw new RangeError(); if (n > 1e6) throw new RangeError(); return Array.from({ length: n }, read); };
  const attribute = () => {
    const key = name(), type = NC_TYPES[whole()], n = size();
    if (!type || at + n * type[1] > bytes.length) throw new RangeError();
    const get = getter(view, type[0]), from = at;
    at += Math.ceil(n * type[1] / 4) * 4;
    if (type[0] === 'char') return [key, decoder.decode(bytes.subarray(from, from + n)).replace(/\0+$/, '')];
    const values = Array.from({ length: n }, (_, i) => get(from + i * type[1]));
    return [key, values.length === 1 ? values[0] : values, type[0]];
  };
  let records, dims, globals, vars;
  try {
    records = size();
    dims = list(() => ({ name: name(), size: size() }));
    globals = list(attribute);
    vars = list(() => {
      const v = { name: name(), dims: Array.from({ length: size() }, () => dims[size()]) };
      v.attrs = list(attribute);
      [v.type, v.size] = NC_TYPES[whole()];
      v.bytes = size();
      v.begin = whole(version !== 1);
      v.record = v.dims[0]?.size === 0;
      return v;
    });
  } catch { throw DAMAGED('NetCDF'); }
  const recorded = vars.filter(v => v.record);
  // The size of a value list is rounded up to 4 bytes, unless it is the only one with records.
  const length = (v) => product(v.dims.slice(1).map(d => d.size)) * v.size, padded = (n) => Math.ceil(n / 4) * 4;
  const step = recorded.length === 1 ? length(recorded[0]) : recorded.reduce((n, v) => n + padded(length(v)), 0);
  if (records === 0xffffffff || records > 1e12) records = step ? Math.max(0, Math.floor((bytes.length - Math.min(...recorded.map(v => v.begin))) / step)) : 0;
  let cut = false;
  const items = vars.map(v => {
    const shape = v.dims.map((d, i) => i === 0 && v.record ? records : d.size), strides = new Array(shape.length);
    let s = v.size;
    for (let i = shape.length - 1; i >= 0; i--) { strides[i] = i === 0 && v.record ? step : s; s *= shape[i]; }
    const n = product(shape);
    if (n && v.begin + shape.reduce((end, d, i) => end + (d - 1) * strides[i], 0) + v.size > bytes.length) cut = true;
    const item = { path: v.name, shape, dims: v.dims.map(d => d.name), type: v.type, attrs: v.attrs, strides, begin: v.begin, width: v.size };
    if (v.type === 'char' && shape.length) { item.text = shape.at(-1); item.shape = shape.slice(0, -1); item.dims = item.dims.slice(0, -1); item.type = 'text'; }
    return item;
  });
  return {
    format: version === 5 ? 'NetCDF (64-bit data)' : version === 2 ? 'NetCDF (64-bit offset)' : 'NetCDF (classic)', attrs: globals, items, cut,
    slab(item, start, count, step) {
      if (item.text === undefined) return strided(view, item.begin, item.strides, item.width, getter(view, item.type), start, count, step);
      return strided(view, item.begin, item.strides.slice(0, -1), 0, (o) => decoder.decode(bytes.subarray(o, o + item.text)).replace(/[\0 ]+$/, ''), start, count, step);
    },
  };
}

// ---- CDL, the text form of NetCDF ----
function openCdl(text) {
  const tokens = text.match(/"(?:\\[\s\S]|[^"\\])*"|'(?:\\.|[^'\\])*'|\/\/[^\n]*|[{}=:;,()]|(?:\\.|[^\s{}=:;,()"'\\])+/g)?.filter(t => !t.startsWith('//')) || [];
  let at = 0;
  const next = () => { if (at >= tokens.length) throw DAMAGED('CDL'); return tokens[at++]; };
  const need = (t) => { if (next() !== t) throw DAMAGED('CDL'); };
  const plain = (t) => t.replace(/\\(.)/g, '$1');
  const string = (t) => t.slice(1, -1).replace(/\\n/g, '\n').replace(/\\t/g, '\t').replace(/\\([^0-9])/g, '$1');
  const value = (t) => {
    if (t[0] === '"' || t[0] === "'") return string(t);
    if (t === '_') return NaN;
    if (/^[-+]?(nan|inf)/i.test(t)) return /nan/i.test(t) ? NaN : t[0] === '-' ? -Infinity : Infinity;
    if (/^0x/i.test(t)) return parseInt(t, 16);
    if (/^[-+]?\d{16,}[ul]*$/i.test(t)) return BigInt(t.replace(/[ul]+$/i, ''));
    return /^[-+]?[\d.]/.test(t) ? parseFloat(t) : plain(t);
  };
  // Until ";": values, with "{…}" kept as text.
  const values = () => {
    const out = [];
    for (let t = next(); t !== ';'; t = next()) {
      if (t === ',') continue;
      if (t === '{') { let depth = 1, s = '{'; while (depth) { t = next(); depth += (t === '{') - (t === '}'); s += t === ',' ? ', ' : t; } out.push(s); } else if (t === '(') { while (next() !== ')'); } else out.push(value(t));
    }
    return out;
  };
  const items = [], header = [], one = (v) => v.length === 1 ? v[0] : v;
  const SECTIONS = ['types', 'dimensions', 'variables', 'data', 'group'];
  const body = (prefix, outer, depth) => {
    const dims = new Map(outer), vars = new Map(), group = prefix ? { path: prefix.slice(0, -1), group: true, attrs: [] } : null;
    if (group) items.push(group);
    if (depth > 30) throw DAMAGED('CDL');
    let section = 'variables';
    for (;;) {
      const t = next();
      if (t === '}') break;
      if (SECTIONS.includes(t) && tokens[at] === ':') {
        at++;
        section = t;
        if (t === 'group') { const name = plain(next()); need('{'); body(prefix + name + '/', dims, depth + 1); if (tokens[at] === ';') at++; section = 'variables'; }
        continue;
      }
      if (section === 'types') { while (!(SECTIONS.includes(tokens[at]) && tokens[at + 1] === ':') && tokens[at] !== undefined) at++; continue; }
      if (section === 'dimensions') {
        let name = t;
        for (;;) {
          need('=');
          let n = next();
          if (/^unlimited$/i.test(n)) { n = 0; if (tokens[at] === '(') while (next() !== ')'); }
          dims.set(plain(name), { name: plain(name), size: parseInt(n) || 0, open: !parseInt(n) });
          if (next() === ';') break;
          name = next();
        }
      } else if (section === 'data') { need('='); const v = vars.get(plain(t)); const list = values(); if (v) v.values = list; }
      else {
        // ":title = …", "name:units = …", "string name:units = …" or "float name(time), other ;"
        const before = [t];
        while (![':', '(', ';', ',', '='].includes(tokens[at])) before.push(next());
        const colon = t === ':' ? (at--, at++, true) : tokens[at] === ':';
        if (t === ':') { const key = plain(before[1]); need('='); (group ? group.attrs : header).push([key, one(values())]); continue; }
        if (colon) {
          at++;
          const key = plain(next()), owner = vars.get(plain(before.at(-1)));
          need('=');
          const v = one(values());
          if (before.length > 1 && !owner) (group ? group.attrs : header).push([key, v]); else owner?.attrs.push([key, v]);
          continue;
        }
        const type = before.slice(0, -1).join(' ');
        for (let name = before.at(-1); ;) {
          const own = [];
          if (tokens[at] === '(') { at++; for (let d = next(); d !== ')'; d = next()) if (d !== ',') own.push(dims.get(plain(d).split('/').pop()) || { name: plain(d), size: 1 }); }
          const v = { path: prefix + plain(name), dims: own, type: { byte: 'int8', ubyte: 'uint8', short: 'int16', ushort: 'uint16', int: 'int32', long: 'int32', uint: 'uint32', float: 'float32', real: 'float32', double: 'float64' }[type] || type, attrs: [], values: [] };
          vars.set(plain(name), v);
          items.push(v);
          if (next() === ';') break;
          name = next();
        }
      }
    }
    // How long the dimensions without a fixed size are.
    for (const v of vars.values()) {
      const rest = product(v.dims.slice(1).map(d => d.size)) || 1, text = v.type === 'char';
      if (v.dims[0]?.open) v.dims[0].size = Math.max(v.dims[0].size, Math.ceil((text ? v.values.length * (v.dims.length > 1 ? rest : 1) : v.values.length) / rest));
    }
  };
  if (next() !== 'netcdf') throw DAMAGED('CDL');
  while (next() !== '{');
  body('', new Map(), 0);
  for (const v of items) {
    if (v.group) continue;
    v.shape = v.dims.map(d => d.size);
    v.dims = v.dims.map(d => d.name);
    if (v.type === 'char' && v.shape.length) { v.shape.pop(); v.dims.pop(); v.type = 'text'; }
  }
  return {
    format: 'CDL (NetCDF as text)', attrs: header, items,
    slab(item, start, count, step) {
      const strides = item.shape.map((_, i) => product(item.shape.slice(i + 1)));
      const out = [];
      const walk = (d, o) => { if (d === count.length) out.push(item.values[o] ?? NaN); else for (let i = 0; i < count[d]; i++) walk(d + 1, o + (start[d] + i * step[d]) * strides[d]); };
      walk(0, 0);
      return out;
    },
  };
}

// ---- FITS ----
async function unzip(bytes) {
  return new Uint8Array(await new Response(new Blob([bytes]).stream().pipeThrough(new DecompressionStream('gzip'))).arrayBuffer());
}
// Rice coding, as in CFITSIO.
function unrice(c, count, width, block) {
  const [fsbits, fsmax] = { 1: [3, 6], 2: [4, 14], 4: [5, 25] }[width], bbits = 1 << fsbits, out = new Int32Array(count);
  let at = 0, last = 0;
  for (; at < width; at++) last = (last << 8) | c[at];
  if (width === 2) last = last << 16 >> 16;
  let b = c[at++], bits = 8;
  const wrap = width === 4 ? (v) => v | 0 : width === 2 ? (v) => v << 16 >> 16 : (v) => v & 255;
  const back = (d) => d & 1 ? ~(d >>> 1) : d >>> 1;
  for (let i = 0; i < count;) {
    bits -= fsbits;
    while (bits < 0) { b = (b << 8) | c[at++]; bits += 8; }
    const fs = (b >>> bits) - 1, end = Math.min(i + block, count);
    b &= (1 << bits) - 1;
    if (at > c.length + 8) throw DAMAGED('FITS');
    if (fs < 0) for (; i < end; i++) out[i] = last;
    else if (fs === fsmax) for (; i < end; i++) {
      let k = bbits - bits, d = k < 32 ? b << k : 0;
      for (k -= 8; k >= 0; k -= 8) { b = c[at++]; d |= b << k; }
      if (bits > 0) { b = c[at++]; d |= b >>> -k; b &= (1 << bits) - 1; } else b = 0;
      out[i] = last = wrap(back(d >>> 0) + last);
    }
    else for (; i < end; i++) {
      while (b === 0) { bits += 8; b = c[at++]; if (b === undefined) throw DAMAGED('FITS'); }
      const zeros = bits - (32 - Math.clz32(b));
      bits -= zeros + 1;
      b ^= 1 << bits;
      bits -= fs;
      while (bits < 0) { b = (b << 8) | c[at++]; bits += 8; }
      out[i] = last = wrap(back(((zeros << fs) | (b >>> bits)) >>> 0) + last);
      b &= (1 << bits) - 1;
    }
  }
  return out;
}
let noise = null; // the numbers FITS uses to hide the steps of rounded values
function fitsNoise() {
  if (noise) return noise;
  noise = new Float32Array(10000);
  for (let i = 0, seed = 1; i < 10000; i++) { seed = (16807 * seed) % 2147483647; noise[i] = seed / 2147483647; }
  return noise;
}

function openFits(bytes) {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength), items = [];
  let at = 0, cut = false, first = null;
  const IMAGE = { 8: ['uint8', 1], 16: ['int16', 2], 32: ['int32', 4], 64: ['int64', 8], '-32': ['float32', 4], '-64': ['float64', 8] };
  while (at < bytes.length) {
    // The header: lines of 80 characters.
    const cards = [], h = {}, from = at;
    let ended = false;
    for (; at + 80 <= bytes.length && !ended; at += 80) {
      const line = ascii(bytes, at, 80), key = line.slice(0, 8).trim();
      if (key === 'END') { ended = true; continue; }
      if (cards.length > 20000 || (cards.length === 0 && !/^(SIMPLE|XTENSION)/.test(line))) break;
      if (key === 'CONTINUE' && cards.length) {
        const more = /'((?:[^']|'')*)'/.exec(line)?.[1].replace(/''/g, "'").trimEnd(), last = cards.at(-1);
        if (more !== undefined && typeof last[1] === 'string') h[last[0]] = last[1] = last[1].replace(/&$/, '') + more;
        continue;
      }
      if (line[8] !== '=' ) { if (key && line.slice(8).trim()) { const l = cards.at(-1); if (l?.[0] === key && /COMMENT|HISTORY/.test(key)) l[1] += '\n' + line.slice(8).trimEnd(); else cards.push([key, line.slice(8).trimEnd()]); } continue; }
      const text = /^\s*'((?:[^']|'')*)'/.exec(line.slice(9));
      let v = text ? text[1].replace(/''/g, "'").trimEnd() : line.slice(9).split('/')[0].trim();
      if (!text) v = v === 'T' ? true : v === 'F' ? false : v !== '' && Number.isFinite(+v.replace('D', 'E')) ? +v.replace('D', 'E') : v;
      h[key] = v;
      cards.push([key, v]);
    }
    if (!ended) {
      if (!items.length) throw new Error('This FITS file is damaged or incomplete: its header is cut short.');
      // What follows may be only filling.
      if (cards.length) cut = true;
      break;
    }
    at = from + Math.ceil((at - from) / 2880) * 2880;
    first ||= cards;
    const axes = Array.from({ length: Math.min(+h.NAXIS || 0, 999) }, (_, i) => +h['NAXIS' + (i + 1)] || 0), begin = at;
    const groups = h.GROUPS === true && axes[0] === 0;
    const length = !axes.length ? 0 : Math.abs(+h.BITPIX || 8) / 8 * (+h.GCOUNT || 1) * ((+h.PCOUNT || 0) + product(groups ? axes.slice(1) : axes));
    if (begin + length > bytes.length) cut = true;
    at += Math.ceil(length / 2880) * 2880;
    const n = items.length, kind = h.XTENSION, name = h.EXTNAME || (n ? `Part ${n + 1}` : 'Primary');
    const item = { path: name + (h.EXTVER > 1 ? ` (${h.EXTVER})` : ''), attrs: cards, shape: [], dims: [], type: '', begin, h };
    items.push(item);
    const image = (dims, type) => {
      item.shape = [...dims].reverse();
      item.dims = dims.map((_, i) => String(h['CTYPE' + (i + 1)] || '').split('--')[0].replace(/-+$/, '') || ['x', 'y', 'z'][i] || `axis ${i + 1}`).reverse();
      item.type = type;
      item.up = true; // the first line is the lowest
      item.gray = true;
      item.units = h.BUNIT;
      if (h.BSCALE !== undefined && h.BSCALE !== 1) item.scale = h.BSCALE;
      if (h.BZERO) item.offset = h.BZERO;
      if (h.BLANK !== undefined) item.fill = [h.BLANK];
    };
    if (kind === 'BINTABLE' || kind === 'TABLE' || kind === 'A3DTABLE') {
      item.columns = fitsColumns(h, kind === 'TABLE');
      item.count = axes[1];
      item.type = 'table';
      item.heap = begin + (+h.THEAP || axes[0] * axes[1]);
      if (h.ZIMAGE === true) { image(Array.from({ length: +h.ZNAXIS || 0 }, (_, i) => +h['ZNAXIS' + (i + 1)]), IMAGE[h.ZBITPIX]?.[0] || 'float32'); item.packed = item.columns; item.columns = null; }
    } else if (groups) { item.note = 'Random groups, an old layout that is not shown here.'; } else if (axes.length && product(axes)) {
      const type = IMAGE[h.BITPIX];
      if (!type) throw DAMAGED('FITS');
      image(axes, type[0]);
      item.width = type[1];
      item.strides = item.shape.map((_, i) => product(item.shape.slice(i + 1)) * type[1]);
    } else item.note = 'Only a header, without data.';
  }
  if (!items.length) throw DAMAGED('FITS');
  // One value of a column, or a list.
  const cell = (item, c, row) => {
    let o = item.begin + row * item.h.NAXIS1 + c.at;
    if (o + c.bytes > bytes.length) return null;
    if (c.ascii) {
      const text = ascii(bytes, o, c.bytes).trim();
      if (c.letter === 'A') return text;
      return text === '' || text === String(c.none ?? '') ? null : +text.replace('D', 'E') * c.scale + c.zero;
    }
    let { letter, repeat } = c;
    if (letter === 'P' || letter === 'Q') {
      const wide = letter === 'Q', far = wide ? Number(view.getBigInt64(o + 8)) : view.getInt32(o + 4);
      repeat = wide ? Number(view.getBigInt64(o)) : view.getInt32(o);
      letter = c.of;
      o = item.heap + far;
      if (o < 0 || repeat < 0 || o + repeat * (FITS_TYPES[letter]?.[1] || 1) > bytes.length) return null;
    }
    if (letter === 'A') return ascii(bytes, o, repeat).split('\0')[0].trimEnd();
    if (letter === 'X') return Array.from({ length: repeat }, (_, i) => (bytes[o + (i >> 3)] >> (7 - i % 8)) & 1).join('');
    const [type, width] = FITS_TYPES[letter] || [];
    if (!type) return null;
    const get = type === 'bool' ? (o) => bytes[o] === 84 ? true : bytes[o] === 70 ? false : null : getter(view, type), out = [];
    for (let i = 0; i < repeat; i++) {
      let v = get(o + i * width);
      if (letter === 'C' || letter === 'M') v = `${v} ${(i = i, get(o + i * width + width / 2)) < 0 ? '−' : '+'} ${Math.abs(get(o + i * width + width / 2))}i`;
      else if (v !== null && c.none !== undefined && Number(v) === c.none) v = null;
      else if (typeof v === 'bigint' && (c.zero || c.scale !== 1)) v = c.scale === 1 ? v + BigInt(c.zero) : Number(v) * c.scale + c.zero;
      else if (typeof v === 'number') v = v * c.scale + c.zero;
      out.push(v);
    }
    return c.repeat === 1 && !c.of ? out[0] : out;
  };
  const unpack = async (item) => {
    const h = item.h, find = (name) => item.packed.find(c => c.name === name), data = find('COMPRESSED_DATA'), gz = find('GZIP_COMPRESSED_DATA'), plain = find('UNCOMPRESSED_DATA');
    const how = h.ZCMPTYPE, dims = item.shape.slice().reverse(), total = product(dims);
    if (!['RICE_1', 'RICE_ONE', 'GZIP_1', 'GZIP_2'].includes(how)) throw new Error(`This picture is packed with ${how}, which cannot be read here.`);
    if (total > 2e8) throw new Error('This picture is too large to unpack here.');
    const tile = dims.map((d, i) => +h['ZTILE' + (i + 1)] || (i ? 1 : d)), grid = dims.map((d, i) => Math.ceil(d / tile[i]));
    const option = (name, or) => { for (let i = 1; h['ZNAME' + i]; i++) if (h['ZNAME' + i] === name) return +h['ZVAL' + i]; return or; };
    const floats = h.ZBITPIX < 0, scaleOf = find('ZSCALE'), zeroOf = find('ZZERO'), blankOf = find('ZBLANK'), dither = /^SUBTRACTIVE_DITHER_/.test(h.ZQUANTIZ || '') ? +h.ZQUANTIZ.at(-1) : 0;
    const out = floats ? new Float64Array(total) : new Float64Array(total), all = product(grid);
    for (let t = 0; t < all; t++) {
      let rest = t;
      const where = grid.map(g => { const i = rest % g; rest = Math.floor(rest / g); return i; }), from = where.map((w, i) => w * tile[i]), size = dims.map((d, i) => Math.min(tile[i], d - from[i])), count = product(size);
      let raw = data && cell(item, data, t), values;
      const scale = scaleOf ? cell(item, scaleOf, t) : h.ZSCALE, zero = (zeroOf ? cell(item, zeroOf, t) : h.ZZERO) || 0, blank = blankOf ? cell(item, blankOf, t) : h.ZBLANK;
      const numbers = async (packed, type, shuffled) => {
        let b = await unzip(Uint8Array.from(packed));
        // The numbers may be packed wider than the picture has them.
        const width = b.length / count, name = type[0].startsWith('float') && width >= 4 ? 'float' + width * 8 : (width === 1 ? 'uint' : 'int') + width * 8;
        if (![1, 2, 4, 8].includes(width)) throw DAMAGED('FITS');
        if (shuffled) { const s = new Uint8Array(b.length), n = b.length / width; for (let i = 0; i < n; i++) for (let j = 0; j < width; j++) s[i * width + j] = b[j * n + i]; b = s; }
        const get = getter(new DataView(b.buffer), name);
        return Array.from({ length: count }, (_, i) => Number(get(i * width)));
      };
      let done = false;
      if (raw?.length) {
        if (how.startsWith('RICE')) values = unrice(Uint8Array.from(raw, x => x & 255), count, option('BYTEPIX', 4), option('BLOCKSIZE', 32));
        else { const whole = floats && !scale; values = await numbers(raw, whole ? IMAGE[h.ZBITPIX] : floats ? IMAGE[32] : IMAGE[h.ZBITPIX], how === 'GZIP_2'); done = whole; }
      } else if (gz && (raw = cell(item, gz, t))?.length) { values = await numbers(raw, IMAGE[h.ZBITPIX], false); done = true; }
      else if (plain && (raw = cell(item, plain, t))?.length) { values = raw.map(Number); done = true; }
      else values = new Array(count).fill(NaN);
      if (floats && !done && scale) {
        const random = dither && fitsNoise();
        let seed = (t + (+h.ZDITHER0 || 1) - 1) % 10000, next = dither ? Math.floor(random[seed] * 500) : 0;
        values = Array.from(values, v => {
          let r = v === blank || v === -2147483647 ? NaN : dither === 2 && v === -2147483646 ? 0 : dither ? (v - random[next] + .5) * scale + zero : v * scale + zero;
          if (dither && ++next === 10000) { seed = (seed + 1) % 10000; next = Math.floor(random[seed] * 500); }
          return r;
        });
      } else if (!floats && blank !== undefined && blank !== null) values = Array.from(values, v => v === blank ? NaN : v);
      // The tile to its place, a line at a time.
      const lines = count / size[0];
      for (let l = 0; l < lines; l++) {
        let r = l, o = from[0], s = dims[0];
        for (let d = 1; d < dims.length; d++) { o += (from[d] + r % size[d]) * s; r = Math.floor(r / size[d]); s *= dims[d]; }
        for (let i = 0; i < size[0]; i++) out[o + i] = values[l * size[0] + i];
      }
    }
    return out;
  };
  return {
    format: 'FITS', attrs: [], items, cut,
    async slab(item, start, count, step) {
      if (!item.packed) return strided(view, item.begin, item.strides, item.width, getter(view, item.type), start, count, step);
      const all = await (item.unpacked ||= unpack(item)), v = new DataView(all.buffer);
      return strided(v, 0, item.shape.map((_, i) => product(item.shape.slice(i + 1)) * 8), 8, (o) => all[o / 8], start, count, step);
    },
    rows: (item, from, count) => Array.from({ length: Math.max(0, Math.min(count, item.count - from)) }, (_, i) => item.columns.map(c => cell(item, c, from + i))),
  };
}
const FITS_TYPES = { L: ['bool', 1], B: ['uint8', 1], I: ['int16', 2], J: ['int32', 4], K: ['int64', 8], E: ['float32', 4], D: ['float64', 8], C: ['float32', 8], M: ['float64', 16] };
function fitsColumns(h, text) {
  let at = 0;
  return Array.from({ length: +h.TFIELDS || 0 }, (_, i) => {
    const k = i + 1, form = String(h['TFORM' + k] || ''), c = { name: String(h['TTYPE' + k] || `Column ${k}`), units: h['TUNIT' + k], scale: h['TSCAL' + k] ?? 1, zero: h['TZERO' + k] ?? 0, none: h['TNULL' + k] };
    if (text) {
      const m = /^([AIFED])(\d+)/.exec(form) || [0, 'A', 1];
      return { ...c, ascii: true, letter: m[1], bytes: +m[2], at: (h['TBCOL' + k] || 1) - 1, type: { A: 'text', I: 'whole number' }[m[1]] || 'number' };
    }
    const m = /^(\d*)([A-Z])([A-Z])?/.exec(form) || [0, '0', 'A'], repeat = m[1] === '' ? 1 : +m[1], letter = m[2], packed = letter === 'P' || letter === 'Q';
    const bytes = packed ? (letter === 'P' ? 8 : 16) * repeat : letter === 'X' ? Math.ceil(repeat / 8) : repeat * (letter === 'A' ? 1 : FITS_TYPES[letter]?.[1] || 0);
    const kind = (l) => l === 'A' ? 'text' : l === 'X' ? 'bits' : l === 'C' || l === 'M' ? 'complex' : FITS_TYPES[l]?.[0] || l, col = { ...c, letter, repeat, bytes, at, of: packed ? m[3] : undefined, type: packed ? `list of ${kind(m[3])}` : kind(letter) + (repeat > 1 && letter !== 'A' ? ` × ${repeat}` : '') };
    at += bytes;
    return col;
  });
}

// ---- HDF5 and NetCDF-4 ----
const HIDDEN = ['DIMENSION_LIST', 'REFERENCE_LIST', 'CLASS', 'NAME', '_Netcdf4Dimid', '_Netcdf4Coordinates', '_nc3_strict', 'DIMENSION_LABELS'];
function typeName(m) {
  if (m.type === 3) return 'text';
  if (m.type === 6) return 'table';
  if (m.type === 8) return 'enum';
  if (m.type === 9) return m.vlen_type ? `list of ${typeName(m.vlen_type)}` : 'list';
  if (m.type === 10) return `${typeName(m.array_type)} × ${m.array_type.shape?.join(' × ')}`;
  if (m.type === 0) return (m.signed ? 'int' : 'uint') + m.size * 8;
  if (m.type === 1) return 'float' + m.size * 8;
  return { 2: 'time', 4: 'bits', 5: 'opaque', 7: 'reference', 11: 'complex' }[m.type] || 'other';
}
async function openHdf5(bytes) {
  importScripts('../vendor/h5wasm/h5wasm.js');
  const { FS } = await h5wasm.ready;
  FS.writeFile('/data.h5', bytes);
  let file;
  try { file = new h5wasm.File('/data.h5', 'r'); } catch { throw DAMAGED('HDF5'); }
  if (file.file_id !== undefined && file.file_id < 0n) throw DAMAGED('HDF5');
  const attributes = (o) => {
    const out = [];
    let all = {};
    try { all = o.attrs; } catch {}
    for (const [k, a] of Object.entries(all)) if (!HIDDEN.includes(k)) { let v; try { v = a.value; v = ArrayBuffer.isView(v) || Array.isArray(v) ? (v.length === 1 ? v[0] : Array.from(v)) : v; if (v && typeof v === 'object' && !Array.isArray(v)) v = '(reference)'; } catch { v = '(cannot be read)'; } out.push([k, v, a.metadata && typeName(a.metadata)]); }
    return out;
  };
  const items = [];
  let more = false;
  const walk = (group, prefix, depth, above = []) => {
    const keys = group.keys(), here = keys.join('\n');
    // A group that holds itself has no end.
    if (here && above.includes(here)) return;
    for (const key of keys) {
      if (items.length >= 3000 || depth > 12) { more = true; return; }
      const path = prefix + key;
      let o = null;
      // Links may lead back to where they are.
      let link = null;
      try { link = group.get_link(key) || null; } catch {}
      if (link) { items.push({ path, shape: [], dims: [], type: 'link', attrs: [], note: `A link to ${link}` }); continue; }
      try { o = group.get(key); } catch {}
      if (o instanceof h5wasm.Group) { items.push({ path, group: true, attrs: attributes(o) }); walk(o, path + '/', depth + 1, [...above, here]); }
      else if (o instanceof h5wasm.Dataset) {
        const m = o.metadata, item = { path, shape: o.shape || [], type: typeName(m), attrs: attributes(o), o, m };
        let raw = {};
        try { raw = o.attrs; } catch {}
        if (raw.CLASS && String(raw.CLASS.value).startsWith('DIMENSION_SCALE') && /^This is a netCDF dimension but not a netCDF variable/.test(String(raw.NAME?.value))) continue;
        if (o.shape === null) item.note = 'Empty';
        item.dims = item.shape.map((_, i) => { let s = ''; try { s = o.get_attached_scales(i)[0]?.replace(/^\//, '') || o.get_dimension_labels()[i] || ''; } catch {} return s; });
        if (raw.CLASS && item.shape.length === 1 && !item.dims[0]) item.dims = [path];
        if (m.type === 6 && item.shape.length <= 1) { item.columns = m.compound_type.members.map(c => ({ name: c.name, type: typeName(c) })); item.count = item.shape[0] ?? 1; }
        items.push(item);
      } else items.push({ path, shape: [], dims: [], type: o?.type === 'ExternalLink' ? 'link' : 'other', attrs: [], note: o?.filename ? `In another file: ${o.filename}` : o?.target ? `A link to ${o.target}, which is not there` : 'Not data' });
    }
  };
  walk(file, '', 0);
  const slab = (item, start, count, step) => {
    let v;
    try { v = item.shape.length ? item.o.slice(start.map((s, i) => [s, Math.min(item.shape[i], s + (count[i] - 1) * step[i] + 1), step[i]])) : [item.o.value]; } catch (e) { v = undefined; }
    if (v === null || v === undefined) {
      const known = { 32000: 'LZF', 32001: 'Blosc', 32004: 'LZ4', 32008: 'Bitshuffle', 32013: 'ZFP', 32015: 'Zstandard', 307: 'BZip2', 32026: 'Blosc2' }, f = item.o.filters.map(f => known[f.id] || (f.id > 6 ? f.name || f.id : '')).filter(Boolean);
      throw new Error(f.length ? `This data is packed with ${f.join(', ')}, which cannot be read here.` : 'This data is damaged and cannot be read.');
    }
    return v;
  };
  return {
    format: items.some(i => i.attrs?.some(a => a[0] === '_NCProperties')) || attributesRaw(file).some(k => ['_NCProperties', '_nc3_strict'].includes(k)) || items.some(i => i.o && attributesRaw(i.o).some(k => k.startsWith('_Netcdf4'))) ? 'NetCDF-4' : 'HDF5', attrs: attributes(file), items, more, slab,
    rows(item, from, count) {
      if (!item.shape.length) return [item.o.value];
      const n = Math.min(count, item.count - from);
      return n > 0 ? slab(item, [from], [n], [1]) : [];
    },
  };
}
const attributesRaw = (o) => { try { return Object.keys(o.attrs); } catch { return []; } };

// ---- For the page ----
let reader = null;
function show(v, type) {
  if (v === null || v === undefined || (typeof v === 'number' && Number.isNaN(v))) return null;
  if (typeof v === 'number') return Number.isInteger(v) ? String(v) : type === 'float32' || type === 'float16' ? String(parseFloat(v.toPrecision(type === 'float32' ? 7 : 4))) : String(v);
  if (typeof v === 'bigint' || typeof v === 'boolean') return String(v);
  if (typeof v === 'string') return v.replace(/\0+$/, '').slice(0, 2000);
  if (v?.ref_data) return '(reference)';
  if (ArrayBuffer.isView(v) || Array.isArray(v)) { const list = Array.from(v.length > 100 ? v.slice(0, 100) : v, x => show(x, type) ?? '–'); return `[${list.join(', ')}${v.length > 100 ? ', …' : ''}]`; }
  return String(v);
}
const attr = (item, key) => item.attrs.find(a => a[0] === key)?.[1];
function prepare(item) {
  if (item.group || item.ready) return item;
  item.ready = true;
  const number = (v) => (typeof v === 'number' || typeof v === 'bigint' ? Number(v) : undefined);
  item.scale ??= number(attr(item, 'scale_factor'));
  item.offset ??= number(attr(item, 'add_offset'));
  item.fill ??= ['_FillValue', 'missing_value'].flatMap(k => attr(item, k) ?? []).filter(v => typeof v === 'number' || typeof v === 'bigint');
  item.units ??= attr(item, 'units');
  item.unsigned = item.type?.startsWith('int') && /^true$/i.test(attr(item, '_Unsigned') ?? '') ? 2 ** item.type.slice(3) : 0;
  // What NetCDF fills with when the file does not say.
  const usual = { int16: -32767, uint16: 65535, int32: -2147483647, uint32: 4294967295, int64: -9223372036854775806n, uint64: 18446744073709551614n, float32: 9.969209968386869e36, float64: 9.969209968386869e36 }[item.type];
  if (/NetCDF/.test(reader.format) && !item.fill.length && usual !== undefined) item.fill = [usual];
  return item;
}
// Values as the file means them: scaled, and NaN where there is none.
async function numbers(item, start, count, step) {
  const raw = await reader.slab(item, start, count, step), fill = new Set(item.fill), { scale = 1, offset = 0 } = item, out = new Float64Array(raw.length);
  for (let i = 0; i < raw.length; i++) { const none = fill.has(raw[i]); let v = Number(raw[i]); if (item.unsigned && v < 0 && !none) v += item.unsigned; out[i] = none ? NaN : v * scale + offset; }
  return out;
}
async function cells(item, start, count, step) {
  const raw = await reader.slab(item, start, count, step), numeric = /^(int|uint|float)\d+$/.test(item.type), fill = new Set(item.fill), scaled = item.scale !== undefined || item.offset !== undefined;
  // Scaling wide whole numbers would round them, so it is only done when asked for.
  const { scale = 1, offset = 0 } = item, names = item.m?.enum_type?.members && Object.fromEntries(Object.entries(item.m.enum_type.members).map(([k, v]) => [v, k]));
  return Array.from(raw, v => item.unsigned && v < 0 && !fill.has(v) ? show(parseFloat(((Number(v) + item.unsigned) * scale + offset).toPrecision(10))) : names ? names[v] ?? show(v) : !numeric ? show(v, item.type) : fill.has(v) ? null : show(!scaled ? v : scale === 1 && typeof v === 'bigint' ? v + BigInt(offset) : parseFloat((Number(v) * scale + offset).toPrecision(10)), item.type));
}
const isNumeric = (item) => !!item && !item.group && /^(int|uint|float)\d+$/.test(item.type);
// The values along a dimension, if the file has them.
async function axis(item, dim, start, count, step) {
  const name = item.dims?.[dim];
  if (item.h) { // FITS: from its header
    const k = item.shape.length - dim, h = item.h, [value, pixel, by] = [h['CRVAL' + k], h['CRPIX' + k], h['CDELT' + k]];
    return value !== undefined && by && !/TAN|SIN|ARC|ZEA|AIT/.test(h['CTYPE' + k] || '') ? { name, units: h['CUNIT' + k], values: Array.from({ length: count }, (_, i) => (start + i * step + 1 - (pixel ?? 0)) * by + value) } : null;
  }
  if (!name) return null;
  const folder = item.path.includes('/') ? item.path.slice(0, item.path.lastIndexOf('/') + 1) : '';
  const other = reader.items.find(i => i.path === folder + name && !i.group) || reader.items.find(i => i.path === name && !i.group);
  if (!other || other === item || other.shape.length !== 1 || other.shape[0] !== item.shape[dim] || !isNumeric(other)) return null;
  prepare(other);
  try { return { name, units: other.units, calendar: attr(other, 'calendar'), values: Array.from(await numbers(other, [start], [count], [step])) }; } catch { return null; }
}
// The lowest and highest value, without the few that are far off.
function range(values) {
  const some = [], by = Math.max(1, Math.floor(values.length / 50000));
  let min = Infinity, max = -Infinity;
  for (let i = 0; i < values.length; i++) { const v = values[i]; if (Number.isFinite(v)) { if (v < min) min = v; if (v > max) max = v; if (i % by === 0) some.push(v); } }
  some.sort((a, b) => a - b);
  const low = some[Math.floor(some.length * .005)] ?? min, high = some[Math.ceil(some.length * .995) - 1] ?? max;
  return low < high ? { min, max, low, high } : { min, max, low: min, high: max };
}

const work = {
  async open({ bytes }) {
    const b = new Uint8Array(bytes), start = ascii(b, 0, 2000);
    let hdf = false;
    for (let o = 0; o + 8 <= b.length && !hdf; o = o ? o * 2 : 512) hdf = ascii(b, o, 8) === '\x89HDF\r\n\x1a\n';
    if (/^CDF[\x01\x02\x05]/.test(start)) reader = openNetcdf(b);
    else if (hdf) reader = await openHdf5(b);
    else if (start.startsWith('SIMPLE  =')) reader = openFits(b);
    else if (/^\s*(\/\/[^\n]*\n\s*)*netcdf\s/.test(start)) reader = openCdl(decoder.decode(b));
    else throw new Error('damaged');
    const { format, attrs, items, cut, more } = reader, text = (list) => list.map(([k, v]) => [k, show(v, 'float64') ?? '']);
    items.forEach(prepare);
    return {
      format, cut, more, attrs: text(attrs),
      items: items.map(i => ({
        path: i.path, group: !!i.group, shape: i.shape, dims: i.dims, type: i.type, units: i.units && show(i.units), note: i.note, attrs: text(i.attrs), columns: i.columns?.map(c => ({ name: c.name, type: c.type, units: c.units })), count: i.count, numeric: isNumeric(i),
        up: i.up, gray: i.gray, title: show(attr(i, 'long_name') ?? attr(i, 'standard_name') ?? '') || '', color: i.type === 'uint8' && i.shape?.length === 3 && [3, 4].includes(i.shape[2]) && !i.h,
      })),
    };
  },
  // Rows of a table, or a part of an array: its last two dimensions.
  async values({ index, fixed, from, count, columns }) {
    const item = reader.items[index], n = item.shape.length;
    if (item.columns) {
      const rows = await reader.rows(item, from, count);
      return { rows: rows.map(r => Array.from(r, (v, i) => show(v, item.columns[i].type.split(' ')[0]))), total: item.count };
    }
    if (!n) return { rows: [await cells(item, [], [], [])], total: 1 };
    if (n === 1) {
      const c = Math.min(count, item.shape[0] - from), along = await axis(item, 0, from, c, 1), list = c > 0 ? await cells(item, [from], [c], [1]) : [];
      return { rows: list.map((v, i) => along ? [show(along.values[i], 'float32'), v] : [v]), total: item.shape[0], along: along && { name: along.name, units: along.units, calendar: along.calendar } };
    }
    const c = Math.min(count, item.shape[n - 2] - from), w = Math.min(columns, item.shape[n - 1]);
    if (c <= 0 || !w) return { rows: [], total: item.shape[n - 2] };
    const list = await cells(item, [...fixed, from, 0], [...fixed.map(() => 1), c, w], new Array(n).fill(1));
    return { rows: Array.from({ length: c }, (_, i) => list.slice(i * w, i * w + w)), total: item.shape[n - 2], shown: w };
  },
  // One picture, with at most `most` points each way.
  async picture({ index, fixed, most }) {
    const item = reader.items[index], n = item.shape.length, color = item.type === 'uint8' && n === 3 && [3, 4].includes(item.shape[2]) && !item.h;
    const [r, c] = color ? [0, 1] : [n - 2, n - 1], [h, w] = [item.shape[r], item.shape[c]], by = [Math.ceil(h / most), Math.ceil(w / most)], size = [Math.ceil(h / by[0]), Math.ceil(w / by[1])];
    const channels = color ? item.shape[2] : 1;
    const values = color ? Float64Array.from(await reader.slab(item, [0, 0, 0], [...size, channels], [...by, 1])) : await numbers(item, [...fixed, 0, 0], [...fixed.map(() => 1), ...size], [...fixed.map(() => 1), ...by]);
    const [y, x] = await Promise.all([axis(item, r, 0, size[0], by[0]), axis(item, c, 0, size[1], by[1])]);
    return { values, width: size[1], height: size[0], by, channels, ...range(values), x, y };
  },
  async line({ index, most }) {
    const item = reader.items[index], n = item.shape[0], by = Math.ceil(n / most), count = Math.ceil(n / by);
    const values = await numbers(item, [0], [count], [by]);
    return { values, by, ...range(values), x: await axis(item, 0, 0, count, by) };
  },
  // What the places of a dimension are called, for the sliders.
  axis: async ({ index, dim }) => { const item = reader.items[index]; return item.shape[dim] <= 100000 ? axis(item, dim, 0, item.shape[dim], 1) : null; },
};
onmessage = async ({ data }) => {
  try { postMessage({ id: data.id, result: await work[data.op](data) }); } catch (e) { postMessage({ id: data.id, error: /^This /.test(e?.message) ? e.message : e instanceof RangeError ? 'This file is damaged or incomplete.' : String(e?.message || e) }); }
};
