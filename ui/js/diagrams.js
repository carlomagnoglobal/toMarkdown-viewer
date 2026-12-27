// ---- Diagrams, maps and 3D models ----
// The backend turns diagram code blocks and files into
// <pre class="diagram" data-diagram="kind">source</pre>. Here each becomes a
// figure with its own tools. The libraries load when a diagram first needs them.
const DIAGRAMS = {
  mermaid: 'Mermaid', plantuml: 'PlantUML', dot: 'Graphviz', d2: 'D2', excalidraw: 'Excalidraw', geojson: 'Map', topojson: 'Map', gpx: 'Map', kml: 'Map', gml: 'Map', wkt: 'Map', stl: '3D model', model: '3D model', dxf: 'CAD drawing', abc: 'Sheet music', musicxml: 'Sheet music',
};
// As in src/diagrams.rs.
const DIAGRAM_LANGUAGES = { mermaid: 'mermaid', mmd: 'mermaid', plantuml: 'plantuml', puml: 'plantuml', uml: 'plantuml', dot: 'dot', graphviz: 'dot', gv: 'dot', d2: 'd2', excalidraw: 'excalidraw', geojson: 'geojson', topojson: 'topojson', stl: 'stl', abc: 'abc', musicxml: 'musicxml' };
const DIAGRAM_TEMPLATES = [
  ['Flowchart', 'mermaid', 'flowchart TD\n    A[Start] --> B{Is it ready?}\n    B -->|Yes| C[Publish]\n    B -->|No| D[Fix it]\n    D --> B'],
  ['Sequence', 'mermaid', 'sequenceDiagram\n    actor User\n    User->>App: Open a note\n    App-->>User: Show it'],
  ['Class diagram', 'mermaid', 'classDiagram\n    Animal <|-- Dog\n    Animal : +String name\n    Dog : +bark()'],
  ['States', 'mermaid', 'stateDiagram-v2\n    [*] --> Draft\n    Draft --> Published : review\n    Published --> [*]'],
  ['Database (ER)', 'mermaid', 'erDiagram\n    CUSTOMER ||--o{ ORDER : places\n    ORDER ||--|{ ITEM : contains'],
  ['Gantt plan', 'mermaid', 'gantt\n    dateFormat YYYY-MM-DD\n    section Work\n    Design :a, 2026-01-01, 7d\n    Build :after a, 14d'],
  ['Mind map', 'mermaid', 'mindmap\n  root((Idea))\n    First\n    Second\n      Detail'],
  ['Timeline', 'mermaid', 'timeline\n    title Project\n    2025 : Start\n    2026 : First version'],
  ['Pie chart', 'mermaid', 'pie title Files\n    "Notes" : 60\n    "Pictures" : 40'],
  ['PlantUML', 'plantuml', '@startuml\nactor User\nUser -> App : Open a note\nApp --> User : Show it\n@enduml'],
  ['Graphviz (DOT)', 'dot', 'digraph {\n    rankdir=LR\n    A -> B -> C\n    A -> C [label="direct"]\n}'],
  ['D2', 'd2', 'user: User {shape: person}\napp: App\nuser -> app: opens a note'],
  ['Map (GeoJSON)', 'geojson', '{\n  "type": "Feature",\n  "properties": { "name": "Rome" },\n  "geometry": { "type": "Point", "coordinates": [12.49, 41.89] }\n}'],
  ['Sheet music (ABC)', 'abc', 'X: 1\nT: Scale\nM: 4/4\nL: 1/4\nK: C\nC D E F | G A B c |]'],
];

// ---- Libraries ----
const loadedLibs = new Map();
function lib(name, load) {
  if (!loadedLibs.has(name)) loadedLibs.set(name, load().catch(e => { loadedLibs.delete(name); throw e; }));
  return loadedLibs.get(name);
}
const vendorUrl = (path) => new URL('vendor/' + path, document.baseURI).href;
const loadScript = (path) => new Promise((ok, fail) => {
  const s = document.createElement('script');
  s.src = vendorUrl(path);
  s.onload = () => ok();
  s.onerror = () => { s.remove(); fail(new Error(`${path} could not be loaded`)); };
  document.head.append(s);
});
const loadViz = () => lib('viz', async () => { await loadScript('viz/viz-global.js'); return Viz.instance(); });
const loadPlantUml = () => lib('plantuml', async () => {
  await loadViz();
  window.PLANTUML_VIZ = Viz;
  window.PLANTUML_STDLIB_BASE = vendorUrl('plantuml/');
  // "!include file.puml": from the folder of the document, inside its vault.
  window.PLANTUML_FILE_LOADER = (path, from, ok, fail) => {
    const folder = (p) => p.replace(/[^/]*$/, '');
    const id = decodeURIComponent(new URL(path.replace(/\\/g, '/').split('/').map(encodeURIComponent).join('/'), 'file://' + encodeURI(folder(from ?? currentFile ?? '/'))).pathname);
    const root = currentFolder ? currentFolder.replace(/\/*$/, '/') : folder(currentFile || '/');
    if (!id.startsWith(root)) return fail('outside the vault: ' + path);
    invoke('read_text_file', { path: id }).then(text => ok(id, text), e => fail(String(e)));
  };
  return import(vendorUrl('plantuml/plantuml.js'));
});
const loadD2 = () => lib('d2', async () => { const { D2 } = await import(vendorUrl('d2/d2.js')); return new D2(); });
const loadExcalidraw = () => lib('excalidraw', async () => {
  window.EXCALIDRAW_ASSET_PATH = vendorUrl('excalidraw/');
  return import(vendorUrl('excalidraw/excalidraw.js'));
});
const loadTopojson = () => lib('topojson', () => import(vendorUrl('maps/topojson.js')));
const loadWorld = () => lib('world', async () => {
  const [{ feature }, world] = await Promise.all([loadTopojson(), fetch(vendorUrl('maps/countries-50m.json')).then(r => r.json())]);
  return feature(world, world.objects.countries).features.flatMap(f => polygonsOf(f.geometry)).flat().flatMap(ring => {
    let points = ring.map(mercator);
    // Islands across the 180° line: whole, at both edges of the map.
    const joined = [];
    for (const [x, y] of points) { const last = joined.at(-1)?.[0] ?? x; joined.push([x + Math.round(last - x), y]); }
    const crosses = joined.some(([x], i) => x !== points[i][0]) && Math.abs(joined[0][0] - joined.at(-1)[0]) < .5;
    return (crosses ? [joined, joined.map(([x, y]) => [x + (joined.some(p => p[0] > 1) ? -1 : 1), y])] : [points]).map(points => {
      const xs = points.map(p => p[0]), ys = points.map(p => p[1]);
      return { points, box: [Math.min(...xs), Math.min(...ys), Math.max(...xs), Math.max(...ys)] };
    });
  });
});

const loadAbc = () => lib('abcjs', () => loadScript('abcjs/abcjs-basic-min.js'));
const loadScores = () => lib('osmd', () => loadScript('osmd/opensheetmusicdisplay.min.js'));
// Music is measured in the page while it is drawn.
async function onStage(work) {
  const stage = document.createElement('div');
  stage.style.cssText = 'position:fixed;left:-99999px;top:0;width:820px;visibility:hidden';
  document.body.append(stage);
  try { return await work(stage); } finally { stage.remove(); }
}

// ---- Colors ----
function rgbOf(color) {
  const hex = /^#([\da-f]{3,8})$/i.exec(color.trim())?.[1];
  if (hex) return (hex.length < 6 ? [...hex].slice(0, 3).map(c => c + c) : [hex.slice(0, 2), hex.slice(2, 4), hex.slice(4, 6)]).map(c => parseInt(c, 16));
  const parts = /^rgba?\(([^)]+)\)/.exec(color)?.[1].split(/[\s,/]+/).map(Number);
  return parts && !(parts[3] < 0.5) ? parts.slice(0, 3) : null;
}
const hexOf = (rgb) => '#' + rgb.map(c => Math.round(c).toString(16).padStart(2, '0')).join('');
// The colors of the current theme, for diagrams that do not set their own.
function themeColors() {
  const css = getComputedStyle(document.documentElement);
  const get = (name, or) => rgbOf(css.getPropertyValue(name)) || rgbOf(or);
  const mix = (a, b, part) => hexOf(a.map((c, i) => c * part + b[i] * (1 - part)));
  const bg = get('--bg', '#ffffff'), fg = get('--fg', '#1f2328'), accent = get('--accent', '#0969da'), muted = get('--muted', '#59636e'), warm = get('--warning', '#d29922'), green = get('--success', '#1a7f37');
  return {
    dark: luminance(bg) < 0.2, bg: hexOf(bg), fg: hexOf(fg), accent: hexOf(accent), muted: hexOf(muted),
    fill: mix(accent, bg, .13), line: mix(accent, bg, .65), soft: mix(accent, bg, .06), edge: mix(fg, bg, .55), grid: mix(fg, bg, .15), land: mix(fg, bg, .1), note: mix(warm, bg, .2), noteLine: mix(warm, bg, .6), second: mix(green, bg, .15), third: mix(warm, bg, .13), green: mix(green, bg, .6), warm: mix(warm, bg, .6),
  };
}
function luminance(rgb) {
  const [r, g, b] = rgb.map(c => (c /= 255) <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4);
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}
const contrast = (a, b) => { const [x, y] = [luminance(a), luminance(b)].sort((m, n) => n - m); return (x + 0.05) / (y + 0.05); };
// Authors often color a shape for light pages only: keep its text readable.
function fixContrast(svg) {
  const stage = document.createElement('div');
  stage.style.cssText = 'position:fixed;left:-99999px;top:0;visibility:hidden';
  stage.append(svg);
  document.body.append(stage);
  // Shapes may be inside groups and links of the node.
  const parts = (el) => [...el.children].flatMap(c => c.matches('g, a') && !c.matches('.label, .nodes, .node') ? parts(c) : [c]);
  for (const node of svg.querySelectorAll('.node, .cluster, .actor, g.state')) {
    const shape = parts(node).find(c => c.matches('rect, polygon, circle, ellipse, path') && rgbOf(getComputedStyle(c).fill) && +getComputedStyle(c).fillOpacity > 0.5);
    if (!shape) continue;
    const fill = rgbOf(getComputedStyle(shape).fill);
    for (const label of node.querySelectorAll('text, tspan, .nodeLabel, .nodeLabel *, .cluster-label span')) {
      const html = !(label instanceof SVGElement), color = rgbOf(getComputedStyle(label)[html ? 'color' : 'fill']);
      if (color && contrast(color, fill) < 3) label.style.setProperty(html ? 'color' : 'fill', luminance(fill) > 0.3 ? '#1f2328' : '#ffffff', 'important');
    }
  }
  stage.remove();
}

// ---- Drawing: source → SVG text ----
const DRAW = {
  dxf: (source, c) => drawDxf(source, c),
  async mermaid(source, c, id, forPicture) {
    await lib('mermaid', () => loadScript('mermaid.min.js'));
    mermaid.initialize({
      startOnLoad: false, suppressErrorRendering: true, securityLevel: 'strict', theme: 'base', darkMode: c.dark,
      // Browsers do not copy HTML labels into PNG files.
      ...(forPicture ? { htmlLabels: false, flowchart: { htmlLabels: false }, class: { htmlLabels: false } } : {}),
      gantt: { useWidth: 820 }, // else it takes the width of the page it is drawn in
      themeVariables: {
        pie1: c.line, pie2: c.green, pie3: c.warm, pieStrokeColor: c.bg, pieOuterStrokeColor: c.bg, pieStrokeWidth: '1.5px', pieOuterStrokeWidth: '0px', pieOpacity: '1', pieSectionTextColor: c.fg,
        darkMode: c.dark, background: c.bg, fontFamily: 'system-ui, -apple-system, "Segoe UI", Roboto, sans-serif', fontSize: '14px',
        primaryColor: c.fill, primaryBorderColor: c.line, primaryTextColor: c.fg, secondaryColor: c.second, secondaryTextColor: c.fg, tertiaryColor: c.third, tertiaryTextColor: c.fg,
        lineColor: c.edge, textColor: c.fg, titleColor: c.fg, edgeLabelBackground: c.bg, clusterBkg: c.soft, clusterBorder: c.grid,
        noteBkgColor: c.note, noteBorderColor: c.noteLine, noteTextColor: c.fg, activationBkgColor: c.fill, activationBorderColor: c.line, labelBoxBkgColor: c.soft, labelBoxBorderColor: c.line,
      },
    });
    await mermaid.parse(source);
    return (await mermaid.render(id, source)).svg;
  },
  async plantuml(source, c) {
    const engine = await loadPlantUml();
    // The copy of the C4 library on the web is the one bundled here.
    let text = source.replace(/^(\s*!include(?:url)?\s+)https?:\/\/\S*\/(C4_\w+)\.puml/gmi, (_, include, name) => `!include <C4/${name}>`);
    const bare = !/^\s*@start/m.test(text), clear = bare || /^\s*@startuml/m.test(text);
    if (bare) text = `@startuml\n${text}\n@enduml`;
    // The page shows through, unless the diagram has its own background.
    if (clear) text = text.replace(/^(\s*@startuml.*)$/m, '$1\nskinparam backgroundColor transparent');
    const svg = await new Promise((ok, fail) => engine.renderToString(text.split(/\r?\n/), ok, e => fail(new Error(e)), { dark: c.dark }));
    const words = [...new DOMParser().parseFromString(svg, 'text/html').querySelectorAll('text')].map(t => t.textContent.trim());
    const at = words.findIndex(w => /^\[From .*\(line \d+\)/.test(w));
    if (at >= 0) throw new Error(`${words.slice(at + 1).findLast(w => /error|cannot|unknown|assumed|expected/i.test(w)) || 'Syntax error'} (line ${Math.max(1, +/line (\d+)/.exec(words[at])[1] - bare - clear)})`);
    return svg;
  },
  async dot(source, c) {
    const viz = await loadViz();
    let r;
    try { r = viz.render(source, {
      format: 'svg', // the engine is dot, unless the source has "layout=…"
      graphAttributes: { bgcolor: 'transparent', fontcolor: c.fg, color: c.edge, fontname: 'Helvetica' },
      nodeAttributes: { color: c.line, fontcolor: c.fg, fontname: 'Helvetica' }, edgeAttributes: { color: c.edge, fontcolor: c.fg, fontname: 'Helvetica' },
    }); } catch (e) { loadedLibs.delete('viz'); throw e; } // it does not recover from a crash
    if (r.status !== 'success') throw new Error(r.errors.map(e => e.message).join('\n') || 'It could not be drawn');
    return r.output;
  },
  async d2(source, c) {
    const engine = await loadD2();
    try {
      return await engine.renderSVG(source, { themeID: c.dark ? 200 : 0, pad: 12 });
    } catch (e) {
      let list = null;
      try { list = JSON.parse(e.message); } catch {}
      throw new Error(Array.isArray(list) ? list.map(m => m.errmsg.replace(/^index:(\d+):\d+: (.*)$/s, '$2 (line $1)')).join('\n') : e.message);
    }
  },
  async excalidraw(source, c) {
    const { exportToSvg, restore } = await loadExcalidraw();
    const drawing = await excalidrawData(source);
    if (!Array.isArray(drawing.elements)) throw new Error('This is not an Excalidraw drawing');
    const elements = restore({ elements: drawing.elements, appState: {}, files: {} }, null, null).elements.filter(e => !e.isDeleted);
    if (!elements.length) throw new Error('This drawing is empty');
    const svg = await exportToSvg({ elements, files: drawing.files || {}, exportPadding: 12, appState: { exportBackground: false, exportWithDarkMode: c.dark, viewBackgroundColor: drawing.appState?.viewBackgroundColor || '#ffffff' } });
    return new XMLSerializer().serializeToString(svg);
  },
  async abc(source, c) {
    // Else words would be read as notes.
    if (!/^\s*[A-Za-z]:/m.test(source)) throw new Error('This is not music in ABC notation: it has no fields such as "K: C"');
    await loadAbc();
    return onStage((stage) => {
      const NS = 'http://www.w3.org/2000/svg', all = document.createElementNS(NS, 'svg');
      const boxes = new ABCJS.TuneBook(source).tunes.map(() => stage.appendChild(document.createElement('div')));
      const tunes = ABCJS.renderAbc(boxes, source, { staffwidth: 740, foregroundColor: c.fg, add_classes: true });
      if (!tunes.some(t => t.lines.some(l => l.staff?.some(s => s.voices?.some(v => v.some(e => e.el_type === 'note')))))) throw new Error('There is no music in it');
      // One picture with every tune of the file, below each other.
      let y = 0, width = 0;
      for (const svg of stage.querySelectorAll('svg')) {
        const w = parseFloat(svg.getAttribute('width')), h = parseFloat(svg.getAttribute('height'));
        svg.setAttribute('y', y);
        svg.querySelectorAll('style').forEach(s => s.remove()); // for dragging notes
        svg.style.cssText = '';
        all.append(svg);
        y += h;
        width = Math.max(width, w);
      }
      all.setAttribute('viewBox', `0 0 ${width} ${y}`);
      return new XMLSerializer().serializeToString(all);
    });
  },
  async musicxml(source, c) {
    await loadScores();
    return onStage(async (stage) => {
      const score = new opensheetmusicdisplay.OpenSheetMusicDisplay(stage, { backend: 'svg', autoResize: false, drawTitle: /<(work-title|movement-title|credit-words)\b[^>]*>\s*[^<\s]/.test(source), defaultColorMusic: c.fg, defaultColorLabel: c.fg, defaultColorTitle: c.fg });
      try { await score.load(source); } catch (e) { throw new Error('This is not a MusicXML score, or it is damaged: ' + (e?.message || e)); }
      score.render();
      return new XMLSerializer().serializeToString(stage.querySelector('svg'));
    });
  },
  gpx: async (source, c) => drawMap(await readTracks(source, 'gpx'), c),
  kml: async (source, c) => drawMap(await readTracks(source, 'kml'), c),
  gml: async (source, c) => drawMap(readGml(source), c),
  wkt: async (source, c) => drawMap(readWkt(source), c),
  geojson: async (source, c) => drawMap(featuresOf(JSON.parse(source)), c),
  async topojson(source, c) {
    const topology = JSON.parse(source), { feature } = await loadTopojson();
    if (topology.type !== 'Topology') return drawMap(featuresOf(topology), c);
    return drawMap(Object.values(topology.objects || {}).flatMap(o => featuresOf(feature(topology, o))), c);
  },
};
// A drawing's JSON; Obsidian keeps it in a note, often compressed.
async function excalidrawData(source) {
  const packed = /```compressed-json\s*\n([\s\S]*?)\n```/.exec(source)?.[1];
  if (packed) {
    await lib('lz-string', () => loadScript('lz-string/lz-string.min.js'));
    return JSON.parse(LZString.decompressFromBase64(packed.replace(/\s+/g, '')) || 'null') || {};
  }
  return JSON.parse(/```json\s*\n([\s\S]*?)\n```/.exec(source)?.[1] ?? source) || {};
}

// ---- Maps ----
const mercator = ([lon, lat]) => {
  const s = Math.sin(Math.max(-85, Math.min(85, lat)) * Math.PI / 180);
  return [(lon + 180) / 360, 0.5 - Math.log((1 + s) / (1 - s)) / (4 * Math.PI)];
};
const latitudeAt = (y) => Math.atan(Math.sinh(Math.PI * (1 - 2 * y))) * 180 / Math.PI;
const polygonsOf = (g) => !g ? [] : g.type === 'Polygon' ? [g.coordinates] : g.type === 'MultiPolygon' ? g.coordinates : [];
function featuresOf(json) {
  if (!json || typeof json !== 'object') return [];
  if (json.type === 'FeatureCollection') return (json.features || []).flatMap(featuresOf);
  if (json.type === 'GeometryCollection') return (json.geometries || []).flatMap(featuresOf);
  if (json.type === 'Feature') return featuresOf(json.geometry).map(f => ({ ...f, properties: json.properties || {} }));
  return json.coordinates ? [{ geometry: json, properties: {} }] : [];
}
async function drawMap(features, c) {
  // `system`: not degrees, so without the world and its lines.
  const flat = features.system, project = flat ? ([x, y]) => [x, -y] : mercator;
  const parts = features.map(({ geometry: { type, coordinates: at }, properties }) => ({
    properties,
    points: (type === 'Point' ? [at] : type === 'MultiPoint' ? at : []).map(project),
    lines: (type === 'LineString' ? [at] : type === 'MultiLineString' ? at : []).map(l => l.map(project)),
    areas: polygonsOf({ type, coordinates: at }).map(rings => rings.map(r => r.map(project))),
  }));
  let [x0, y0, x1, y1] = [Infinity, Infinity, -Infinity, -Infinity];
  for (const p of parts) for (const [x, y] of [...p.points, ...p.lines.flat(), ...p.areas.flat(2)]) { x0 = Math.min(x0, x); x1 = Math.max(x1, x); y0 = Math.min(y0, y); y1 = Math.max(y1, y); }
  if (!Number.isFinite(x0 + y0 + x1 + y1)) throw new Error('There are no places in this map');
  const W = 800, H = 440, least = flat ? (x1 - x0 + y1 - y0) / 1000 || 1 : x1 - x0 + y1 - y0 < 1e-9 ? 0.05 : 0.00002; // around one place: its country
  const scale = Math.min((W - 90) / Math.max(x1 - x0, least), (H - 90) / Math.max(y1 - y0, least * H / W));
  const left = (x0 + x1) / 2 - W / 2 / scale, top = (y0 + y1) / 2 - H / 2 / scale;
  const X = (x) => +((x - left) * scale).toFixed(1), Y = (y) => +((y - top) * scale).toFixed(1);
  const path = (rings, close) => rings.map(r => {
    let d = '', last = '';
    for (const [x, y] of r) { const p = X(x) + ' ' + Y(y); if (p !== last) d += (d ? 'L' : 'M') + p; last = p; }
    return d + (close ? 'Z' : '');
  }).join('');
  const NS = 'http://www.w3.org/2000/svg';
  const add = (to, tag, attrs, text) => { const e = document.createElementNS(NS, tag); for (const k in attrs) if (attrs[k] != null) e.setAttribute(k, attrs[k]); if (text != null) e.textContent = text; to.append(e); return e; };
  const svg = add(document.createDocumentFragment(), 'svg', { viewBox: `0 0 ${W} ${H}`, 'font-family': 'system-ui, sans-serif', 'font-size': 11 });
  add(svg, 'rect', { width: W, height: H, rx: 6, fill: c.soft });
  if (flat) {
    const wide = W / scale, step = [1, 2, 5, 10].map(n => n * 10 ** Math.floor(Math.log10(wide / 5))).find(n => wide / n <= 7), name = (v) => String(+v.toPrecision(10));
    for (let v = Math.ceil(left / step) * step; v <= left + wide; v += step) { const x = X(v); add(svg, 'path', { d: `M${x} 0V${H}`, stroke: c.edge, 'stroke-width': .3, 'stroke-dasharray': '2 3' }); if (x > 20 && x < W - 60) add(svg, 'text', { x: x + 3, y: H - 6, fill: c.muted }, name(v)); }
    for (let v = Math.ceil(top / step) * step; v <= top + H / scale; v += step) { const y = Y(v); add(svg, 'path', { d: `M0 ${y}H${W}`, stroke: c.edge, 'stroke-width': .3, 'stroke-dasharray': '2 3' }); if (y > 24 && y < H - 24) add(svg, 'text', { x: 5, y: y - 3, fill: c.muted }, name(-v)); }
    add(svg, 'text', { x: W - 10, y: 16, 'text-anchor': 'end', fill: c.muted }, flat);
  }
  const near = flat ? [] : (await loadWorld()).filter(({ box: b }) => b[2] > left && b[0] < left + W / scale && b[3] > top && b[1] < top + H / scale);
  add(svg, 'path', { d: path(near.map(r => r.points), true), fill: c.land, stroke: c.edge, 'stroke-width': .5, 'fill-rule': 'evenodd' });
  // Lines of longitude and latitude, about five each way.
  const span = flat ? Infinity : W / scale * 360, step = [60, 30, 20, 10, 5, 2, 1, .5, .2, .1, .05, .02, .01, .005, .002, .001, .0005].find(s => span / s >= 4) || .0002, digits = Math.max(0, -Math.floor(Math.log10(step)));
  if (!flat) for (let lon = Math.ceil((left * 360 - 180) / step) * step; lon <= (left + W / scale) * 360 - 180; lon += step) {
    const x = X((lon + 180) / 360);
    add(svg, 'path', { d: `M${x} 0V${H}`, stroke: c.edge, 'stroke-width': .3, 'stroke-dasharray': '2 3' });
    if (x > 20 && x < W - 60) add(svg, 'text', { x: x + 3, y: H - 6, fill: c.muted }, Math.abs(lon).toFixed(digits) + '°' + (lon < -1e-9 ? 'W' : lon > 1e-9 ? 'E' : ''));
  }
  if (!flat) for (let lat = Math.ceil(latitudeAt(Math.min(1, top + H / scale)) / step) * step; lat <= latitudeAt(Math.max(0, top)); lat += step) {
    const y = Y(mercator([0, lat])[1]);
    add(svg, 'path', { d: `M0 ${y}H${W}`, stroke: c.edge, 'stroke-width': .3, 'stroke-dasharray': '2 3' });
    if (y > 14 && y < H - 24) add(svg, 'text', { x: 5, y: y - 3, fill: c.muted }, Math.abs(lat).toFixed(digits) + '°' + (lat < -1e-9 ? 'S' : lat > 1e-9 ? 'N' : ''));
  }
  const color = (value, or) => typeof value === 'string' && /^(#[\da-f]{3,8}|[a-z]+)$/i.test(value) ? value : or;
  const number = (value, or) => Number.isFinite(+value) && value !== null && value !== '' ? +value : or;
  const named = parts.length <= 40;
  // Areas first, places on top. The colors are GitHub's: stroke, fill, marker-color.
  for (const p of [...parts].sort((a, b) => (a.points.length > 0) - (b.points.length > 0) || b.areas.length - a.areas.length)) {
    const o = p.properties, g = add(svg, 'g', { class: 'place' }), name = o.name ?? o.title ?? o.NAME;
    const about = Object.entries(o).filter(([k, v]) => v != null && !/^(stroke|fill|marker)(-|$)/.test(k)).slice(0, 12).map(([k, v]) => `${k}: ${typeof v === 'object' ? JSON.stringify(v) : v}`).join('\n');
    if (about) add(g, 'title', {}, about);
    const line = { stroke: color(o.stroke, c.accent), 'stroke-width': number(o['stroke-width'], 2), 'stroke-opacity': number(o['stroke-opacity'], 1), 'stroke-linejoin': 'round' };
    if (p.areas.length) add(g, 'path', { d: path(p.areas.flat(), true), 'fill-rule': 'evenodd', fill: color(o.fill, c.accent), 'fill-opacity': number(o['fill-opacity'], .25), ...line });
    if (p.lines.length) add(g, 'path', { d: path(p.lines, false), fill: 'none', 'stroke-linecap': 'round', ...line });
    for (const [x, y] of p.points) add(g, 'path', { d: `M${X(x)} ${Y(y)}c-3-7-8-9-8-15a8 8 0 0 1 16 0c0 6-5 8-8 15z`, fill: color(o['marker-color'], c.accent), stroke: '#ffffff', 'stroke-width': 1.2 });
    const at = p.points[0] || (p.areas[0] && middleOf(p.areas[0][0]));
    if (named && name != null && at) {
      // A name that would go past the right edge stands left of its pin.
      const text = String(name).slice(0, 40), x = X(at[0]), left = x + 11 + text.length * 7 > W && x > W / 2;
      add(g, 'text', { x: x + (p.points.length ? (left ? -11 : 11) : 0), y: Y(at[1]) - (p.points.length ? 11 : 0), 'text-anchor': p.points.length ? (left ? 'end' : 'start') : 'middle', fill: c.fg, 'font-weight': 600, 'font-size': 12, stroke: c.bg, 'stroke-width': 3, 'paint-order': 'stroke' }, text);
    }
  }
  return new XMLSerializer().serializeToString(svg);
}
const middleOf = (ring) => [0, 1].map(i => (Math.min(...ring.map(p => p[i])) + Math.max(...ring.map(p => p[i]))) / 2);

// ---- Cleaning ----
// Diagrams come from files of others and go into the app's page: no scripts,
// and only links that open something.
function cleanSvg(text) {
  const svg = new DOMParser().parseFromString(text, 'text/html').querySelector('svg');
  if (!svg) throw new Error('It could not be drawn');
  svg.querySelectorAll('script, iframe, frame, object, embed, link, meta, base, form, input, button, textarea, select, video, audio, template, noscript').forEach(e => e.remove());
  for (const el of [svg, ...svg.querySelectorAll('*')]) {
    if (/^(animate|set)/i.test(el.localName) && /href|^on/i.test(el.getAttribute('attributeName') || '')) { el.remove(); continue; }
    for (const { name, value } of [...el.attributes]) {
      const plain = value.replace(/[\s\u0000-\u001f]+/g, '');
      if (/^on/i.test(name) || /^(srcdoc|action|formaction|ping)$/i.test(name)) el.removeAttribute(name);
      else if (/(^|:)(href|src)$/i.test(name)) {
        const fine = el.localName === 'a' ? /^(https?:|mailto:|wikilink:|#)/i.test(plain) : /^#/.test(plain) || (/^(image|img|feImage)$/i.test(el.localName) && /^(https?:|data:image\/)/i.test(plain));
        el.removeAttribute(name);
        if (fine) el.setAttribute('href', value.trim());
        if (fine && el.localName === 'img') el.setAttribute('src', value.trim());
      } else if (name === 'style' && /url\(\s*['"]?\s*(?!#|data:)/i.test(value)) el.removeAttribute(name);
    }
    if (el.localName === 'style') el.textContent = el.textContent.replace(/@import[^;]*;?/gi, '').replace(/url\(\s*(['"]?)\s*(?!#|data:|['"])[^)]*\)/gi, 'none');
  }
  // The same size however the library states it, limited by the page.
  const box = (svg.getAttribute('viewBox') || '').split(/[\s,]+/).map(Number), points = /pt$/.test(svg.getAttribute('width') || '') ? 4 / 3 : 1;
  const w = box.length === 4 && box[2] > 0 ? box[2] * points : parseFloat(svg.getAttribute('width')) || 600, h = box.length === 4 && box[3] > 0 ? box[3] * points : parseFloat(svg.getAttribute('height')) || 400;
  if (box.length !== 4) svg.setAttribute('viewBox', `0 0 ${w} ${h}`);
  svg.setAttribute('width', w);
  svg.setAttribute('height', h);
  svg.removeAttribute('preserveAspectRatio');
  for (const p of ['width', 'height', 'max-width', 'background', 'background-color']) svg.style.removeProperty(p);
  return svg;
}
// A copy whose ids and fonts do not meet those of other diagrams in the page.
let diagramSeq = 0;
function uniqueCopy(svg) {
  const copy = svg.cloneNode(true), prefix = `dg${++diagramSeq}-`, all = [copy, ...copy.querySelectorAll('*')];
  const ids = new Set(all.map(e => e.id).filter(Boolean)), fonts = new Set();
  const refs = (s) => s.replace(/#([\w:.-]+)/g, (m, id) => ids.has(id) ? '#' + prefix + id : m);
  for (const s of copy.querySelectorAll('style')) for (const m of s.textContent.matchAll(/@font-face\s*{[^}]*?font-family:\s*["']?([^;"'}]+)/g)) fonts.add(m[1].trim());
  const families = (s) => { for (const f of fonts) s = s.replaceAll(f, prefix + f); return s; };
  for (const el of all) {
    for (const { name, value } of [...el.attributes]) {
      if (name === 'id') el.id = prefix + value;
      else if (/^aria-(labelledby|describedby)$/.test(name)) el.setAttribute(name, value.split(/\s+/).map(i => ids.has(i) ? prefix + i : i).join(' '));
      else if (value.includes('#') && !(el.localName === 'a' && !value.startsWith('#'))) el.setAttribute(name, refs(value));
      if (fonts.size && (name === 'font-family' || name === 'style')) el.setAttribute(name, families(el.getAttribute(name)));
    }
    if (el.localName === 'style') el.textContent = families(refs(el.textContent));
  }
  return copy;
}

// ---- One at a time, remembering what was drawn ----
const drawn = new Map(); // kind + colors + source → svg
let drawChain = Promise.resolve();
const drawKey = (kind, source, colors, forPicture) => [kind, forPicture ? 'png' : '', colors.bg, colors.accent, kind === 'plantuml' && /^\s*!(include|theme)/m.test(source) ? currentFile : '', source].join('\n');
function drawDiagram(kind, source, colors, forPicture = false, wanted = () => true) {
  const key = drawKey(kind, source, colors, forPicture);
  const job = drawChain.then(async () => {
    if (drawn.has(key)) return drawn.get(key);
    if (!wanted()) return null;
    if (!source.trim()) throw new Error('It is empty');
    let timer;
    const late = new Promise((_, fail) => { timer = setTimeout(() => fail(new Error('It took too long to draw')), 45000); });
    const svg = cleanSvg(await Promise.race([DRAW[kind](source, colors, `dg-draw-${++diagramSeq}`, forPicture), late]).finally(() => clearTimeout(timer)));
    if (kind === 'mermaid' || kind === 'dot') fixContrast(svg);
    // D2 paints the page behind its drawing.
    if (kind === 'd2' && !forPicture) svg.querySelector('svg > rect.fill-N7')?.setAttribute('style', 'fill: transparent');
    if (!/^\s*!include/m.test(source)) drawn.set(key, svg); // included files may change
    if (drawn.size > 150) drawn.delete(drawn.keys().next().value);
    return svg;
  });
  drawChain = job.catch(() => {});
  return job;
}
function diagramError(kind, e) {
  let text = String(e?.message || e).trim();
  if (e instanceof SyntaxError && /json/i.test(kind + text)) text = 'The JSON has a mistake: ' + text;
  return text.replace(/\n{2,}/g, '\n').slice(0, 1500);
}

// ---- The figure ----
const lastFigures = new WeakMap(); // container → its figures, to keep pictures while typing
const figures = new WeakMap(); // figure → its state
function renderDiagrams(container) {
  const blocks = [...container.querySelectorAll('pre.diagram')];
  if (!blocks.length) return;
  const before = lastFigures.get(container) || [], colors = themeColors();
  const made = blocks.map(pre => {
    const d = makeFigure(pre.dataset.diagram, pre.textContent, pre.dataset.file, colors, container === contentBox && docKind === 'diagram');
    pre.replaceWith(d.figure);
    return d;
  });
  const same = before.length === made.length && before.every((d, i) => d.kind === made[i].kind && d.page === made[i].page);
  made.forEach((d, i) => { if (same && !d.ready && before[i].svg) d.show(before[i].svg, true); });
  lastFigures.set(container, made);
  // What can be seen first, then the rest in order.
  const seen = (d) => { const r = d.figure.getBoundingClientRect(); return r.bottom > 0 && r.top < innerHeight; };
  const visible = made.filter(seen);
  for (const d of [...visible, ...made.filter(d => !visible.includes(d))]) d.draw();
}
function makeFigure(kind, source, file, colors, fill) {
  const figure = document.createElement('figure'), view = document.createElement('div'), code = document.createElement('pre'), note = document.createElement('div');
  figure.className = 'dg' + (fill ? ' fill' : '');
  figure.dataset.diagram = kind;
  view.className = 'dg-view';
  code.className = 'dg-code';
  code.textContent = source;
  code.hidden = true;
  note.className = 'dg-note';
  note.setAttribute('role', 'status');
  note.textContent = 'Drawing…';
  const d = { kind, source, file, page: currentFile, colors, figure, view, zoom: 1, ready: false, svg: null };
  const percent = document.createElement('span');
  percent.className = 'dg-percent';
  percent.textContent = '100%';
  const is3d = isModel(kind);
  const title = document.createElement('span');
  title.className = 'dg-kind';
  title.textContent = DIAGRAMS[kind];
  const bar = barRow([
    title, ['−', 'Zoom out', () => d.setZoom(1 / 1.25)], !is3d && percent, ['+', 'Zoom in', () => d.setZoom(1.25)], ['Fit', 'Show all of it', () => d.setZoom(0)],
    is3d && ['Wireframe', 'Show only the edges', (e) => e.target.classList.toggle('on', d.model?.toggleWire())], ['Full screen', 'Open it in full screen (double-click)', () => openDiagram(d)],
    is3d && fill && TEXT_MODELS.includes(typeKey(file || '')) && ['Text', 'Show and edit its text', () => openAs('code')],
    !is3d && ['Code', 'Show or hide its source', (e) => { code.hidden = !code.hidden; e.target.classList.toggle('on', !code.hidden); }],
    barMenu('Copy', 'Copy the picture or its source', () => copyItems(d)), barMenu('Save', 'Save as a picture', () => saveItems(d))]);
  bar.classList.add('dg-bar');
  figure.append(bar, note, view, code);
  figures.set(figure, d);

  d.show = (svg, old = false) => {
    d.svg = svg;
    figure.classList.toggle('old', old);
    const copy = uniqueCopy(svg);
    view.replaceChildren(copy);
    if (fill) { d.stage?.stop(); d.stage = panZoom(view, copy, (z) => { percent.textContent = Math.round(z * 100) + '%'; }); }
  };
  d.setZoom = (by) => {
    if (d.model) return by ? d.model.zoom(by) : d.model.fit();
    if (d.stage) return by ? d.stage.zoom(by) : d.stage.fit();
    const svg = view.querySelector('svg');
    if (!svg) return;
    const fit = Math.min(+svg.getAttribute('width'), view.clientWidth), middle = [(view.scrollLeft + view.clientWidth / 2) / view.scrollWidth, (view.scrollTop + view.clientHeight / 2) / view.scrollHeight];
    d.zoom = by ? Math.max(.25, Math.min(12, d.zoom * by)) : 1;
    if (Math.abs(d.zoom - 1) < .02) d.zoom = 1;
    view.style.height = d.zoom > 1 ? (view.style.height || view.clientHeight + 'px') : '';
    svg.style.maxWidth = d.zoom === 1 ? '' : 'none';
    svg.style.width = d.zoom === 1 ? '' : fit * d.zoom + 'px';
    figure.classList.toggle('zoomed', d.zoom > 1);
    view.scrollLeft = middle[0] * view.scrollWidth - view.clientWidth / 2;
    view.scrollTop = middle[1] * view.scrollHeight - view.clientHeight / 2;
    percent.textContent = Math.round(d.zoom * 100) + '%';
  };
  d.fail = (e) => {
    figure.classList.add('failed');
    figure.classList.toggle('old', !!d.svg);
    note.hidden = false;
    note.innerHTML = '<strong></strong><span></span>';
    note.firstChild.textContent = is3d ? 'This model cannot be shown' : `This ${['Map', 'Sheet music', 'CAD drawing'].includes(DIAGRAMS[kind]) ? DIAGRAMS[kind].replace(/^[A-Z](?=[a-z])/, c => c.toLowerCase()) : DIAGRAMS[kind] + ' drawing'} cannot be shown`;
    note.lastChild.textContent = diagramError(kind, e);
    if (!d.svg && !is3d && !fill) code.hidden = false;
  };
  d.draw = () => {
    if (d.ready) return;
    d.done = (async () => {
      try {
        if (is3d) d.model = await showModel(view, await modelOf(d), colors, fill);
        else {
          const svg = await drawDiagram(kind, source, colors, false, () => figure.isConnected);
          if (!svg) return; // no longer in the page
          d.show(svg);
        }
        d.ready = true;
        note.hidden = !(is3d ? d.cut : kind === 'dxf' && dxfIsCut(source));
        if (!note.hidden) note.textContent = 'This file is incomplete. Part of it may be missing here.';
        figure.classList.remove('failed');
      } catch (e) { d.fail(e); }
    })();
  };
  // Drawn before (such as when another paragraph was edited): show it at once.
  const known = !is3d && drawn.get(drawKey(kind, source, colors, false));
  if (known && !(kind === 'dxf' && dxfIsCut(source))) { d.show(known); d.ready = true; note.hidden = true; d.done = Promise.resolve(); }

  // Drag to move, Ctrl+wheel to zoom; the plain wheel scrolls the page.
  let from = null, moved = false;
  if (!fill && !is3d) {
    view.addEventListener('pointerdown', (e) => { moved = false; if (e.button === 0 && d.zoom > 1) from = [e.clientX, e.clientY, view.scrollLeft, view.scrollTop]; });
    view.addEventListener('pointermove', (e) => {
      if (!from) return;
      if (!moved && Math.hypot(e.clientX - from[0], e.clientY - from[1]) < 4) return;
      if (!moved) view.setPointerCapture(e.pointerId);
      moved = true;
      view.scrollLeft = from[2] - e.clientX + from[0];
      view.scrollTop = from[3] - e.clientY + from[1];
    });
    for (const type of ['pointerup', 'pointercancel']) view.addEventListener(type, () => { from = null; });
    view.addEventListener('wheel', (e) => { if (e.ctrlKey || e.metaKey) { e.preventDefault(); e.stopPropagation(); d.setZoom(e.deltaY < 0 ? 1.15 : 1 / 1.15); } }, { passive: false });
  }
  figure.addEventListener('click', (e) => {
    if (moved || d.stage?.moved() || d.model?.moved()) { moved = false; e.preventDefault(); e.stopPropagation(); return; }
    openSvgLink(e);
  });
  view.addEventListener('dblclick', (e) => { if (!fill && !e.target.closest('a') && !figure.closest('#live-doc')) openDiagram(d); });
  return d;
}
// A link in a drawing opens like one in the text.
function openSvgLink(e) {
  const a = e.target.closest?.('a'), href = a?.getAttribute('href') || '';
  if (!(a instanceof SVGElement)) return;
  if (href.startsWith('wikilink:')) return; // the page follows these
  e.preventDefault();
  e.stopPropagation();
  if (!/^(https?|mailto):/i.test(href)) return;
  const link = document.createElement('a');
  link.href = href;
  document.body.append(link);
  link.click();
  link.remove();
}

// ---- Moving and zooming freely: diagram files and full screen ----
function panZoom(view, svg, onZoom = () => {}) {
  const w = +svg.getAttribute('width'), h = +svg.getAttribute('height'), off = new AbortController(), { signal } = off;
  let x = 0, y = 0, z = 1, from = null, moved = false, touched = false;
  svg.style.cssText += ';position:absolute;left:0;top:0;max-width:none;transform-origin:0 0';
  // Real sizes instead of a scaled picture, so that it stays sharp.
  const apply = () => { svg.style.width = w * z + 'px'; svg.style.height = h * z + 'px'; svg.style.transform = `translate(${x}px, ${y}px)`; onZoom(z); };
  const fit = () => { touched = false; z = Math.min((view.clientWidth - 32) / w, (view.clientHeight - 32) / h, 2.5); if (!(z > 0)) z = 1; x = (view.clientWidth - w * z) / 2; y = (view.clientHeight - h * z) / 2; apply(); };
  const zoom = (by, at = [view.clientWidth / 2, view.clientHeight / 2]) => { const next = Math.max(.05, Math.min(30, z * by)); touched = true; x = at[0] - (at[0] - x) * next / z; y = at[1] - (at[1] - y) * next / z; z = next; apply(); };
  view.addEventListener('wheel', (e) => { e.preventDefault(); const r = view.getBoundingClientRect(); zoom(Math.exp(-Math.max(-60, Math.min(60, e.deltaY)) / 300), [e.clientX - r.left, e.clientY - r.top]); }, { passive: false, signal });
  view.addEventListener('pointerdown', (e) => { moved = false; if (e.button === 0) from = [e.clientX - x, e.clientY - y, e.clientX, e.clientY]; }, { signal });
  view.addEventListener('pointermove', (e) => {
    if (!from || (!moved && Math.hypot(e.clientX - from[2], e.clientY - from[3]) < 4)) return;
    if (!moved) view.setPointerCapture(e.pointerId);
    moved = touched = true;
    x = e.clientX - from[0];
    y = e.clientY - from[1];
    apply();
  }, { signal });
  for (const type of ['pointerup', 'pointercancel']) view.addEventListener(type, () => { from = null; }, { signal });
  const size = new ResizeObserver(() => { if (!touched) fit(); });
  size.observe(view);
  fit();
  return { zoom, fit, move: (dx, dy) => { touched = true; x += dx; y += dy; apply(); }, moved: () => { const m = moved; moved = false; return m; }, stop: () => { off.abort(); size.disconnect(); } };
}

let fullScreen = null;
function openDiagram(d) {
  closeDiagram();
  const box = document.createElement('div'), view = document.createElement('div');
  box.id = 'dg-full';
  box.setAttribute('role', 'dialog');
  box.setAttribute('aria-label', 'Diagram in full screen');
  view.className = 'dg-stage';
  // The other diagrams of the same document.
  const all = [...(d.figure.closest('#content, #live-doc, #edit-preview') || d.figure).querySelectorAll('figure.dg')].map(f => figures.get(f)).filter(o => o && (o.svg || isModel(o.kind)));
  const percent = document.createElement('span'), place = document.createElement('span'), title = document.createElement('span');
  percent.className = 'dg-percent';
  place.className = 'dg-place';
  title.className = 'dg-kind';
  const full = fullScreen = { box, opener: document.activeElement, stop: () => {} };
  const show = async (next) => {
    full.stop();
    full.d = next;
    view.replaceChildren();
    title.textContent = DIAGRAMS[next.kind];
    const n = all.indexOf(next);
    place.textContent = all.length > 1 ? `${n + 1} of ${all.length}` : '';
    percent.hidden = isModel(next.kind);
    if (isModel(next.kind)) {
      const model = await modelOf(next).then(g => showModel(view, g, next.colors, true)).catch(e => { toast(diagramError('stl', e), 'error'); return null; });
      if (fullScreen !== full || !model) return;
      Object.assign(full, { zoom: model.zoom, fit: model.fit, move: () => {}, stop: model.stop });
    } else if (next.svg) {
      const svg = uniqueCopy(next.svg);
      view.append(svg);
      Object.assign(full, panZoom(view, svg, z => { percent.textContent = Math.round(z * 100) + '%'; }));
    }
  };
  const step = (by) => { if (all.length > 1) show(all[(all.indexOf(full.d) + by + all.length) % all.length]); };
  const bar = barRow([
    title, ['−', 'Zoom out (−)', () => full.zoom?.(1 / 1.25)], percent, ['+', 'Zoom in (+)', () => full.zoom?.(1.25)], ['Fit', 'Show all of it (0)', () => full.fit?.()], '|',
    all.length > 1 && ['◀', 'Previous diagram (Page Up)', () => step(-1)], place, all.length > 1 && ['▶', 'Next diagram (Page Down)', () => step(1)], all.length > 1 && '|',
    barMenu('Copy', 'Copy the picture or its source', () => copyItems(full.d)), barMenu('Save', 'Save as a picture', () => saveItems(full.d)), ['Close', 'Close (Esc)', () => closeDiagram()]]);
  bar.classList.add('dg-bar');
  box.append(bar, view);
  document.body.append(box);
  view.addEventListener('click', openSvgLink);
  full.keys = (e) => {
    if (e.ctrlKey || e.metaKey || e.altKey) return;
    const run = {
      Escape: closeDiagram, '+': () => full.zoom?.(1.25), '=': () => full.zoom?.(1.25), '-': () => full.zoom?.(1 / 1.25), 0: () => full.fit?.(), PageDown: () => step(1), PageUp: () => step(-1),
      ArrowLeft: () => full.move?.(80, 0), ArrowRight: () => full.move?.(-80, 0), ArrowUp: () => full.move?.(0, 80), ArrowDown: () => full.move?.(0, -80),
    }[e.key];
    if (run) { e.preventDefault(); e.stopImmediatePropagation(); hideCtx(); run(); }
  };
  window.addEventListener('keydown', full.keys, true);
  bar.querySelector('button:last-child').focus();
  show(d);
}
function closeDiagram() {
  if (!fullScreen) return;
  const { box, keys, opener } = fullScreen;
  window.removeEventListener('keydown', keys, true);
  fullScreen.stop();
  fullScreen = null;
  box.remove();
  if (opener?.isConnected) opener.focus({ preventScroll: true });
}

// ---- 3D models ----
// One WebGL drawing surface for all of them: browsers allow only a few.
let glRenderer = null; let reflections = null;
async function showModel(view, model, colors, fill) {
  const T = await loadThree();
  try { glRenderer ||= new T.WebGLRenderer({ antialias: true, alpha: true, preserveDrawingBuffer: true }); } catch { throw new Error('This computer cannot show 3D here (WebGL is not available)'); }
  const canvas = document.createElement('canvas');
  view.replaceChildren(canvas);
  const scene = new T.Scene(), camera = new T.PerspectiveCamera(35, 1, .01, 100), material = new T.MeshStandardMaterial({ color: colors.accent, roughness: .65, metalness: .05, side: 2 });
  const sun = new T.DirectionalLight(0xffffff, 2.2), object = T.clone(model), colored = new T.MeshStandardMaterial({ vertexColors: true, roughness: .65, side: 2 });
  // Models without colors of their own take the theme's.
  // Each view has its own materials: one may show wires while another does not.
  const materials = new Set([material, colored]), copies = new Map();
  const own = (m) => { if (!copies.has(m)) { copies.set(m, m.clone()); materials.add(copies.get(m)); } return copies.get(m); };
  object.traverse(o => {
    if (o.userData.plain) o.material = o.geometry.attributes.color ? colored : material;
    else if (o.isMesh) o.material = Array.isArray(o.material) ? o.material.map(own) : own(o.material);
  });
  scene.add(object, new T.HemisphereLight(0xffffff, 0x666677, 1.6), camera);
  // Metal is black without something to reflect.
  if (model.userData.reflects) {
    if (!reflections) { const maker = new T.PMREMGenerator(glRenderer); reflections = maker.fromScene(new T.RoomEnvironment(), .04).texture; maker.dispose(); }
    scene.environment = reflections;
    scene.environmentIntensity = .7;
    sun.intensity = 1.2;
    scene.children.find(o => o.isHemisphereLight).intensity = .5;
  }
  camera.add(sun);
  sun.position.set(1, 1.5, 1);
  camera.up.set(0, 0, 1); // models stand on the XY plane
  const controls = new T.OrbitControls(camera, canvas);
  controls.enableZoom = !!fill; // elsewhere the wheel scrolls the page
  let moves = 0, wire = false;
  const paint = () => {
    const ratio = Math.min(devicePixelRatio || 1, 2), w = view.clientWidth, h = fill ? view.clientHeight : Math.min(420, Math.max(220, w * .55));
    if (!w || !h) return;
    canvas.style.height = h + 'px';
    if (canvas.width !== Math.round(w * ratio) || canvas.height !== Math.round(h * ratio)) { canvas.width = Math.round(w * ratio); canvas.height = Math.round(h * ratio); }
    camera.aspect = w / h;
    camera.updateProjectionMatrix();
    glRenderer.setSize(canvas.width, canvas.height, false);
    glRenderer.render(scene, camera);
    const to = canvas.getContext('2d');
    to.clearRect(0, 0, canvas.width, canvas.height);
    to.drawImage(glRenderer.domElement, 0, 0);
  };
  controls.addEventListener('change', () => { moves++; paint(); });
  canvas.addEventListener('pointerdown', () => { moves = 0; });
  const fit = () => { controls.target.set(0, 0, 0); camera.position.set(2.2, -2.6, 1.9); controls.update(); paint(); };
  const size = new ResizeObserver(paint);
  size.observe(view);
  fit();
  return {
    fit, canvas, zoom: (by) => { camera.position.multiplyScalar(1 / by); controls.update(); paint(); },
    toggleWire: () => { wire = !wire; materials.forEach(m => { m.wireframe = wire; }); paint(); return wire; },
    moved: () => { const m = moves > 2; moves = 0; return m; }, stop: () => { size.disconnect(); controls.dispose();
      // Only the graphics card's copies; they are made again when needed.
      object.traverse(o => o.geometry?.dispose());
      for (const m of materials) { Object.values(m).forEach(v => v?.isTexture && v.dispose()); m.dispose(); }
    },
  };
}

// ---- Copying and saving ----
const pictureName = (d) => {
  const base = (d.file || currentFile || 'diagram').split('/').pop().replace(/\.[^.]+$/, '');
  const n = [...document.querySelectorAll('#content figure.dg, #live-doc figure.dg')].filter(f => f.offsetParent).indexOf(d.figure);
  return d.file || n < 1 ? base : `${base} ${n + 1}`;
};
function svgText(svg) {
  const copy = uniqueCopy(svg);
  copy.setAttribute('xmlns', 'http://www.w3.org/2000/svg');
  return new XMLSerializer().serializeToString(copy);
}
// The picture as PNG, with the page's color behind it.
async function pngOf(d) {
  if (isModel(d.kind)) return new Promise(ok => (d.model?.canvas || d.view.querySelector('canvas')).toBlob(ok, 'image/png'));
  const svg = await drawDiagram(d.kind, d.source, d.colors, true), w = +svg.getAttribute('width'), h = +svg.getAttribute('height'), scale = Math.min(2, 8000 / Math.max(w, h));
  const picture = new Image(), canvas = document.createElement('canvas');
  picture.src = 'data:image/svg+xml;charset=utf-8,' + encodeURIComponent(svgText(svg));
  await picture.decode();
  canvas.width = Math.ceil(w * scale);
  canvas.height = Math.ceil(h * scale);
  const to = canvas.getContext('2d');
  to.fillStyle = d.colors.bg;
  to.fillRect(0, 0, canvas.width, canvas.height);
  to.drawImage(picture, 0, 0, canvas.width, canvas.height);
  return new Promise((ok, fail) => { try { canvas.toBlob(b => b ? ok(b) : fail(new Error('The picture could not be made')), 'image/png'); } catch { fail(new Error('This drawing can only be saved as SVG')); } });
}
const base64Of = (blob) => new Promise((ok, fail) => { const r = new FileReader(); r.onload = () => ok(r.result.split(',')[1]); r.onerror = () => fail(r.error); r.readAsDataURL(blob); });
const tryPicture = (work) => async () => { try { await work(); } catch (e) { toast('Failed: ' + (e?.message || e), 'error'); } };
const copyItems = (d) => [
  // Given as a promise: the clipboard only accepts what starts with the click.
  (d.svg || d.model) && { label: 'Picture (PNG)', run: tryPicture(async () => { await navigator.clipboard.write([new ClipboardItem({ 'image/png': pngOf(d) })]); toast('Picture copied', 'success'); }) },
  d.svg && { label: 'Picture (SVG code)', run: tryPicture(async () => { await navigator.clipboard.writeText(svgText(d.svg)); toast('SVG copied', 'success'); }) },
  d.source && { label: 'Source', run: tryPicture(async () => { await navigator.clipboard.writeText(d.source); toast('Source copied', 'success'); }) },
].filter(Boolean);
const saveItems = (d) => {
  const save = (extension, data) => tryPicture(async () => { const file = await invoke('save_picture', { name: pictureName(d), extension, data: await data() }); if (file) toast('Saved ' + file.split('/').pop(), 'success'); });
  return [(d.svg || d.model) && { label: 'PNG picture…', run: save('png', async () => base64Of(await pngOf(d))) }, d.svg && { label: 'SVG picture…', run: save('svg', async () => svgText(d.svg)) }].filter(Boolean);
};

// ---- Leaving the app: exports, rich copies, printing ----
const diagramsReady = (container) => Promise.all([...container.querySelectorAll('figure.dg')].map(f => figures.get(f)?.done));
async function exportedBody(container) {
  await Promise.all([diagramsReady(container), renderQueries(container)]);
  return bodyWithoutTools(container);
}
function bodyWithoutTools(container) {
  const copy = container.cloneNode(true), originals = [...container.querySelectorAll('figure.dg')];
  for (const box of copy.querySelectorAll('input.task')) box.setAttribute('disabled', ''); // ticking a copy would not be kept
  copy.querySelectorAll('figure.dg').forEach((figure, i) => {
    const d = figures.get(originals[i]), out = document.createElement('figure');
    out.style.cssText = 'text-align:center;margin:16px 0';
    if (d?.svg && !originals[i].classList.contains('failed')) { const svg = uniqueCopy(d.svg); svg.style.cssText += ';max-width:100%;height:auto'; out.append(svg); }
    else if (d?.model) { const img = new Image(); img.src = d.model.canvas.toDataURL(); img.alt = '3D model'; img.style.maxWidth = '100%'; out.append(img); }
    else { const pre = document.createElement('pre'); pre.textContent = d?.source || ''; pre.style.textAlign = 'left'; out.append(pre); }
    figure.replaceWith(out);
  });
  copy.querySelectorAll('.search-fold').forEach(b => b.remove());
  return copy.innerHTML;
}
async function printPage() {
  await Promise.race([diagramsReady(viewMode === 'live' ? liveDocEl : contentBox), new Promise(ok => setTimeout(ok, 20000))]);
  window.print();
}

// ---- Editing ----
// The diagram of the code block being edited, drawn below it.
function diagramInText(text) {
  const open = /^[ \t]*(```+|~~~+)[ \t]*([\w-]+)[^\n]*\n/.exec(text), kind = DIAGRAM_LANGUAGES[open?.[2].toLowerCase()];
  if (!kind) return null;
  const rest = text.slice(open[0].length), end = rest.search(new RegExp(`^[ \\t]*${open[1]}+[ \\t]*$`, 'm'));
  return { kind, source: end < 0 ? rest : rest.slice(0, end) };
}
function previewWhileEditing(block, textarea) {
  let panel = null, timer = null;
  const draw = () => {
    const found = diagramInText(textarea.value);
    if (!found || !textarea.isConnected) { panel?.remove(); panel = null; return; }
    if (!panel) {
      panel = document.createElement('div');
      panel.className = 'dg-live';
      panel.onmousedown = (e) => e.preventDefault(); // keep typing
      block.append(panel);
    }
    const pre = document.createElement('pre');
    pre.className = 'diagram';
    pre.dataset.diagram = found.kind;
    pre.textContent = found.source;
    panel.replaceChildren(pre);
    renderDiagrams(panel);
  };
  textarea.addEventListener('input', () => { clearTimeout(timer); timer = setTimeout(draw, 250); });
  draw();
}
const insertDiagram = ([, language, source]) => mdInsert(`\n\`\`\`${language}\n${source}\n\`\`\`\n`);
const diagramMenu = () => barMenu('Diagram', 'Insert a diagram', () => DIAGRAM_TEMPLATES.map(t => ({ label: t[0], run: () => insertDiagram(t) })));
