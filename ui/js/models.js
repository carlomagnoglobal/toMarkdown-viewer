// 3D models and CAD drawings: file → three.js object, or SVG for DXF.
const loadThree = () => lib('three', () => import(vendorUrl('three/three-models.js')));
const isModel = (kind) => kind === 'stl' || kind === 'model';
const TEXT_MODELS = ['obj', 'gltf', 'dae', 'gcode', 'step', 'stp', 'iges', 'igs'];

const bytesOf = async (path) => { const data = await invoke('read_document', { path, convert: null }); return data instanceof ArrayBuffer ? data : new Uint8Array(data).buffer; };

// Whether the end is missing, for the types that tell.
const dxfIsCut = (source) => !/\bEOF\s*$/.test(source.slice(-200));
function modelIsCut(type, bytes) {
  if (type === '3ds') return bytes.byteLength > 6 && new DataView(bytes).getUint32(2, true) > bytes.byteLength;
  const end = new TextDecoder().decode(bytes.slice(-400));
  if (type === 'step' || type === 'stp') return !/END-ISO-10303-21\s*;/.test(end);
  return (type === 'iges' || type === 'igs') && !/T[\s0]*1\s*$/.test(end);
}

// Triangles of a STEP or IGES file. `wanted`: false once the page is left.
function readCad(bytes, iges, wanted) {
  return new Promise((ok, fail) => {
    const worker = new Worker(new URL('js/cad-worker.js', document.baseURI)), start = Date.now();
    const end = (done, value) => { clearInterval(watch); worker.terminate(); done(value); };
    const watch = setInterval(() => {
      if (!wanted()) end(fail, new Error('Closed'));
      else if (Date.now() - start > 180000) end(fail, new Error('This model takes too long to prepare. Open it in a CAD program.'));
    }, 1000);
    worker.onmessage = ({ data }) => data.error ? end(fail, new Error('damaged')) : end(ok, data);
    worker.onerror = () => end(fail, new Error('damaged'));
    worker.postMessage({ bytes, iges }, [bytes]);
  });
}

// The object as its loader makes it, and the axis that points up.
async function readModel(d) {
  const T = await loadThree();
  const type = d.file ? typeKey(d.file) : 'stl';
  const bytes = d.file ? await bytesOf(d.file) : new TextEncoder().encode(d.source).buffer;
  const text = () => new TextDecoder().decode(bytes);
  d.cut = modelIsCut(type, bytes);
  // Pictures and data beside the model. Nothing is loaded from the web.
  const folder = d.file ? d.file.replace(/[\\/][^\\/]*$/, '') : '', local = window.__TAURI__.core.convertFileSrc('');
  const manager = new T.LoadingManager();
  let pending = false, idle = () => {};
  const settled = new Promise(ok => { idle = ok; });
  manager.onStart = () => { pending = true; };
  manager.onLoad = () => idle();
  manager.setURLModifier(url => {
    if (/^(data|blob):/.test(url) || url.startsWith(vendorUrl('')) || url.startsWith(local)) return url;
    if (/^[a-z][a-z\d+.-]+:/i.test(url) || url.startsWith('//')) return 'data:,';
    let name = url.replace(/\\/g, '/');
    try { name = decodeURIComponent(name); } catch {}
    return window.__TAURI__.core.convertFileSrc(`${folder}/${name}`);
  });
  if (d.file) await invoke('allow_page_assets', { path: d.file });
  const plain = (geometry) => { const mesh = new T.Mesh(geometry); mesh.userData.plain = true; return mesh; };
  const surface = (geometry) => {
    if (geometry.index === null && !geometry.attributes.normal || type === 'stl' || (geometry.index && !geometry.attributes.normal)) geometry.computeVertexNormals();
    return plain(geometry);
  };
  let object, up = 'z';
  if (type === 'stl') object = surface(new T.STLLoader().parse(bytes));
  else if (type === 'ply') {
    const geometry = new T.PLYLoader().parse(bytes);
    // Without faces, it is a cloud of points.
    object = /element\s+(face|tristrips)\s+[1-9]/.test(new TextDecoder().decode(bytes.slice(0, 4096))) ? surface(geometry)
      : new T.Points(geometry, new T.PointsMaterial({ size: 3, sizeAttenuation: false, vertexColors: !!geometry.attributes.color, color: geometry.attributes.color ? 0xffffff : d.colors.accent }));
  } else if (['step', 'stp', 'iges', 'igs'].includes(type)) {
    const { meshes } = await readCad(bytes, type.startsWith('ig'), () => d.figure.isConnected);
    object = new T.Group();
    for (const m of meshes) {
      const geometry = new T.BufferGeometry();
      geometry.setAttribute('position', new T.BufferAttribute(m.position, 3));
      if (m.normal) geometry.setAttribute('normal', new T.BufferAttribute(m.normal, 3));
      geometry.setIndex(new T.BufferAttribute(m.index, 1));
      const mesh = surface(geometry);
      if (m.color) { mesh.userData.plain = false; mesh.material = new T.MeshStandardMaterial({ color: new T.Color(...m.color), roughness: .6 }); }
      object.add(mesh);
    }
  } else if (type === 'gcode') {
    object = new T.GCodeLoader(manager).parse(text());
    up = 'y'; // the loader turns it
    const lines = [];
    object.traverse(o => { if (o.isLine && o.geometry.attributes.position?.count) lines.push(o); });
    // Where a printer only moves is left out, unless there is nothing else.
    const printed = lines.filter(o => o.material.name === 'extruded');
    for (const o of lines) { o.visible = !printed.length || printed.includes(o); o.material = new T.LineBasicMaterial({ color: d.colors.accent }); }
  } else if (type === 'obj') {
    const source = text(), loader = new T.OBJLoader(manager), name = /^mtllib\s+(.+?)\s*$/m.exec(source)?.[1];
    const colors = name && await bytesOf(`${folder}/${name.replace(/\\/g, '/')}`).catch(() => null);
    if (colors) {
      const materials = new T.MTLLoader(manager).parse(new TextDecoder().decode(colors), '');
      materials.preload();
      loader.setMaterials(materials);
    }
    object = loader.parse(source);
    object.traverse(o => { if (o.isMesh && !colors) o.userData.plain = true; });
    up = 'y';
  } else if (type === 'gltf' || type === 'glb') {
    const draco = new T.DRACOLoader(manager).setDecoderPath(vendorUrl('three/draco/'));
    try {
      const gltf = await new T.GLTFLoader(manager).setDRACOLoader(draco).setMeshoptDecoder(T.MeshoptDecoder).parseAsync(bytes, '');
      object = gltf.scene || gltf.scenes[0] || new T.Group();
    } finally { draco.dispose(); }
    object.userData.reflects = true;
    up = 'y';
  } else if (type === 'dae') {
    let source = text();
    // The scene to show may be left out.
    const first = /<visual_scene\b[^>]*?\bid="([^"]+)"/.exec(source)?.[1];
    if (first && !/<scene[\s>]/.test(source)) source = source.replace(/<\/COLLADA>\s*$/, `<scene><instance_visual_scene url="#${first}"/></scene></COLLADA>`);
    const result = new T.ColladaLoader(manager).parse(source, '');
    if (!result) throw new Error('damaged');
    object = result.scene;
    up = 'y';
  } else if (type === 'fbx') { object = new T.FBXLoader(manager).parse(bytes, ''); up = 'y'; }
  else if (type === '3ds') {
    if (new DataView(bytes).getUint16(0, true) !== 0x4d4d) throw new Error('damaged');
    object = new T.TDSLoader(manager).parse(bytes, '');
  } else if (type === '3mf') object = new T.ThreeMFLoader(manager).parse(bytes);
  else throw new Error('This type of model is not known');
  // Pictures that are missing or take too long are left out, below.
  if (pending) await Promise.race([settled, new Promise(ok => setTimeout(ok, 8000))]);
  return { T, object, up };
}

// The model in the middle, two units large and standing on the XY plane.
async function modelOf(d) {
  if (d.object) return d.object;
  const type = d.file ? typeKey(d.file).toUpperCase() : 'STL';
  let read;
  try { read = await readModel(d); } catch (e) {
    if (/^This /.test(e?.message)) throw e;
    console.warn(e);
    const found = d.file && await invoke('found_text', { path: d.file }).catch(() => '');
    throw new Error(found && !TEXT_MODELS.includes(type.toLowerCase()) && !/^(solid|ply)\b/.test(found) ? `This is not a real ${type} file, or it has no model in it. This is the text found in it:\n\n${found.slice(0, 1000)}` : `This ${type} file is damaged or incomplete.`);
  }
  const { T, object, up } = read;
  // The scene has its own lights.
  const extra = [];
  let parts = 0;
  object.traverse(o => {
    if (o.isLight || o.isCamera) extra.push(o);
    if ((o.isMesh || o.isLine || o.isPoints) && o.geometry.attributes.position?.count) parts++;
    if (o.isMesh) for (const m of [o.material].flat()) if (m) {
      m.side = T.DoubleSide;
      // Pictures that could not be loaded would be black.
      for (const [key, value] of Object.entries(m)) if (value?.isTexture && !value.isDataTexture && !value.isCompressedTexture && !value.image) m[key] = null;
      // Black shapes are hard to make out.
      if (!m.map && !m.vertexColors && m.color && Math.max(m.color.r, m.color.g, m.color.b) < .06) m.color.setScalar(.09);
    }
  });
  if (!parts) throw new Error(d.cut ? `This ${type} file is damaged or incomplete.` : `This ${type} file has no shapes to show.`);
  extra.forEach(o => { if (!o.children.length) o.removeFromParent(); else o.intensity = 0; });
  const turned = new T.Group(), root = new T.Group();
  turned.add(object);
  if (up === 'y') turned.rotation.x = Math.PI / 2;
  root.add(turned);
  root.updateMatrixWorld(true);
  const box = new T.Box3().setFromObject(root, true), middle = box.getCenter(new T.Vector3()), size = box.getSize(new T.Vector3()).length();
  if (!Number.isFinite(size) || !size) throw new Error('Its measurements are wrong');
  root.scale.setScalar(2 / size);
  root.position.copy(middle).multiplyScalar(-2 / size);
  root.userData.reflects = object.userData.reflects;
  return d.object = root;
}

// ---- DXF drawings ----
const loadDxf = () => lib('dxf', () => import(vendorUrl('dxf/dxf.js')));
function dxfText(e) {
  return String(e.string || '').replace(/%%c/gi, 'Ø').replace(/%%d/gi, '°').replace(/%%p/gi, '±').replace(/%%[uok]/gi, '')
    .replace(/\\U\+([\da-f]{4})/gi, (_, hex) => String.fromCharCode(parseInt(hex, 16))).replace(/\\~/g, ' ').replace(/\\S([^;]*?)[#^\/]([^;]*);/g, '$1/$2')
    .replace(/\\P/g, '\n').replace(/\\[ACcFfHhQTWp][^;\\{}]*;/g, '').replace(/\\[LlOoKk]/g, '').replace(/\\([\\{}])/g, '\u0001$1').replace(/(^|[^\u0001])[{}]/g, '$1').replace(/[{}](?!\u0001)/g, '').replace(/\u0001/g, '');
}
async function drawDxf(source, c) {
  let cut = false;
  if (source.startsWith('AutoCAD Binary DXF')) throw new Error('This is a binary DXF file. Save it as a text DXF file to see it here.');
  const { parseString, entityToPolyline, colors } = await loadDxf();
  if (dxfIsCut(source)) {
    // Close what was open, to show the part that is there. Values come in pairs of lines.
    const lines = source.split(/\r?\n/).slice(0, -1);
    source = [...lines.slice(0, lines.length - lines.length % 2), '0', 'ENDSEC', '0', 'EOF'].join('\n');
    cut = true;
  }
  let drawing;
  const quiet = console.warn;
  try { drawing = parseString(source); } catch { throw new Error('This DXF file is damaged or incomplete.'); }
  const layers = drawing.tables?.layers || {}, blocks = new Map((drawing.blocks || []).map(b => [b.name, b]));
  const bg = rgbOf(c.bg), fg = rgbOf(c.fg), LIMIT = 300000;
  const lines = new Map(), fills = new Map(), points = new Map(), texts = [];
  let box = [Infinity, Infinity, -Infinity, -Infinity], count = 0;
  const grow = ([x, y]) => { if (Number.isFinite(x) && Number.isFinite(y)) box = [Math.min(box[0], x), Math.min(box[1], y), Math.max(box[2], x), Math.max(box[3], y)]; };
  const colorOf = (e, layer, outer) => {
    let n = e.colorNumber ?? 256;
    if (n === 0 && outer) return outer;
    if (n === 256 || n === 0) n = Math.abs(layers[layer]?.colorNumber ?? 7);
    const rgb = n === 7 ? null : colors[Math.abs(n)];
    if (!rgb) return c.fg;
    // Closer to the text's color until it can be read on this background.
    let shown = rgb;
    for (let part = .15; contrast(shown, bg) < 2.8 && part < 1; part += .15) shown = rgb.map((v, i) => v * (1 - part) + fg[i] * part);
    return hexOf(shown);
  };
  const hidden = (layer) => { const l = layers[layer]; return !!l && (l.colorNumber < 0 || (l.flags & 1) === 1); };
  const add = (map, color, points, closed) => {
    points = points.filter(p => Number.isFinite(p[0]) && Number.isFinite(p[1]));
    if (points.length < 2) return;
    points.forEach(grow);
    if (!map.has(color)) map.set(color, []);
    map.get(color).push({ points, closed });
  };
  // `place`: from the entity's coordinates to those of the page.
  const draw = (e, place, inLayer, outer, depth) => {
    if (++count > LIMIT || e.visible === false) return;
    const layer = !e.layer || e.layer === '0' ? inLayer || '0' : e.layer;
    if (hidden(layer)) return;
    const color = colorOf(e, layer, outer);
    if (e.type === 'INSERT' || (e.type === 'DIMENSION' && blocks.has(e.block))) {
      const block = blocks.get(e.block);
      if (!block || depth > 12) return;
      const insert = e.type === 'INSERT', angle = insert ? (e.rotation || 0) * Math.PI / 180 : 0, cos = Math.cos(angle), sin = Math.sin(angle), sx = insert ? e.scaleX || 1 : 1, sy = insert ? e.scaleY || 1 : 1;
      const rows = Math.min(e.rowCount || 1, 500), columns = Math.min(e.columnCount || 1, 500), mirror = insert && e.extrusionZ === -1 ? -1 : 1;
      for (let r = 0; r < rows; r++) for (let n = 0; n < columns; n++) {
        const inner = ([x, y]) => {
          const a = (x - (block.x || 0)) * sx + n * (e.columnSpacing || 0), b = (y - (block.y || 0)) * sy + r * (e.rowSpacing || 0);
          return place([mirror * (a * cos - b * sin + (insert ? e.x || 0 : 0)), a * sin + b * cos + (insert ? e.y || 0 : 0)]);
        };
        for (const child of block.entities || []) draw(child, inner, layer, color, depth + 1);
      }
      (e.attribs || []).forEach(a => draw(a, place, layer, color, depth + 1));
      return;
    }
    if (e.type === 'TEXT' || e.type === 'MTEXT' || e.type === 'ATTRIB') {
      const t = e.type === 'ATTRIB' ? { ...e, ...e.text } : e, height = t.textHeight || t.nominalTextHeight || 1, m = e.type === 'MTEXT';
      const words = dxfText(t).split('\n');
      if (!words.join('').trim()) return;
      const angle = m && t.xAxisX !== undefined ? Math.atan2(t.xAxisY || 0, t.xAxisX) : (t.rotation || 0) * Math.PI / 180;
      const moved = !m && (t.hAlign || t.vAlign) && Number.isFinite(t.x2) && Number.isFinite(t.y2);
      const from = moved ? [t.x2, t.y2] : [t.x || 0, t.y || 0], at = place(from), end = place([from[0] + Math.cos(angle) * height, from[1] + Math.sin(angle) * height]);
      const size = Math.hypot(end[0] - at[0], end[1] - at[1]), column = m ? ((t.attachmentPoint || 1) - 1) % 3 : t.hAlign === 1 || t.hAlign === 4 ? 1 : t.hAlign === 2 ? 2 : 0, line = m ? Math.floor(((t.attachmentPoint || 1) - 1) / 3) : null;
      const turn = Math.atan2(end[1] - at[1], end[0] - at[0]), wide = Math.max(...words.map(w => w.length)) * size * .8, tall = size * (1 + (words.length - 1) * 1.6);
      // The first line's foot below the point.
      const down = m ? [size, size - tall / 2, size - tall][line] : t.vAlign === 3 ? size : t.vAlign === 2 ? size / 2 : 0;
      texts.push({ at, size, turn, column, down, words, color });
      for (const x of [-column / 2 * wide, (1 - column / 2) * wide]) for (const y of [size - down, size - down - tall]) grow([at[0] + x * Math.cos(turn) - y * Math.sin(turn), at[1] + x * Math.sin(turn) + y * Math.cos(turn)]);
      return;
    }
    if (e.type === 'SOLID' || e.type === 'TRACE' || e.type === '3DFACE') {
      const p = (e.corners || e.vertices || []).filter(Boolean).map(v => [v.x, v.y]), face = e.type === '3DFACE';
      if (p.length > 2) add(face ? lines : fills, color, (p.length > 3 && !face ? [p[0], p[1], p[3], p[2]] : p).map(place), true);
      return;
    }
    if (e.type === 'HATCH') {
      for (const loop of e.boundary?.loops || []) {
        const points = [];
        for (const part of loop.entities || []) {
          if (part.points) {
            const v = part.points.map(q => ({ x: q.x, y: q.y, bulge: q.bulge }));
            if (v.length) points.push(...entityToPolyline({ type: 'LWPOLYLINE', vertices: v, closed: true }));
          } else if (part.type === 'LINE') points.push([part.start.x, part.start.y], [part.end.x, part.end.y]);
          else if (part.center && part.radius) {
            const s = part.counterClockWise === false ? -1 : 1, a = part.startAngle * Math.PI / 180, b = part.endAngle * Math.PI / 180;
            for (let i = 0; i <= 32; i++) { const at = s * (a + (b - a) * i / 32); points.push([part.center.x + part.radius * Math.cos(at), part.center.y + part.radius * Math.sin(at)]); }
          }
        }
        if (points.length > 2) add(fills, color + (e.fillType === 'SOLID' ? '' : '|light'), points.map(place), true);
      }
      return;
    }
    if (e.type === 'POINT') {
      if (/^defpoints$/i.test(layer) || /^defpoints$/i.test(e.layer || '')) return; // helpers of dimensions
      const p = place([e.x, e.y]);
      if (!p.every(Number.isFinite)) return;
      grow(p);
      if (!points.has(color)) points.set(color, []);
      points.get(color).push(p);
      return;
    }
    if (!['LINE', 'LWPOLYLINE', 'POLYLINE', 'CIRCLE', 'ARC', 'ELLIPSE', 'SPLINE'].includes(e.type)) return;
    // The library adds the first point again to closed lines.
    let line = [];
    try { line = entityToPolyline(e.vertices ? { ...e, vertices: [...e.vertices] } : e) || []; } catch {}
    add(lines, color, line.map(place), false);
  };
  console.warn = () => {}; // the library reports each entity it does not know
  try {
    const all = drawing.entities || [], model = all.filter(e => !e.paperSpace);
    for (const e of model.length ? model : all) draw(e, p => p, '', null, 0);
  } finally { console.warn = quiet; }
  if (!Number.isFinite(box[0])) throw new Error(cut ? 'This DXF file is damaged or incomplete.' : 'This DXF file has no shapes to show.');
  const w = box[2] - box[0], h = box[3] - box[1], scale = 1000 / (Math.max(w, h) || 1), pad = 20;
  const X = (x) => +((x - box[0]) * scale + pad).toFixed(2), Y = (y) => +((box[3] - y) * scale + pad).toFixed(2);
  const path = (list) => list.map(({ points, closed }) => 'M' + points.map(p => `${X(p[0])} ${Y(p[1])}`).join('L') + (closed ? 'Z' : '')).join('');
  const escape = (s) => s.replace(/[&<>"]/g, ch => `&#${ch.charCodeAt(0)};`);
  let out = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${(w * scale + 2 * pad).toFixed(1)} ${(h * scale + 2 * pad).toFixed(1)}">`;
  for (const [key, list] of fills) { const [color, light] = key.split('|'); out += `<path d="${path(list)}" fill="${color}" fill-rule="evenodd" fill-opacity="${light ? .18 : .85}"/>`; }
  for (const [color, list] of lines) out += `<path d="${path(list)}" fill="none" stroke="${color}" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round" vector-effect="non-scaling-stroke"/>`;
  for (const [color, list] of points) out += `<path d="${list.map(p => `M${X(p[0])} ${Y(p[1])}h.01`).join('')}" fill="none" stroke="${color}" stroke-width="4" stroke-linecap="round" vector-effect="non-scaling-stroke"/>`;
  for (const t of texts) {
    const size = t.size * scale * 1.35, x = X(t.at[0]), y = Y(t.at[1]);
    if (size < .3) continue;
    out += `<text transform="translate(${x} ${y}) rotate(${(-t.turn * 180 / Math.PI).toFixed(2)})" font-family="system-ui, sans-serif" font-size="${size.toFixed(2)}" fill="${t.color}" text-anchor="${['start', 'middle', 'end'][t.column]}">` + t.words.map((line, i) => `<tspan x="0" y="${((t.down + i * t.size * 1.6) * scale).toFixed(2)}">${escape(line)}</tspan>`).join('') + '</text>';
  }
  return out + '</svg>';
}
