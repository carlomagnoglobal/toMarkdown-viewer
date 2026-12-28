// Tools for text formats: web archives (MHT), XML, JSON and outlines of code.
// Pure functions, apart from `xmlTree`, which builds the XML tree view.

// ---- Web archives: a mail message with a page and its pictures ----
// Offsets refer to `raw`, so everything but the page stays as it is on saving.
function parseMht(raw) {
  const parts = [];
  (function read(start, end, depth) {
    const blank = raw.slice(start, end).search(/^\n|\n\n/);
    if (blank < 0) return;
    const headEnd = start + blank, bodyStart = headEnd + (raw[headEnd + 1] === '\n' ? 2 : 1);
    const headers = {};
    for (const line of raw.slice(start, headEnd).replace(/\n[ \t]+/g, ' ').split('\n')) {
      const colon = line.indexOf(':');
      if (colon > 0) headers[line.slice(0, colon).trim().toLowerCase()] = line.slice(colon + 1).trim();
    }
    const type = headers['content-type'] || 'text/plain';
    const boundary = /boundary\s*=\s*(?:"([^"]+)"|([^\s;]+))/i.exec(type);
    if (/^multipart\//i.test(type) && boundary && depth < 5) {
      const mark = '--' + (boundary[1] || boundary[2]);
      let from = -1;
      for (let at = raw.indexOf(mark, bodyStart); at >= 0 && at < end; at = raw.indexOf(mark, at + mark.length)) {
        if (at > 0 && raw[at - 1] !== '\n') continue;
        if (from >= 0) read(from, at - 1, depth + 1);
        const lineEnd = raw.indexOf('\n', at);
        if (raw.startsWith('--', at + mark.length) || lineEnd < 0) return;
        from = lineEnd + 1;
      }
      if (from >= 0) read(from, end, depth + 1); // cut off file
      return;
    }
    parts.push({
      start, headEnd, bodyStart, end, type: type.split(';')[0].trim().toLowerCase(),
      charset: /charset\s*=\s*"?([^\s";]+)/i.exec(type)?.[1] || 'utf-8',
      encoding: (headers['content-transfer-encoding'] || '7bit').toLowerCase(),
      location: headers['content-location'] || '', id: (headers['content-id'] || '').replace(/^<|>$/g, ''),
    });
  })(0, raw.length, 0);
  return { parts, page: parts.find(p => p.type === 'text/html' || p.type === 'application/xhtml+xml') };
}
function mhtBytes(raw, part) {
  const body = raw.slice(part.bodyStart, part.end);
  if (part.encoding === 'base64') {
    try { return Uint8Array.from(atob(body.replace(/[^A-Za-z0-9+/]/g, '')), c => c.charCodeAt(0)); } catch { return new Uint8Array(); }
  }
  const bytes = new TextEncoder().encode(body);
  if (part.encoding !== 'quoted-printable') return bytes;
  const out = [];
  for (let i = 0; i < bytes.length; i++) {
    if (bytes[i] !== 61) { out.push(bytes[i]); continue; }
    if (bytes[i + 1] === 10) { i++; continue; }
    const hex = String.fromCharCode(bytes[i + 1], bytes[i + 2]);
    if (/^[0-9a-f]{2}$/i.test(hex)) { out.push(parseInt(hex, 16)); i += 2; } else out.push(61);
  }
  return new Uint8Array(out);
}
function mhtText(raw, part) {
  const encoded = part.encoding === 'base64' || part.encoding === 'quoted-printable';
  let decoder;
  // Unencoded text was decoded with the file.
  try { decoder = new TextDecoder(encoded ? part.charset : 'utf-8'); } catch { decoder = new TextDecoder(); }
  return decoder.decode(mhtBytes(raw, part)).replace(/\r\n/g, '\n');
}
// The page's HTML, or null.
function mhtPage(raw) {
  const { page } = parseMht(raw);
  return page ? mhtText(raw, page) : null;
}
// `raw` with the page replaced by `html`.
function mhtWithPage(raw, html) {
  const { page } = parseMht(raw);
  if (!page) throw new Error('This web archive contains no page');
  let head = raw.slice(page.start, page.headEnd), body = html;
  if (!/^[\x00-\x7f]*$/.test(html) || page.encoding === 'quoted-printable' || page.encoding === 'base64') {
    body = quotedPrintable(html);
    const encoding = 'Content-Transfer-Encoding: quoted-printable';
    head = /^content-transfer-encoding:/im.test(head) ? head.replace(/^content-transfer-encoding:.*$/im, encoding) : head + '\n' + encoding;
    head = head.replace(/^content-type:.*(\n[ \t].*)*/im, `Content-Type: ${page.type}; charset="utf-8"`);
  }
  return raw.slice(0, page.start) + head + '\n\n' + body + raw.slice(page.end);
}
function quotedPrintable(text) {
  const hex = (b) => '=' + b.toString(16).toUpperCase().padStart(2, '0');
  return text.split('\n').map(line => {
    const bytes = new TextEncoder().encode(line);
    let out = '', width = 0;
    bytes.forEach((b, i) => {
      const last = i === bytes.length - 1;
      const code = (b >= 33 && b <= 126 && b !== 61) || ((b === 32 || b === 9) && !last) ? String.fromCharCode(b) : hex(b);
      if (width + code.length > 75) { out += '=\n'; width = 0; }
      out += code;
      width += code.length;
    });
    return out;
  }).join('\n');
}
// The page with the archive's pictures and styles put in as data: links.
// `links` maps each of those back to what the page said.
function mhtInline(raw, html) {
  const { parts, page } = parseMht(raw), links = new Map(), known = new Map();
  for (const part of parts) {
    if (part === page) continue;
    if (part.id) known.set('cid:' + part.id, part);
    if (part.location) known.set(part.location, part);
  }
  const data = (part, depth) => {
    if (!part.data) {
      let bytes = mhtBytes(raw, part);
      if (part.type === 'text/css' && depth < 3) bytes = new TextEncoder().encode(replaceLinks(mhtText(raw, part), part.location, depth + 1, null));
      let text = '';
      for (let i = 0; i < bytes.length; i += 8192) text += String.fromCharCode(...bytes.subarray(i, i + 8192));
      part.data = `data:${part.type}${part.type.startsWith('text/') ? ';charset=utf-8' : ''};base64,${btoa(text)}`;
    }
    return part.data;
  };
  const find = (link, base) => {
    link = link.replace(/&amp;/g, '&').trim();
    if (known.has(link)) return known.get(link);
    try { return known.get(new URL(link, base).href); } catch { return null; }
  };
  function replaceLinks(text, base, depth, back) {
    const swap = (link) => {
      const part = find(link, base || page.location);
      if (!part) return link;
      const url = data(part, depth);
      if (back && !back.has(url)) back.set(url, link);
      return url;
    };
    if (back) text = text.replace(/(\s(?:src|href|background|poster)\s*=\s*)(?:"([^"]*)"|'([^']*)')/gi, (all, name, a, b) => {
      const link = a ?? b, url = swap(link);
      return url === link ? all : `${name}"${url}"`;
    });
    return text.replace(/url\(\s*(["']?)([^"')]+)\1\s*\)/gi, (all, quote, link) => {
      const url = swap(link);
      return url === link ? all : `url(${quote}${url}${quote})`;
    });
  }
  return { html: page ? replaceLinks(html, page.location, 0, links) : html, links };
}

// ---- XML ----
// { line, message } of the first mistake, or null.
function xmlError(source) {
  const error = new DOMParser().parseFromString(source, 'application/xml').querySelector('parsererror');
  if (!error) return null;
  const text = error.textContent, at = /line (\d+)[^:]*:\s*([^\n]*)/i.exec(text);
  return { line: at ? +at[1] : 1, message: (at ? at[2] : text).split('Below is a rendering')[0].trim() };
}
// Indent XML by its own tokens, so entities, quotes and the DTD stay as
// written. Elements that mix text and tags are left as they are, and those that
// `inline` finds by their parts.
function formatXml(source, unit = '  ', inline = () => false) {
  const tokens = source.match(/<!--[\s\S]*?-->|<!\[CDATA\[[\s\S]*?\]\]>|<\?[\s\S]*?\?>|<!DOCTYPE(?:"[^"]*"|'[^']*'|\[(?:<!--[\s\S]*?-->|"[^"]*"|'[^']*'|[^\]])*\]|[^>"'[])*>|<(?:"[^"]*"|'[^']*'|[^>"'])*>|[^<]+/g) || [];
  let i = 0;
  const children = () => {
    const out = [];
    while (i < tokens.length && !tokens[i].startsWith('</')) {
      const open = tokens[i++];
      if (!/^<[^!?]/.test(open) || open.endsWith('/>')) { out.push({ raw: open, text: open[0] !== '<' || open.startsWith('<![CDATA[') }); continue; }
      const inside = children(), close = tokens[i++] || '';
      out.push({ open, inside, close, raw: open + inside.map(c => c.raw).join('') + close });
    }
    return out;
  };
  const print = (nodes, depth) => nodes.filter(n => !n.text || n.raw.trim()).map(n => {
    const pad = unit.repeat(depth);
    const keep = !n.inside || n.inside.some(c => c.text && c.raw.trim()) || inline(n.inside) || /\sxml:space\s*=\s*["']preserve/.test(n.open);
    if (keep) return pad + n.raw.trim();
    const inner = print(n.inside, depth + 1);
    return pad + n.open + (inner ? '\n' + inner + '\n' + pad : '') + n.close;
  }).join('\n');
  return print(children(), 0) + '\n';
}
// Names on the left and values on the right, as in XML Notepad. Branches are
// filled when they open.
function xmlTree(source) {
  const doc = new DOMParser().parseFromString(source, 'application/xml');
  const tree = document.createElement('div');
  tree.className = 'xml-tree';
  const row = (depth, kind, name, value) => {
    const el = document.createElement('div');
    el.className = 'xml-row ' + kind;
    el.innerHTML = '<span class="xml-name"></span><span class="xml-value"></span>';
    el.firstChild.style.paddingLeft = 20 + depth * 16 + 'px';
    el.firstChild.textContent = name;
    el.lastChild.textContent = value;
    return el;
  };
  const add = (box, node, depth) => {
    if (node.nodeType === 3 || node.nodeType === 4) { if (node.data.trim()) box.append(row(depth, 'text', node.nodeType === 4 ? '#cdata' : '#text', node.data.trim())); return; }
    if (node.nodeType === 8) { box.append(row(depth, 'comment', '#comment', node.data.trim())); return; }
    if (node.nodeType === 7) { box.append(row(depth, 'comment', '?' + node.target, node.data)); return; }
    if (node.nodeType === 10) { box.append(row(depth, 'comment', '#doctype', [node.name, node.publicId, node.systemId].filter(Boolean).join(' '))); return; }
    if (node.nodeType !== 1) return;
    const leaf = !node.children.length && [...node.childNodes].every(c => c.nodeType === 3 || c.nodeType === 4);
    const el = row(depth, 'element', node.nodeName, leaf ? node.textContent.trim() : '');
    box.append(el);
    if (leaf && !node.attributes.length) return;
    const inside = document.createElement('div');
    inside.hidden = true;
    el.classList.add('branch');
    el.tabIndex = 0;
    el.toggle = (open = inside.hidden) => {
      if (open && !inside.childNodes.length) {
        for (const a of node.attributes) inside.append(row(depth + 1, 'attribute', a.name, a.value));
        if (!leaf) node.childNodes.forEach(c => add(inside, c, depth + 1));
      }
      inside.hidden = !open;
      el.classList.toggle('open', open);
    };
    box.append(inside);
    if (depth < 2) el.toggle(true);
  };
  doc.childNodes.forEach(n => add(tree, n, 0));
  const toggle = (e) => e.target.closest('.branch')?.toggle();
  tree.addEventListener('click', toggle);
  tree.addEventListener('keydown', (e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); toggle(e); } });
  return tree;
}

// ---- Code ----
// Indent JSON by its own tokens: numbers and repeated keys stay as written.
function formatJson(source, unit = '  ') {
  JSON.parse(source); // throws with the reason
  let depth = 0, out = '';
  const tokens = source.match(/"(?:\\.|[^"\\])*"|[{}[\],:]|[^\s{}[\],:"]+/g) || [];
  const line = () => '\n' + unit.repeat(depth);
  tokens.forEach((t, i) => {
    if (t === '{' || t === '[') {
      out += t;
      if (!/^[}\]]$/.test(tokens[i + 1])) { depth++; out += line(); }
    } else if (t === '}' || t === ']') {
      if (!/^[{[]$/.test(tokens[i - 1])) { depth--; out += line(); }
      out += t;
    } else out += t === ',' ? ',' + line() : t === ':' ? ': ' : t;
  });
  return out + '\n';
}
// Definitions in a file, as [{ line, label }]. Goes by line patterns, so it
// works for many languages without a parser for each.
const OUTLINES = {
  latex: /^\s*\\(?:part|chapter|(?:sub)*section|(?:sub)?paragraph|(?:re)?newcommand|def|newenvironment|begin\{(?:figure|table|document|abstract)\})\*?.*/,
  bibtex: /^\s*@\w+\s*\{.*/,
  css: /^[^\s{}/*][^{}]*\{.*/,
  sql: /^\s*(?:create|alter|with)\b.*|^\s*(?:procedure|function|package)\b.*/i,
  yaml: /^[\w."'-]+\s*:.*/,
  json: /^(?: {2}| {4}|\t)"[^"]*"\s*:.*/,
  sh: /^\s*(?:function\s+[\w:-]+|[\w:-]+\s*\(\)).*/,
  code: /^\s*(?:(?:export|default|public|private|protected|internal|static|async|pub(?:\([^)]*\))?|unsafe|abstract|final|const|virtual|override|inline|extern|partial|sealed|open|data)\s+)*(?:function\*?|def|class|fn|func|fun|struct|enum|union|trait|impl|interface|record|module|namespace|mod|sub|type|macro_rules!)\b[\s(*<]*[\w$~].*/i,
  call: /^(?!\s*(?:if|for|while|switch|return|else|catch|do|try|new|throw|await|assert|using|lock|synchronized)\b)(?: {2}| {4}|\t)?[A-Za-z_][\w:<>,[\]&*\s~]*\s[*&]*[\w:~]+\s*\([^;=]*\)?[^;=]*$/,
};
const OUTLINE_TYPES = {
  latex: ['tex', 'sty', 'cls', 'ltx', 'dtx'], bibtex: ['bib'], css: ['css', 'scss', 'less'], sql: ['sql', 'pkb', 'pks', 'pls'],
  yaml: ['yaml', 'yml'], json: ['json', 'jsonc'], sh: ['sh', 'bash', 'zsh'],
};
const CALL_TYPES = ['c', 'cc', 'cpp', 'cxx', 'h', 'hpp', 'java', 'cs', 'kt', 'ino', 'php', 'm', 'mm'];
function codeOutline(text, ext) {
  const kind = Object.keys(OUTLINE_TYPES).find(k => OUTLINE_TYPES[k].includes(ext)) || 'code';
  const patterns = [OUTLINES[kind], ...(CALL_TYPES.includes(ext) ? [OUTLINES.call] : [])];
  const found = [];
  text.split('\n').forEach((line, i) => {
    // Lines ending in ";" are declarations, except where that is the syntax.
    if (kind === 'code' && /;\s*$/.test(line) && !line.includes('{')) return;
    if (line.length < 500 && !/^\s*(?:\/\/|\*|#(?!!)|--)/.test(line) && patterns.some(p => p.test(line)))
      found.push({ line: i + 1, label: (kind === 'latex' && line.match(/\\[a-zA-Z]+\*?\s*(?:\{(?:[^{}]|\{[^{}]*\})*\})?/)?.[0] || line).trim().replace(/\s*[{(:]?\s*$/, '').slice(0, 90) });
  });
  return found;
}
