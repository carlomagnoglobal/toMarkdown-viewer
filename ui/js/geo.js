// GPX, KML, GML and WKT → the features that drawMap (diagrams.js) draws.
function xmlOf(source, type) {
  const doc = new DOMParser().parseFromString(source.trimStart(), 'text/xml');
  if (doc.querySelector('parsererror')) throw new Error(`This ${type} file is damaged or incomplete.`);
  return doc;
}
const kilometers = (line) => {
  const rad = Math.PI / 180;
  let sum = 0;
  for (let i = 1; i < line.length; i++) {
    const [a, b] = [line[i - 1], line[i]], h = Math.sin((b[1] - a[1]) * rad / 2) ** 2 + Math.cos(a[1] * rad) * Math.cos(b[1] * rad) * Math.sin((b[0] - a[0]) * rad / 2) ** 2;
    sum += 12742 * Math.asin(Math.min(1, Math.sqrt(h)));
  }
  return sum;
};
// What is worth reading about a place, in plain text.
function aboutPlace(properties, geometry) {
  const { coordinateProperties, styleUrl, styleHash, styleMapHash, icon, _gpxType, links, ...rest } = properties || {}, out = {};
  for (const [k, v] of Object.entries(rest)) {
    if (v === null || v === undefined || v === '' || /^(icon|label)-/.test(k)) continue;
    const text = typeof v === 'object' ? v.value ?? null : v;
    if (text !== null) out[k] = typeof text === 'string' && /<\w/.test(text) ? new DOMParser().parseFromString(text, 'text/html').body.textContent.trim().slice(0, 300) : text;
  }
  const lines = geometry?.type === 'LineString' ? [geometry.coordinates] : geometry?.type === 'MultiLineString' ? geometry.coordinates : [];
  if (lines.length) {
    out.length = `${lines.reduce((n, l) => n + kilometers(l), 0).toFixed(1)} km`;
    const heights = lines.flat().map(p => p[2]).filter(Number.isFinite);
    if (heights.some(h => h !== heights[0])) out.height = `${Math.round(heights.reduce((a, b) => Math.min(a, b)))} to ${Math.round(heights.reduce((a, b) => Math.max(a, b)))} m`;
  }
  return out;
}
async function readTracks(source, type) {
  await lib('togeojson', () => loadScript('togeojson/togeojson.umd.js'));
  const found = toGeoJSON[type](xmlOf(source, type.toUpperCase())).features;
  return found.flatMap(f => featuresOf({ ...f, properties: aboutPlace(f.properties, f.geometry) }));
}

// ---- Coordinate systems ----
// From meters on the ground (UTM) to degrees.
function fromUtm(zone, south, x, y) {
  const a = 6378137, e = .00669438, k = .9996, e2 = e / (1 - e), rad = 180 / Math.PI, m = (y - (south ? 1e7 : 0)) / k, mu = m / (a * (1 - e / 4 - 3 * e * e / 64 - 5 * e ** 3 / 256));
  const r = (1 - Math.sqrt(1 - e)) / (1 + Math.sqrt(1 - e)), p = mu + (1.5 * r - 27 * r ** 3 / 32) * Math.sin(2 * mu) + (21 * r * r / 16 - 55 * r ** 4 / 32) * Math.sin(4 * mu) + 151 * r ** 3 / 96 * Math.sin(6 * mu);
  const s = Math.sin(p), c = Math.cos(p), t = Math.tan(p) ** 2, w = e2 * c * c, n = a / Math.sqrt(1 - e * s * s), q = a * (1 - e) / (1 - e * s * s) ** 1.5, d = (x - 5e5) / (n * k);
  const lat = p - n * Math.tan(p) / q * (d * d / 2 - (5 + 3 * t + 10 * w - 4 * w * w - 9 * e2) * d ** 4 / 24 + (61 + 90 * t + 298 * w + 45 * t * t - 252 * e2 - 3 * w * w) * d ** 6 / 720);
  const lon = (d - (1 + 2 * t + w) * d ** 3 / 6 + (5 - 2 * w + 28 * t - 3 * w * w + 8 * e2 + 24 * t * t) * d ** 5 / 120) / c;
  return [lon * rad + zone * 6 - 183, lat * rad];
}
// EPSG code → a function to longitude and latitude; null when not known here.
function toDegrees(code) {
  if (!code || (code >= 4000 && code < 5000)) return (p) => p;
  if ([3857, 900913, 102100, 3785].includes(code)) return ([x, y, ...z]) => [x / 6378137 * 180 / Math.PI, Math.atan(Math.sinh(y / 6378137)) * 180 / Math.PI, ...z];
  const zone = code % 100, group = Math.floor(code / 100);
  if (zone >= 1 && zone <= 60 && [326, 327, 258, 269].includes(group)) return ([x, y, ...z]) => [...fromUtm(zone, group === 327, x, y), ...z];
  return null;
}
const mapCoordinates = (c, f) => typeof c[0] === 'number' ? f(c) : c.map(x => mapCoordinates(x, f));
const everyPoint = (c) => !c.length ? [] : typeof c[0] === 'number' ? [c] : c.flatMap(everyPoint);
// Degrees where possible; else as they are, on an empty sheet.
function placed(features, code) {
  const convert = toDegrees(code);
  const out = convert ? features.map(f => ({ ...f, geometry: { ...f.geometry, coordinates: mapCoordinates(f.geometry.coordinates, convert) } })) : features;
  if (!convert || out.some(f => everyPoint(f.geometry.coordinates).some(([x, y]) => Math.abs(x) > 360 || Math.abs(y) > 90.001))) { features.system = code ? `Coordinates in EPSG:${code}` : 'Coordinates of an unknown system'; return features; }
  return out;
}

// ---- WKT ----
function readWkt(source) {
  const tokens = source.replace(/^\s*(--|#).*$/gm, '').match(/[(),;]|[^\s(),;]+/g) || [];
  const damaged = () => new Error('This WKT text has a mistake, or its end is missing.');
  let at = 0, code = 0;
  const next = () => { if (at >= tokens.length) throw damaged(); return tokens[at++]; }, need = (t) => { if (next() !== t) throw damaged(); };
  const list = (read) => {
    if (/^empty$/i.test(tokens[at])) { at++; return []; }
    need('(');
    const out = [read()];
    for (;;) { const t = next(); if (t === ')') return out; if (t !== ',') throw damaged(); out.push(read()); }
  };
  const point = () => { const p = []; while (at < tokens.length && !/^[(),;]$/.test(tokens[at])) { const n = Number(next()); if (!Number.isFinite(n)) throw damaged(); p.push(n); } if (p.length < 2) throw damaged(); return p; };
  const points = () => list(point), rings = () => list(points);
  const geometry = () => {
    const word = /^([a-z]+?)(z|m|zm)?$/i.exec(next());
    if (!word) throw damaged();
    if (/^(z|m|zm)$/i.test(tokens[at])) at++;
    // Curves are drawn through their points.
    const line = () => { if (/^[a-z]/i.test(tokens[at]) && !/^empty$/i.test(tokens[at])) { const g = geometry(); return g.flatMap(x => x.type === 'LineString' ? x.coordinates : []); } return points(); };
    switch (word[1].toUpperCase()) {
      case 'POINT': return list(point).map(coordinates => ({ type: 'Point', coordinates }));
      case 'LINESTRING': case 'CIRCULARSTRING': return [{ type: 'LineString', coordinates: points() }];
      case 'COMPOUNDCURVE': return [{ type: 'LineString', coordinates: list(line).flat() }];
      case 'POLYGON': case 'TRIANGLE': return [{ type: 'Polygon', coordinates: rings() }];
      case 'CURVEPOLYGON': return [{ type: 'Polygon', coordinates: list(line) }];
      case 'MULTIPOINT': return [{ type: 'MultiPoint', coordinates: list(() => tokens[at] === '(' ? list(point)[0] : point()) }];
      case 'MULTILINESTRING': return [{ type: 'MultiLineString', coordinates: rings() }];
      case 'MULTICURVE': return [{ type: 'MultiLineString', coordinates: list(line) }];
      case 'MULTIPOLYGON': case 'POLYHEDRALSURFACE': case 'TIN': return [{ type: 'MultiPolygon', coordinates: list(rings) }];
      case 'GEOMETRYCOLLECTION': case 'MULTISURFACE': return list(geometry).flat();
      default: throw damaged();
    }
  };
  const out = [];
  while (at < tokens.length) {
    const srid = /^srid=(\d+)$/i.exec(tokens[at]);
    if (srid) { code = +srid[1]; at++; continue; }
    if (tokens[at] === ';' || tokens[at] === ',') { at++; continue; }
    out.push(...geometry().filter(g => g.coordinates.length).map(geometry => ({ geometry, properties: {} })));
  }
  return placed(out, code);
}

// ---- GML ----
function readGml(source) {
  const doc = xmlOf(source, 'GML'), all = [...doc.getElementsByTagName('*')], GEOMETRY = /^(Point|LineString|Curve|CompositeCurve|OrientableCurve|Polygon|Surface|CompositeSurface|OrientableSurface|PolyhedralSurface|LinearRing|Solid|MultiPoint|MultiLineString|MultiCurve|MultiPolygon|MultiSurface|MultiGeometry)$/;
  const kids = (e, name) => [...e.getElementsByTagName('*')].filter(x => x.localName === name);
  const system = (e) => { for (let x = e; x?.getAttribute; x = x.parentNode) if (x.getAttribute('srsName')) return x.getAttribute('srsName'); return kids(doc, 'Envelope').map(x => x.getAttribute('srsName')).find(Boolean) || ''; };
  const codeOf = (srs) => /CRS84/i.test(srs) ? 4326 : +(/(\d{4,6})\D*$/.exec(srs)?.[1] || 0);
  // The order of latitude and longitude depends on how the system is named.
  const latitudeFirst = (srs, list) => {
    if (/CRS84/i.test(srs)) return false;
    const code = codeOf(srs);
    if (!srs) return list.every(p => Math.abs(p[0]) <= 90);
    return code >= 4000 && code < 5000 && /^urn:|\/def\/crs\//.test(srs);
  };
  const pointsOf = (e, srs) => {
    const out = [];
    for (const x of [e, ...e.getElementsByTagName('*')]) {
      if (x.localName === 'coordinates') { // GML 2: "x,y x,y"
        const comma = x.getAttribute('cs') || ',', space = x.getAttribute('ts') || ' ';
        out.push(...x.textContent.trim().split(space === ' ' ? /\s+/ : space).map(p => p.split(comma).map(Number)));
      } else if (x.localName === 'coord') out.push(['X', 'Y', 'Z'].map(n => kids(x, n)[0]).filter(Boolean).map(n => +n.textContent));
      else if (x.localName === 'pos' || x.localName === 'posList') {
        const n = x.textContent.trim().split(/\s+/).map(Number);
        let size = +x.getAttribute('srsDimension') || +e.getAttribute('srsDimension') || +e.closest?.('[srsDimension]')?.getAttribute('srsDimension') || (x.localName === 'pos' ? n.length : n.length % 2 ? 3 : 2);
        if (size < 2) size = 2;
        const list = Array.from({ length: Math.floor(n.length / size) }, (_, i) => n.slice(i * size, i * size + size));
        out.push(...(latitudeFirst(srs, list) ? list.map(([a, b, ...z]) => [b, a, ...z]) : list));
      }
    }
    return out.filter(p => p.length > 1 && p.every(Number.isFinite));
  };
  const geometries = (e) => {
    const srs = system(e), direct = (names) => { const found = []; const go = (x) => { for (const c of x.children) if (names.includes(c.localName)) found.push(c); else go(c); }; go(e); return found; };
    if (e.localName === 'Point') return pointsOf(e, srs).slice(0, 1).map(coordinates => ({ type: 'Point', coordinates }));
    if (e.localName === 'Polygon' || e.localName === 'PolygonPatch' || e.localName === 'Triangle' || e.localName === 'Rectangle') return [{ type: 'Polygon', coordinates: direct(['exterior', 'interior', 'outerBoundaryIs', 'innerBoundaryIs']).map(r => pointsOf(r, srs)) }];
    if (['LineString', 'Curve', 'LinearRing', 'OrientableCurve', 'CompositeCurve'].includes(e.localName)) return [{ type: 'LineString', coordinates: pointsOf(e, srs) }];
    return direct(['Point', 'LineString', 'Curve', 'CompositeCurve', 'OrientableCurve', 'Polygon', 'PolygonPatch', 'Triangle', 'Rectangle']).flatMap(geometries);
  };
  const inside = (e) => { for (let x = e.parentNode; x?.localName; x = x.parentNode) if (GEOMETRY.test(x.localName)) return true; return false; };
  const out = [], codes = new Set();
  for (const e of all) {
    if (!GEOMETRY.test(e.localName) || inside(e)) continue;
    // The feature it belongs to, and what is said about that.
    let feature = null;
    for (let x = e.parentNode; x?.localName; x = x.parentNode) if (/^(featureMembers?|member|cityObjectMember)$/.test(x.parentNode?.localName || '')) { feature = x; break; }
    const properties = {};
    for (const c of feature?.children || []) if (!c.children.length && c.textContent.trim()) properties[c.localName] = c.textContent.trim().slice(0, 200);
    if (feature && properties.name === undefined) { const key = Object.keys(properties).find(k => /name$/i.test(k)); if (key) properties.name = properties[key]; }
    codes.add(codeOf(system(e)));
    out.push(...geometries(e).filter(g => everyPoint(g.coordinates).length).map(geometry => ({ geometry, properties })));
  }
  return placed(out, [...codes].find(Boolean) || 0);
}
