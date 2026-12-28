// Documents other than Markdown and code: rich text (RTF) and web page
// editors, readers for PDF, e-books and comics, and the bars above every
// document. Loaded before the main script, whose functions it calls at run
// time (openFile, invoke, setViewMode, ...).

const richWrap = document.getElementById('rich-wrap');
const rtfPage = document.getElementById('rtf-editor');
const viewerWrap = document.getElementById('viewer-wrap');
const docBar = document.getElementById('doc-bar');
const htmlTabs = document.getElementById('html-tabs');

// ---- File types: how each extension opens ----
const BEHAVIORS = {
  auto: 'Automatic', markdown: 'Markdown note', text: 'Plain text (Notepad)', code: 'Code', xml: 'XML', latex: 'LaTeX source', tex: 'LaTeX page', doclang: 'DocLang page',
  wiki: 'Wiki page (MediaWiki)', html: 'Web page', rtf: 'Rich text document', word: 'Word or OpenDocument text', slides: 'Presentation', pdf: 'PDF', postscript: 'PostScript', dvi: 'DVI (TeX output)', djvu: 'DjVu', csv: 'Table of text (CSV, JSON Lines)',
  table: 'Spreadsheet or database', zip: 'Archive, package or program', data: 'Binary data (tree)', notebook: 'Notebook', media: 'Video or audio', playlist: 'Playlist', subtitle: 'Subtitles',
  diagram: 'Diagram, map, 3D model or sheet music', ebook: 'E-book', comic: 'Comic book', image: 'Image', font: 'Font', science: 'Scientific data', mail: 'E-mail', calendar: 'Calendar', contacts: 'Contacts', hex: 'Binary (hex)', external: 'Default app of the system',
};
const KNOWN_TYPES = {
  markdown: ['md', 'markdown'], wiki: ['wiki', 'wikitext', 'mediawiki', 'mw'], text: ['txt', 'text', 'log', 'nfo'], csv: ['csv', 'tsv', 'psv', 'jsonl', 'ndjson', 'json-seq', 'fwf', 'arff'],
  table: ['xlsx', 'xlsm', 'xlsb', 'xls', 'xltx', 'xltm', 'xlt', 'ods', 'ots', 'fods', 'numbers', 'parquet', 'orc', 'avro', 'arrow', 'arrows', 'feather', 'npy', 'npz', 'seq', 'sqlite', 'sqlite3', 'db', 'db3'], zip: ['zip', 'jar', 'war', 'apk', 'aab', 'ipa', 'whl', '7z', 'rar', 'tar', 'tgz', 'tbz2', 'txz', 'gz', 'bz2', 'xz', 'zst', 'lzma', 'cpio', 'deb', 'rpm', 'iso', 'msi', 'pkg', 'dmg', 'exe', 'dll', 'so', 'dylib', 'appimage', 'wasm'],
  data: ['cbor', 'msgpack', 'bson', 'pb', 'desc', 'pkl', 'pickle', 'ser'], notebook: ['ipynb'],
  media: ['mp4', 'm4v', 'mov', '3gp', 'webm', 'mkv', 'avi', 'mpeg', 'mpg', 'ogv', 'mp3', 'm4a', 'aac', 'ogg', 'oga', 'opus', 'flac', 'wav'], playlist: ['m3u', 'm3u8', 'pls'],
  subtitle: ['srt', 'vtt', 'ass', 'ssa', 'ttml', 'dfxp', 'itt', 'smi', 'sami', 'scc', 'sbv'],
  code: ('py js mjs cjs ts tsx jsx c h cpp cc cxx hpp cs java kt kts scala go rs swift rb php pl lua r jl dart ex exs erl hs clj lisp el '
    + 'sh bash zsh fish ps1 bat cmd sql pkb pks pls json jsonc yaml yml toml ini cfg conf env properties css scss less vue svelte '
    + 'gradle groovy cmake makefile dockerfile jenkinsfile tf proto graphql vb vbs asm diff patch ly abap ahk apex au3 forth hx m4 rexx vala wren astro ejs hbs handlebars liquid mustache pug ion ron json5 jsonld').split(' '),
  xml: ['xml', 'xsd', 'xsl', 'xslt', 'rss', 'atom', 'wsdl', 'plist', 'xaml', 'csproj', 'pom'],
  tex: ['tex', 'ltx', 'latex', 'bib'], latex: ['cls', 'sty', 'bst', 'dtx'], doclang: ['dclg', 'dclx'],
  diagram: ['mmd', 'mermaid', 'puml', 'plantuml', 'pu', 'iuml', 'wsd', 'gv', 'd2', 'excalidraw', 'geojson', 'topojson', 'gpx', 'kml', 'kmz', 'gml', 'wkt', 'stl', 'obj', 'gltf', 'glb', 'dae', 'fbx', '3ds', '3mf', 'ply', 'gcode', 'step', 'stp', 'iges', 'igs', 'dxf', 'abc', 'musicxml', 'mxl'],
  html: ['html', 'htm', 'xhtml', 'mht', 'mhtm', 'mhtml'], rtf: ['rtf'], word: ['doc', 'docx', 'docm', 'dot', 'dotx', 'dotm', 'odt', 'ott'],
  slides: ['ppt', 'pptx', 'pptm', 'pps', 'ppsx', 'ppsm', 'pot', 'potx', 'potm', 'odp', 'otp', 'fodp', 'key'],
  pdf: ['pdf'], postscript: ['ps', 'eps'], dvi: ['dvi'], djvu: ['djvu', 'djv'], ebook: ['epub', 'kepub', 'azw', 'azw3', 'kfx', 'mobi', 'prc', 'fb2', 'fbz', 'chm'],
  comic: ['cbz', 'cbr', 'cb7', 'cbt'], image: ['png', 'jpg', 'jpeg', 'gif', 'webp', 'svg', 'bmp', 'avif', 'ico', 'tif', 'tiff', 'jxl', 'psd', 'psb', 'heic', 'heif', 'blend'],
  font: ['ttf', 'otf', 'woff', 'woff2'], science: ['h5', 'hdf5', 'he5', 'nc', 'nc4', 'cdl', 'fits', 'fit', 'fts'],
  mail: ['eml', 'emlx', 'mbox', 'mbx', 'msg', 'oft'], calendar: ['ics', 'ical', 'ifb', 'vcs'], contacts: ['vcf', 'vcard'],
};
const knownType = (ext) => Object.keys(KNOWN_TYPES).find(b => KNOWN_TYPES[b].includes(ext));
const TEXT_KINDS = ['text', 'xml', 'latex', 'code'];
const TEXT_VIEWERS = ['csv', 'playlist', 'subtitle', 'mail', 'calendar', 'contacts']; // viewers of files that are text
let docSize = 0;
let docIsXml = false; // XML by its content
let docBehavior = 'auto'; // how the open document was opened
// 'text', 'xml', 'latex' or 'code' for documents shown as text.
function textKind() {
  if (TEXT_VIEWERS.includes(docKind)) return 'text';
  if (docKind !== 'code') return null;
  let type = docBehavior === 'auto' ? knownType(typeKey(currentFile)) : docBehavior;
  if (type === 'tex') type = 'latex'; // a file with only definitions has no page
  if (docIsXml && !TEXT_KINDS.includes(type)) type = 'xml'; // such as the text layer of a DjVu file
  return TEXT_KINDS.includes(type) ? type : 'code';
}
const isMht = () => docKind === 'html' && /^mht(m|ml)?$/.test(typeKey(currentFile));
// "a.kepub.epub" → "epub"; files without extension go by name.
function typeKey(path) {
  const name = path.split('/').pop().toLowerCase();
  return name.lastIndexOf('.') > 0 ? name.slice(name.lastIndexOf('.') + 1) : name;
}
function fileTypes() { try { return JSON.parse(localStorage.getItem('fileTypes') || '{}'); } catch { return {}; } }
const openOnceAs = new Map(); // path → behavior for the next open only
function behaviorFor(path) {
  const once = openOnceAs.get(path);
  openOnceAs.delete(path);
  return once || textFormats()[path] || fileTypes()[typeKey(path)] || 'auto';
}
// A .txt file can hold several formats. The app looks at its text; what the
// user chose for a file goes first.
const TEXT_FORMATS = { text: 'Plain text', markdown: 'Markdown', wiki: 'Wiki page', tex: 'LaTeX', csv: 'Table (CSV, TSV)' };
const isTxt = (path) => ['txt', 'text'].includes(typeKey(path));
function textFormats() { try { return JSON.parse(localStorage.getItem('textFormats') || '{}'); } catch { return {}; } }
function formatSelect() {
  const select = barSelect('What this text file holds', Object.entries(TEXT_FORMATS).map(([value, label]) => [value, 'As: ' + label]), async (value) => {
    const file = currentFile, all = Object.entries(textFormats()).filter(([path]) => path !== file);
    localStorage.setItem('textFormats', JSON.stringify(Object.fromEntries([...all.slice(-299), [file, value]])));
    if (!(await openFile(file, false))) { renderDocBar(); return; } // not saved, so still as before
    // Ready to edit, as notes open.
    if (docKind === 'markdown' && viewMode === 'read' && docEditable && currentFolder && liveDefaultOn()) await setViewMode('live');
  });
  select.value = docKind in TEXT_FORMATS ? docKind : 'text';
  return select;
}
const typesOverlay = document.getElementById('types-overlay');
function treeTypes() {
  const found = new Set();
  const visit = (nodes) => nodes.forEach(n => n.is_dir ? visit(n.children) : found.add(typeKey(n.path)));
  try { visit(JSON.parse(shownTree || '[]')); } catch {}
  return found;
}
function renderFileTypes() {
  const chosen = fileTypes(), filter = document.getElementById('types-filter').value.trim().toLowerCase().replace(/^\./, '');
  const all = new Set([...Object.keys(chosen), ...treeTypes(), ...Object.values(KNOWN_TYPES).flat()]);
  // A category's name finds all its types.
  const matches = (type) => type.includes(filter) || (BEHAVIORS[knownType(type)] || '').toLowerCase().includes(filter);
  const groups = new Map([['Other types in this vault', []], ...Object.keys(KNOWN_TYPES).map(b => [BEHAVIORS[b], []])]);
  const isCategory = Object.values(BEHAVIORS).some(label => label.toLowerCase().includes(filter));
  if (filter && !isCategory && !all.has(filter) && /^[\w+-]+$/.test(filter)) groups.get('Other types in this vault').push(filter);
  for (const type of [...all].sort()) if (matches(type)) groups.get(BEHAVIORS[knownType(type)] || 'Other types in this vault').push(type);
  const out = [];
  for (const [title, types] of groups) {
    if (!types.length) continue;
    const heading = document.createElement('div');
    heading.className = 'section-title';
    heading.textContent = title;
    out.push(heading, ...types.slice(0, 200).map(type => fileTypeRow(type, chosen)));
  }
  document.getElementById('types-list').replaceChildren(...out);
}
function fileTypeRow(type, chosen) {
  const row = document.createElement('label');
  row.className = 'type-row' + (chosen[type] ? ' changed' : '');
  const select = document.createElement('select');
  for (const [value, label] of Object.entries(BEHAVIORS))
    select.add(new Option(value === 'auto' ? `Automatic (${!isTxt(type) && BEHAVIORS[knownType(type)] || 'by content'})` : label, value));
  select.value = chosen[type] || 'auto';
  select.onchange = () => {
    const types = fileTypes();
    if (select.value === 'auto') delete types[type]; else types[type] = select.value;
    localStorage.setItem('fileTypes', JSON.stringify(types));
    row.classList.toggle('changed', select.value !== 'auto');
    if (currentFile && typeKey(currentFile) === type && select.value !== 'external') openFile(currentFile, false);
  };
  const name = document.createElement('span');
  name.textContent = '.' + type;
  row.append(name, select);
  return row;
}
function openFileTypes() {
  document.getElementById('types-filter').value = '';
  renderFileTypes();
  typesOverlay.classList.add('show');
  document.getElementById('types-filter').focus();
}
document.getElementById('types-filter').addEventListener('input', renderFileTypes);
document.getElementById('types-close').onclick = () => typesOverlay.classList.remove('show');
document.getElementById('types-reset').onclick = () => { localStorage.removeItem('fileTypes'); renderFileTypes(); };
typesOverlay.addEventListener('click', (e) => { if (e.target === typesOverlay) typesOverlay.classList.remove('show'); });
typesOverlay.addEventListener('keydown', (e) => { if (e.key === 'Escape') { e.stopPropagation(); typesOverlay.classList.remove('show'); } });

// ---- New files and copies ----
const NEW_FILES = {
  txt: ['New text document name', ''],
  xml: ['New XML document name', '<?xml version="1.0" encoding="UTF-8"?>\n<root>\n</root>\n'],
  rtf: ['New rich text document name', '{\\rtf1\\ansi\\ansicpg1252\\deff0{\\fonttbl{\\f0\\fswiss\\fcharset0 Arial;}}\n\\pard\\par\n}'],
  tex: ['New LaTeX document name', '\\documentclass{article}\n\\usepackage[utf8]{inputenc}\n\\usepackage{amsmath}\n\\usepackage{graphicx}\n\n\\title{Title}\n\\author{Author}\n\\date{\\today}\n\n\\begin{document}\n\\maketitle\n\n\\section{Introduction}\n\n\n\\end{document}\n'],
  dclg: ['New DocLang document name (end it in .dclx for a package that can hold pictures)', '<doclang xmlns="https://www.doclang.ai/ns/v0" version="0.12">\n  <heading level="1">Title</heading>\n  <text></text>\n</doclang>\n'],
  html: ['New web page name', '<!DOCTYPE html>\n<html>\n<head>\n<meta charset="utf-8">\n<title>New page</title>\n</head>\n<body>\n<p><br></p>\n</body>\n</html>\n'],
};
async function newDocument(ext, dir) {
  dir ||= currentFile?.startsWith(currentFolder + '/') ? currentFile.slice(0, currentFile.lastIndexOf('/')) : currentFolder;
  if (!dir) { showError('Open a vault folder first.'); return; }
  const name = await ask(NEW_FILES[ext][0]);
  if (!name) return;
  const path = `${dir}/${name.toLowerCase().endsWith('.' + ext) || (ext === 'dclg' && /\.dclx$/i.test(name)) ? name : name + '.' + ext}`;
  try {
    await invoke('new_file', { path, content: NEW_FILES[ext][1] });
    await refreshTree();
    if (await openFile(path)) await setViewMode('live');
  } catch (e) { showError(String(e)); }
}
// Save the text as a new file next to this one, and open that.
async function saveAs() {
  const dir = currentFile.slice(0, currentFile.lastIndexOf('/') + 1);
  const name = await ask('Save as (name in the same folder)', { value: currentFile.slice(dir.length) });
  if (!name) return;
  try {
    const content = viewMode === 'read' ? await invoke('read_source', { path: currentFile }) : currentEditText();
    await invoke('new_file', { path: dir + name, content });
    await refreshTree();
    await openInNewTab(dir + name);
  } catch (e) { showError(String(e)); }
}
async function duplicateFile(path = currentFile) {
  if (!path) { showError('Open a file first.'); return; }
  try {
    if (path === currentFile && !(await flushEdits())) return; // copy what is on screen
    const copy = await invoke('duplicate_file', { path });
    await refreshTree();
    await openInNewTab(copy);
    flashLive('duplicated');
  } catch (e) { showError(String(e)); }
}

// ---- Rich editing: RTF in a page, web pages in a frame ----
const RICH_KINDS = ['rtf', 'html'];
// { kind, doc, root, frame, head | parts, range, version } of the open editor.
let rich = null;
const backedUp = new Set(); // files whose original is already backed up
const PAGE_CSP = '<meta http-equiv="Content-Security-Policy" content="script-src \'none\'">';

// A page as text around its body. null: it cannot be edited visually.
function splitHtml(source) {
  if (/<\?(?!xml)|<%/.test(source)) return null; // PHP, ASP, templates
  const lower = source.toLowerCase();
  const doctype = source.match(/^\s*(<\?xml[^>]*\?>\s*)?(<!doctype[^>]*>)?/i)[0];
  const body = /<body\b[^>]*>/i.exec(source);
  let start = doctype.length, end = source.length;
  if (body) start = body.index + body[0].length;
  else if (/<(html|head)\b/i.test(source)) {
    start = lower.indexOf('</head>') + 7;
    if (start < 7) return null;
  }
  for (const tag of ['</html', '</body']) {
    const at = lower.lastIndexOf(tag);
    if (at >= start) end = at;
  }
  return { doctype, start, before: source.slice(0, start), body: source.slice(start, end), after: source.slice(end), implied: !body };
}
async function pageBase(path) {
  await invoke('allow_page_assets', { path });
  const dir = path.slice(0, path.lastIndexOf('/') + 1).split('/').map(encodeURIComponent).join('/');
  return `<base href="${window.__TAURI__.core.convertFileSrc('')}${dir}">`;
}
// Scripts never run while editing. allow-scripts is still needed: without it
// WebKit does not deliver events to the listeners added here.
async function loadHtmlFrame(source) {
  const path = currentFile;
  // Pages in archives bring their pictures along.
  const archive = isMht() ? mhtInline(source, viewText(source)) : null;
  const parts = splitHtml(archive ? archive.html : source);
  const base = archive ? '' : await pageBase(path);
  const frame = document.createElement('iframe');
  frame.setAttribute('sandbox', 'allow-same-origin allow-scripts');
  const { doctype } = parts;
  frame.srcdoc = doctype + PAGE_CSP + base + parts.before.slice(doctype.length)
    + (parts.implied ? '<body>' : '') + parts.body + '</body></html>';
  richWrap.querySelector('iframe')?.remove();
  richWrap.append(frame);
  // Not the load event: that waits for every picture.
  await new Promise(resolve => {
    const timer = setInterval(() => {
      const doc = frame.contentDocument;
      if (!frame.isConnected || (doc?.URL === 'about:srcdoc' && doc.readyState !== 'loading')) { clearInterval(timer); resolve(); }
    }, 15);
  });
  const doc = frame.contentDocument;
  if (!doc || path !== currentFile) return;
  doc.designMode = 'on';
  rich = { kind: 'html', doc, root: doc.body, frame, parts, links: archive?.links, range: null, version: 0 };
  doc.execCommand('defaultParagraphSeparator', false, 'p');
  doc.addEventListener('input', richChanged);
  doc.addEventListener('selectionchange', richSelection);
  doc.addEventListener('keydown', richKeydown);
  doc.addEventListener('keydown', forwardKey);
  doc.addEventListener('click', (e) => { if (e.target.closest?.('a')) e.preventDefault(); hideCtx(); });
}
function loadRtfPage({ html, head }) {
  rtfPage.innerHTML = html || '<p><br></p>';
  const font = head.fonts[head.default_font];
  rtfPage.style.fontFamily = font ? `'${font}', sans-serif` : 'Arial, sans-serif';
  rich = { kind: 'rtf', doc: document, root: rtfPage, head, range: null, version: 0 };
  document.execCommand('defaultParagraphSeparator', false, 'p');
}
// Show `source` in the rich editor.
async function richLoad(source, parsed) {
  if (docKind === 'rtf') loadRtfPage(parsed || await invoke('parse_rtf', { source }));
  else await loadHtmlFrame(source);
  rtfPage.hidden = docKind !== 'rtf';
  if (docKind === 'rtf') richWrap.querySelector('iframe')?.remove();
}
function richText() {
  if (!dirty) return baseText;
  if (rich.kind === 'rtf') return htmlToRtf(rich.root, rich.head);
  let html = rich.parts.before + rich.root.innerHTML + rich.parts.after;
  rich.links?.forEach((link, data) => { html = html.split(data).join(link); });
  return fileText(html);
}
// Web archives are edited as the page inside them. These turn a file's text
// into what the editors show, and back.
const viewText = (source) => isMht() ? mhtPage(source) ?? '' : source;
const fileText = (text) => isMht() ? mhtWithPage(baseText, text) : text;
const currentEditText = () => viewMode === 'rich' ? richText() : isMht() && !dirty ? baseText : fileText(editor.value);
// The file's text as saving compares it.
async function readDoc(path) {
  return docKind === 'rtf' ? (await invoke('read_rtf', { path })).source : invoke('read_source', { path });
}
async function backupOriginal(path) {
  if (backedUp.has(path)) return;
  try { await invoke('file_stamp', { path }); } catch { return; } // deleted
  localStorage.setItem('lastBackup', await invoke('backup_file', { path }));
  backedUp.add(path);
}
function richChanged() {
  if (!rich) return;
  if (rich.pendingSize) applyPendingSize();
  rich.version++;
  dirty = true;
  if (conflict) conflict.left = CONFLICT_SECONDS;
  clearTimeout(saveTimer);
  saveTimer = setTimeout(() => saveNow(true), 1200);
}
rtfPage.addEventListener('input', richChanged);
rtfPage.addEventListener('keydown', richKeydown);
rtfPage.addEventListener('click', (e) => { if (e.target.closest('a')) e.preventDefault(); });
document.addEventListener('selectionchange', () => { if (rich?.kind === 'rtf') richSelection(); });

// The selection is remembered: the bar's lists and prompts take the focus.
function richSelection() {
  const sel = rich?.doc.getSelection();
  if (!sel?.rangeCount || !rich.root.contains(sel.anchorNode)) return;
  rich.range = sel.getRangeAt(0).cloneRange();
  updateRichBar();
}
function richFocus() {
  if (rich.frame) rich.frame.contentWindow.focus(); else rich.root.focus();
  if (!rich.range) return;
  const sel = rich.doc.getSelection();
  sel.removeAllRanges();
  sel.addRange(rich.range);
}
function richExec(command, value = null, css = true) {
  if (viewMode !== 'rich' || !rich) return;
  richFocus();
  rich.doc.execCommand('styleWithCSS', false, css);
  rich.doc.execCommand(command, false, value);
  richSelection();
}
// execCommand only knows sizes 1-7: mark the text with 7, then replace it.
function setFontSizePt(points) {
  if (!rich) return;
  rich.pendingSize = points;
  richExec('fontSize', '7', false);
  applyPendingSize();
}
function applyPendingSize() {
  for (const font of rich.root.querySelectorAll('font[size="7"]')) {
    font.removeAttribute('size');
    font.style.fontSize = rich.pendingSize + 'pt';
  }
}
function richKeydown(e) {
  const mod = e.ctrlKey || e.metaKey, key = e.key.toLowerCase();
  if (e.code === 'Tab' && !mod && !e.altKey) {
    e.preventDefault();
    const inList = e.target.ownerDocument.getSelection().anchorNode?.parentElement?.closest('li');
    if (inList || e.shiftKey) richExec(e.shiftKey ? 'outdent' : 'indent');
    else if (rich.kind === 'rtf') richExec('insertText', '\t');
    else richExec('insertHTML', '&emsp;');
    return;
  }
  const command = mod && !e.altKey && !e.shiftKey && { b: 'bold', i: 'italic', u: 'underline' }[key];
  if (command) { e.preventDefault(); richExec(command); }
}
// Shortcuts of the app while a frame has the focus.
function forwardKey(e) {
  const shortcut = e.ctrlKey || e.metaKey || e.altKey || /^F\d/.test(e.key);
  if (e.defaultPrevented || !shortcut || (e.key.toLowerCase() === 'z' && !e.altKey)) return;
  const { key, code, ctrlKey, metaKey, altKey, shiftKey } = e;
  const copy = new KeyboardEvent('keydown', { key, code, ctrlKey, metaKey, altKey, shiftKey, bubbles: true, cancelable: true });
  if (!document.body.dispatchEvent(copy)) e.preventDefault();
}

async function insertRichLink() {
  const url = await ask('Link address', { value: 'https://' });
  if (!url) return;
  if (rich.range && !rich.range.collapsed) richExec('createLink', url);
  else richExec('insertHTML', `<a href="${escapeHtml(url)}">${escapeHtml(url)}</a>`);
}
async function insertRichTable() {
  const size = (await ask('Table size: rows x columns', { value: '3x3' }))?.match(/(\d+)\D+(\d+)/);
  if (!size) return;
  const [rows, columns] = [Math.min(+size[1], 100), Math.min(+size[2], 30)];
  const cell = `<td style="width:${Math.floor(100 / columns)}%"><p><br></p></td>`;
  const border = rich.kind === 'html' ? ' border="1" style="border-collapse:collapse;width:100%"' : '';
  richExec('insertHTML', `<table${border}><tbody>${`<tr>${cell.repeat(columns)}</tr>`.repeat(rows)}</tbody></table><p><br></p>`);
}
function relativePath(fromFile, to) {
  const a = fromFile.split('/').slice(0, -1), b = to.split('/');
  while (a.length && b.length > 1 && a[0] === b[0]) { a.shift(); b.shift(); }
  return [...a.map(() => '..'), ...b].map(encodeURIComponent).join('/');
}
async function insertRichPicture(path) {
  path ||= await invoke('pick_file');
  if (!path) return;
  try {
    if (rich.kind === 'html' && !isMht()) {
      await invoke('allow_page_assets', { path });
      richExec('insertHTML', `<img src="${escapeHtml(relativePath(currentFile, path))}" alt="">`);
      return;
    }
    // RTF stores PNG or JPEG data; other formats are converted. Archives
    // must hold their pictures too.
    const url = URL.createObjectURL(new Blob([await invoke('read_document', { path })], { type: /\.svg$/i.test(path) ? 'image/svg+xml' : '' }));
    const img = new Image();
    img.src = url;
    await img.decode();
    const width = Math.min(img.naturalWidth, 600), height = Math.round(img.naturalHeight * width / img.naturalWidth);
    const data = drawImage(img, /\.jpe?g$/i.test(path) ? 'image/jpeg' : 'image/png');
    URL.revokeObjectURL(url);
    richExec('insertHTML', `<img alt="" src="${data}" width="${width}" height="${height}">`);
  } catch (e) { showError('Could not insert the picture: ' + e); }
}
function drawImage(img, type) {
  const canvas = document.createElement('canvas');
  canvas.width = img.naturalWidth;
  canvas.height = img.naturalHeight;
  canvas.getContext('2d').drawImage(img, 0, 0);
  return canvas.toDataURL(type, 0.92);
}
async function editPageTitle() {
  const { parts } = rich, tag = /<title[^>]*>([\s\S]*?)<\/title>/i, old = parts.before.match(tag);
  const decode = document.createElement('textarea');
  decode.innerHTML = old?.[1] || '';
  const title = await ask('Page title', { value: decode.value.trim() });
  if (title === null || rich?.parts !== parts) return;
  const text = `<title>${escapeHtml(title)}</title>`;
  if (old) parts.before = parts.before.replace(tag, () => text);
  else if (/<head\b[^>]*>/i.test(parts.before)) parts.before = parts.before.replace(/<head\b[^>]*>/i, (h) => `${h}\n${text}`);
  else { showError('This page has no <head> section to put a title in.'); return; }
  richChanged();
}
// ---- HTML → RTF ----
function htmlToRtf(root, head) {
  const twips = (px) => Math.round((parseFloat(px) || 0) * 15);
  const fonts = new Map(Object.entries(head.fonts).map(([n, name]) => [name.toLowerCase(), +n]));
  let newFonts = '', nextFont = Math.max(0, ...Object.keys(head.fonts).map(n => +n + 1));
  const colors = head.colors.length ? [...head.colors] : [''];
  const generic = { serif: 'Times New Roman', 'sans-serif': 'Arial', monospace: 'Courier New', 'system-ui': 'Arial', '-apple-system': 'Arial' };
  const escape = (text) => [...text.replace(/\r/g, '')].map(c => {
    if (c === '\\' || c === '{' || c === '}') return '\\' + c;
    if (c === '\t') return '\\tab ';
    if (c === '\n') return '\\line ';
    if (c === '\u00a0') return '\\~';
    if (c >= ' ' && c < '\u007f') return c;
    return [...Array(c.length).keys()].map(i => { const u = c.charCodeAt(i); return `\\u${u > 32767 ? u - 65536 : u}?`; }).join('');
  }).join('');
  const font = (family) => {
    let name = family.split(',')[0].replace(/["']/g, '').trim();
    name = generic[name.toLowerCase()] || name || 'Arial';
    if (!fonts.has(name.toLowerCase())) {
      fonts.set(name.toLowerCase(), nextFont);
      newFonts += `{\\f${nextFont}\\fnil\\fcharset${name === 'Symbol' ? 2 : 0} ${escape(name.replace(/;/g, ''))};}`;
      nextFont++;
    }
    return fonts.get(name.toLowerCase());
  };
  const color = (css) => {
    const [r, g, b, a = 1] = (css.match(/[\d.]+/g) || []).map(Number);
    if (b === undefined || a === 0) return null;
    const hex = '#' + [r, g, b].map(v => Math.round(v).toString(16).padStart(2, '0')).join('');
    let i = colors.indexOf(hex);
    if (i < 0) i = colors.push(hex) - 1;
    return i;
  };
  const defaultFont = font(getComputedStyle(root).fontFamily);

  function run(text, el, block) {
    const cs = getComputedStyle(el);
    let line = '', back = null;
    for (let e = el; e && e !== block.parentElement; e = e.parentElement) {
      const s = getComputedStyle(e);
      if (!e.matches('a')) line += s.textDecorationLine + ' ';
      if (back === null && e !== root && !e.matches('td, th')) back = color(s.backgroundColor);
    }
    const script = el.closest('sup, sub'), sized = script && block.contains(script) ? script.parentElement : el;
    let codes = `\\f${font(cs.fontFamily)}\\fs${Math.round(parseFloat(getComputedStyle(sized).fontSize) * 1.5)}`;
    if (+cs.fontWeight >= 600) codes += '\\b';
    if (cs.fontStyle !== 'normal') codes += '\\i';
    if (line.includes('underline')) codes += '\\ul';
    if (line.includes('line-through')) codes += '\\strike';
    if (script) codes += script.matches('sup') ? '\\super' : '\\sub';
    const link = el.closest('a[href]');
    if (cs.color !== 'rgb(0, 0, 0)' && !link) codes += `\\cf${color(cs.color) ?? 0}`;
    if (back !== null) codes += `\\highlight${back}`;
    const rtf = `{${codes} ${escape(text)}}`;
    return link ? `{\\field{\\*\\fldinst{HYPERLINK "${escape(link.getAttribute('href').replace(/"/g, '%22'))}"}}{\\fldrslt${rtf}}}` : rtf;
  }

  function picture(img) {
    let data = img.src;
    try { if (!/^data:image\/(png|jpeg);base64,/.test(data)) data = drawImage(img, 'image/png'); } catch { return ''; }
    const [, type, base64] = data.match(/^data:image\/(png|jpeg);base64,(.*)$/s) || [];
    if (!base64) return '';
    const hex = Array.from(atob(base64), c => c.charCodeAt(0).toString(16).padStart(2, '0')).join('');
    return `{\\pict\\${type}blip\\picw${img.naturalWidth}\\pich${img.naturalHeight}\\picwgoal${twips(img.offsetWidth)}\\pichgoal${twips(img.offsetHeight)}\n${hex}}`;
  }

  function paragraphStart(block, inCell) {
    let codes = '\\pard' + (inCell ? '\\intbl' : '');
    const cs = getComputedStyle(block), li = block.closest('li');
    codes += { center: '\\qc', right: '\\qr', end: '\\qr', justify: '\\qj' }[cs.textAlign] || '';
    if (block !== root && !block.matches('td, th')) {
      const before = twips(cs.marginTop), after = twips(cs.marginBottom), right = twips(cs.marginRight);
      codes += (before ? `\\sb${before}` : '') + (after ? `\\sa${after}` : '') + (right ? `\\ri${right}` : '');
      if (/^[\d.]+$/.test(block.style.lineHeight)) codes += `\\sl${Math.round(block.style.lineHeight * 240)}\\slmult1`;
    }
    if (li && root.contains(li) && (li === block || li.firstElementChild === block)) {
      let level = 0;
      for (let e = li.parentElement; e && e !== root; e = e.parentElement) if (e.matches('ul, ol')) level++;
      const number = li.parentElement.matches('ol') ? [...li.parentElement.children].filter(c => c.matches('li')).indexOf(li) + 1 : 0;
      const indent = `\\fi-360\\li${720 * Math.max(level, 1)}`;
      return number
        ? `{\\pntext\\f${defaultFont} ${number}.\\tab}${codes}{\\*\\pn\\pnlvlbody\\pnstart1\\pnindent360\\pndec{\\pntxta.}}${indent} `
        : `{\\pntext\\f${font('Symbol')}\\'b7\\tab}${codes}{\\*\\pn\\pnlvlblt\\pnf${font('Symbol')}\\pnindent360{\\pntxtb\\'b7}}${indent} `;
    }
    let left = 0;
    for (let e = block; e && e !== root && !e.matches('td, th'); e = e.parentElement) {
      const s = getComputedStyle(e);
      left += parseFloat(s.marginLeft) + parseFloat(s.paddingLeft);
    }
    const first = twips(cs.textIndent);
    return codes + (left ? `\\li${twips(left)}` : '') + (first ? `\\fi${first}` : '') + ' ';
  }

  // Paragraphs (strings) and { raw } blocks inside `container`.
  function blocks(container, inCell) {
    const out = [];
    let block = container, open = null;
    const start = () => { open ??= paragraphStart(block, inCell); };
    const end = () => { if (open !== null) out.push(open); open = null; };
    const lastInBlock = (node) => {
      for (; node !== block; node = node.parentNode)
        for (let s = node.nextSibling; s; s = s.nextSibling)
          if (s.nodeType === 1 || (s.nodeType === 3 && s.data.trim())) return false;
      return true;
    };
    (function walk(parent) {
      for (const node of parent.childNodes) {
        if (node.nodeType === 3) {
          const pre = getComputedStyle(parent).whiteSpace.startsWith('pre');
          const text = pre ? node.data : node.data.replace(/\s+/g, ' ');
          if (!text || (open === null && !text.trim() && (!pre || parent === root || text.includes('\n')))) continue;
          start();
          open += run(text, parent, block);
        } else if (node.nodeType !== 1 || node.matches('script, style, meta, link')) continue;
        else if (node.dataset.rtf) { start(); open += node.dataset.rtf; }
        else if (node.matches('br')) { const last = lastInBlock(node); start(); if (!last) open += '\\line '; }
        else if (node.matches('img')) { start(); open += picture(node); }
        else if (node.matches('hr')) { end(); out.push({ raw: node.matches('.page-break') ? '\\page\n' : '\\pard\\brdrb\\brdrs\\brdrw10\\par\n' }); }
        else if (node.matches('table')) { end(); if (inCell) out.push(...[...node.querySelectorAll('td, th')].flatMap(c => blocks(c, true))); else out.push({ raw: table(node) }); }
        else if (/^(block|list-item|flow-root|flex|grid)/.test(getComputedStyle(node).display)) {
          end();
          const outer = block;
          block = node;
          walk(node);
          end();
          block = outer;
        } else walk(node);
      }
    })(container);
    end();
    return out;
  }
  const join = (list) => list.map(b => b.raw ?? b + '\\par\n').join('');

  function table(el) {
    const edge = el.matches('.borderless') ? '' : ['t', 'l', 'b', 'r'].map(s => `\\clbrdr${s}\\brdrs\\brdrw10`).join('');
    return [...el.rows].map(row => {
      let right = 0, defs = '\\trowd\\trgaph108', cells = '';
      for (const td of row.cells) {
        right += Math.max(twips(td.offsetWidth), 100);
        defs += `${edge}\\cellx${right}`;
        const list = blocks(td, true).map(b => b.raw ?? b);
        cells += (list.length ? list.join('\\par\n') : '\\pard\\intbl ') + '\\cell\n';
      }
      return `${defs}\n${cells}\\row\n`;
    }).join('') + '\\pard\n';
  }

  const body = join(blocks(root, false));
  const fontTable = (head.font_table ? head.font_table.slice(0, -1) : '{\\fonttbl') + newFonts + '}';
  const colorTable = `{\\colortbl ${colors.map(c => c ? `\\red${parseInt(c.slice(1, 3), 16)}\\green${parseInt(c.slice(3, 5), 16)}\\blue${parseInt(c.slice(5), 16)};` : ';').join('')}}`;
  return `{\\rtf1\\ansi\\ansicpg${head.codepage}\\deff${defaultFont}\\uc1${fontTable}\n${colorTable}\n{\\*\\generator toMarkdown Viewer;}${head.extra}\n${body}}\n`;
}

// ---- Readers ----
const VIEWER_KINDS = ['pdf', 'postscript', 'dvi', 'djvu', 'djvutext', 'latexpdf', 'word', 'slides', 'ebook', 'comic', 'html', 'csv', 'table', 'zip', 'data', 'media', 'playlist', 'subtitle', 'font', 'science', 'mail', 'calendar', 'contacts'];
let viewer = null; // { close, next?, prev?, bar } of the reader on screen
function closeViewer() {
  try { viewer?.close?.(); } catch (e) { console.warn(e); }
  viewer = null;
  viewerWrap.replaceChildren();
}
// Reading positions, for the 200 files read last.
function getPosition(path) { try { return JSON.parse(localStorage.getItem('positions') || '{}')[path]; } catch { return null; } }
function setPosition(path, value) {
  let all = {};
  try { all = JSON.parse(localStorage.getItem('positions') || '{}'); } catch {}
  delete all[path];
  all[path] = value;
  localStorage.setItem('positions', JSON.stringify(Object.fromEntries(Object.entries(all).slice(-200))));
}
const OFFICE_TABLES = ['numbers', 'fods']; // read by LibreOffice only
const CALIBRE_TYPES = ['kfx', 'chm']; // read by Calibre only
function foundText(text) {
  const found = document.createElement('div');
  found.className = 'found-text';
  found.innerHTML = '<p>This is the text found in it:</p><pre></pre>';
  found.lastChild.textContent = text;
  return found;
}

// Whether the first pages of a PDF are one plain color.
async function isBlank(pdf) {
  const canvas = document.createElement('canvas'), context = canvas.getContext('2d', { willReadFrequently: true });
  for (let n = 1; n <= Math.min(pdf.numPages, 5); n++) {
    const page = await pdf.getPage(n);
    const viewport = page.getViewport({ scale: 400 / page.getViewport({ scale: 1 }).width });
    canvas.width = viewport.width;
    canvas.height = viewport.height;
    await page.render({ canvasContext: context, viewport }).promise;
    const pixels = new Uint32Array(context.getImageData(0, 0, canvas.width, canvas.height).data.buffer);
    const plain = pixels[pixels.length >> 1];
    let other = 0;
    // The edges may be blended.
    for (let i = 0; i < pixels.length; i++) {
      const x = i % canvas.width, y = Math.floor(i / canvas.width);
      if (pixels[i] !== plain && x > 1 && y > 1 && x < canvas.width - 2 && y < canvas.height - 2 && ++other > 20) return false;
    }
  }
  return true;
}

async function openViewer(kind, path) {
  closeViewer();
  const mine = viewer = { close() {} };
  const current = () => viewer === mine;
  if (kind !== 'html') viewerWrap.innerHTML = `<div class="viewer-note">${['word', 'slides', 'latexpdf', 'djvu'].includes(kind) || [...CALIBRE_TYPES, ...OFFICE_TABLES].includes(typeKey(path)) ? 'Converting' : 'Opening'}…</div>`;
  try {
    const open = { pdf: openPdf, postscript: openPdf, dvi: openPdf, djvu: openPdf, djvutext: openDjvuText, latexpdf: openPdf, word: openPdf, slides: openPdf, ebook: openEbook, comic: openComic, html: openPreview, csv: openTable, table: openTable, zip: openArchive, data: openData, media: openMedia, playlist: openPlaylist, subtitle: openSubtitles, font: openFont, science: openScience, mail: openMail, calendar: openCalendar, contacts: openContacts }[kind];
    await open(path, mine, current, kind);
    if (kind === 'latexpdf') await readTexProblems(path);
    if (current() && ['ebook', 'comic'].includes(kind) && (mine.incomplete || await invoke('is_cut_off', { path })) && current()) {
      const warning = document.createElement('div');
      warning.className = 'incomplete-warning';
      warning.setAttribute('role', 'alert');
      warning.textContent = 'This file is incomplete: its end is missing. Only what is left of it is shown.';
      viewerWrap.prepend(warning);
    }
    if (current() && kind === 'slides' && await isBlank(mine.view.pdfDocument).catch(() => false)) {
      const { text } = await invoke('slides_rest', { path });
      if (text && current()) {
        const box = document.createElement('div');
        box.className = 'blank-slides';
        box.append('The slides of this file look blank, but they have text:', foundText(text));
        viewerWrap.prepend(box);
      }
    }
    if (current()) renderDocBar();
  } catch (e) {
    if (kind === 'latexpdf') await readTexProblems(path);
    const rest = !/not installed|password/.test(e) && (kind === 'slides' || typeKey(path) === 'numbers') ? await invoke('slides_rest', { path }).catch(() => null) : null;
    // Not for formats that are text themselves, or when a program is missing.
    const text = ['pdf', 'postscript', 'latexpdf', 'html', ...TEXT_VIEWERS].includes(kind) || typeKey(path) === 'fb2' || /^This (FITS|CDL) /.test(e?.message) && !/^This FITS file is damaged or incomplete\.$/.test(e.message) || rest?.text || rest?.preview.length || /not installed|password/.test(e) ? ''
      : await invoke('found_text', { path }).catch(() => '');
    if (!current()) return;
    closeViewer();
    viewerWrap.innerHTML = `<div class="viewer-note"><p></p><div class="binary-actions"><button>Open in default app</button><button>View as hex</button></div></div>`;
    viewerWrap.querySelector('p').textContent = /^This /.test(e) ? String(e) : `This file could not be opened: ${e?.message || e}`;
    if (text) {
      viewerWrap.firstChild.classList.add('with-text');
      const name = typeKey(path).toUpperCase();
      viewerWrap.querySelector('p').textContent = kind === 'dvi' ? 'This DVI file is damaged, so its pages cannot be shown.'
        : `This is not a real ${name} file. It has the name of one, but it only contains text.`;
      viewerWrap.append(foundText(text));
    } else if (rest?.text || rest?.preview.length) {
      viewerWrap.firstChild.classList.add('with-text');
      viewerWrap.querySelector('p').textContent = `This ${typeKey(path).toUpperCase()} file could not be converted; it may be damaged.`;
      if (rest.preview.length) {
        const found = document.createElement('div'), img = document.createElement('img');
        found.className = 'found-text';
        found.innerHTML = '<p>This is the preview saved in it:</p>';
        img.alt = 'Preview';
        img.src = URL.createObjectURL(new Blob([new Uint8Array(rest.preview)], { type: 'image/jpeg' }));
        img.onload = img.onerror = () => URL.revokeObjectURL(img.src);
        found.append(img);
        viewerWrap.append(found);
      }
      if (rest.text) viewerWrap.append(foundText(rest.text));
    }
    const [app, hex] = viewerWrap.querySelectorAll('button');
    app.onclick = () => invoke('open_external', { path }).catch(err => showError(String(err)));
    hex.onclick = () => { openOnceAs.set(path, 'hex'); openFile(path, false); };
    renderDocBar();
  }
}

// Rows come a page at a time, so large files open quickly.
const TABLE_PAGE = 500;
async function openTable(path, me, current) {
  let { sheet = 0, page = 1 } = getPosition(path) || {}, filter = '', asked = 0;
  const box = document.createElement('div');
  box.className = 'table-view';
  box.innerHTML = '<div class="table-scroll" tabindex="0"><table><thead></thead><tbody></tbody></table></div><div class="sheet-tabs" role="tablist"></div>';
  const [scroll, tabsBox] = box.children, [head, body] = scroll.firstChild.children;
  const load = async () => {
    const mine = ++asked;
    const read = () => invoke('read_table', { path, sheet, offset: (page - 1) * TABLE_PAGE, limit: TABLE_PAGE, filter });
    let t = await read();
    if (!t.rows.length && t.total && page > 1) { page = Math.ceil(t.total / TABLE_PAGE); t = await read(); } // now shorter
    if (!current() || mine !== asked) return;
    sheet = t.sheet;
    const row = (tag, first, cells) => {
      const tr = document.createElement('tr'), number = document.createElement('th');
      number.textContent = first;
      tr.append(number, ...cells.map(c => {
        const el = document.createElement(tag);
        if (tag === 'th') {
          el.textContent = c.name;
          if (c.kind) { const kind = document.createElement('small'); kind.textContent = c.kind; el.append(kind); }
        } else if (c === null) { if (t.columns.some(k => k.kind)) { el.textContent = 'NULL'; el.className = 'null'; } }
        else {
          el.textContent = c;
          if (/^\(?-?[^\p{L}\p{N}\s]{0,3}\s?-?\d[\d.,\s]*[^\p{L}\p{N}]{0,3}$/u.test(c)) el.className = 'number'; // also "$1.50", "2 €", "(3)"
          if (c.length > 40) el.title = c;
        }
        return el;
      }));
      return tr;
    };
    head.replaceChildren(row('th', '', t.columns));
    body.replaceChildren(...t.rows.map(([n, cells]) => row('td', n, cells)));
    if (!t.rows.length) body.innerHTML = `<tr><td class="null" colspan="${t.columns.length + 1}">${filter ? 'No row has this text' : 'No rows'}</td></tr>`;
    tabsBox.replaceChildren(...t.sheets.map((name, i) => {
      const b = document.createElement('button');
      b.textContent = name;
      b.setAttribute('role', 'tab');
      b.classList.toggle('active', i === sheet);
      b.onclick = () => { sheet = i; page = 1; show(); };
      return b;
    }));
    tabsBox.hidden = !t.sheets.length;
    scroll.scrollTop = 0;
    me.pages = Math.max(1, Math.ceil(t.total / TABLE_PAGE));
    me.note = `${t.total.toLocaleString()} ${filter ? 'matching rows' : t.total === 1 ? 'row' : 'rows'}`;
    setPosition(path, { sheet, page });
    renderDocBar();
  };
  const show = () => load().catch(e => showError(String(e)));
  await load();
  if (!current()) return;
  viewerWrap.replaceChildren(box);
  Object.assign(me, {
    page: () => page,
    go: (n) => { page = Math.max(1, Math.min(me.pages, n)); return show(); },
    find: async () => {
      const text = await ask('Show only rows with this text', { value: filter });
      if (!text) return;
      filter = text;
      page = 1;
      await show();
    },
    clearFilter: () => { filter = ''; page = 1; return show(); },
    filtered: () => !!filter,
  });
}

const AUDIO_TYPES = ['mp3', 'm4a', 'aac', 'ogg', 'oga', 'opus', 'flac', 'wav'];
const MEDIA_TYPES = { m4a: 'audio/mp4', mp3: 'audio/mpeg', opus: 'audio/ogg', oga: 'audio/ogg', mov: 'video/quicktime', m4v: 'video/mp4', mkv: 'video/x-matroska', avi: 'video/x-msvideo', mpg: 'video/mpeg', ogv: 'video/ogg', '3gp': 'video/3gpp' };
const playTime = (s) => { s = s < 1 ? Math.ceil(s) : Math.round(s); const two = (n) => String(n).padStart(2, '0'); return s >= 3600 ? `${Math.floor(s / 3600)}:${two(Math.floor(s / 60) % 60)}:${two(s % 60)}` : `${Math.floor(s / 60)}:${two(s % 60)}`; };
const NO_CODEC = 'This system has no codec for it, or it is damaged' + (/Linux/.test(navigator.userAgent) ? ' (on Ubuntu, more codecs: sudo apt install gstreamer1.0-plugins-bad gstreamer1.0-libav)' : '');
// A player that is ready to play, and how to put it away.
async function loadPlayer(path, current) {
  const type = typeKey(path), kind = AUDIO_TYPES.includes(type) ? 'audio' : 'video';
  const size = await invoke('media_check', { path });
  // WebKitGTK cannot stream from the app's own addresses, so files are loaded.
  if (size > 1 << 30) throw new Error('It is too large to play here. Use the default app');
  const bytes = await invoke('read_document', { path, convert: null });
  if (!current()) return null;
  const url = URL.createObjectURL(new Blob([bytes], { type: MEDIA_TYPES[type] || `${kind}/${type}` }));
  const player = document.createElement(kind);
  player.controls = true;
  const close = () => { player.onerror = null; player.pause(); player.removeAttribute('src'); player.load(); URL.revokeObjectURL(url); };
  let timer;
  try {
    await new Promise((done, fail) => {
      player.onloadedmetadata = done;
      player.onerror = () => fail(new Error(NO_CODEC));
      timer = setTimeout(() => fail(new Error('It could not be played')), 15000);
      player.src = url;
    });
  } catch (e) { close(); throw e; } finally { clearTimeout(timer); }
  if (!current()) { close(); return null; }
  player.onerror = null;
  // Of some sounds the length is known a little later.
  const about = () => [player.duration > 0 && Number.isFinite(player.duration) && playTime(player.duration), player.videoWidth && `${player.videoWidth} × ${player.videoHeight} px`].filter(Boolean).join(' · ');
  return { player, close, about };
}
async function openMedia(path, me, current) {
  const loaded = await loadPlayer(path, current);
  if (!loaded) return;
  me.close = loaded.close;
  me.note = loaded.about();
  const update = () => { if (current() && me.note !== loaded.about()) { me.note = loaded.about(); renderDocBar(); } };
  loaded.player.ondurationchange = loaded.player.onplay = update;
  setTimeout(update, 700); // WebKitGTK does not always tell
  const box = document.createElement('div');
  box.className = 'media-view';
  box.append(loaded.player);
  viewerWrap.replaceChildren(box);
}

// ---- Playlists: their tracks in order; those on this computer play here ----
async function openPlaylist(path, me, current) {
  const tracks = await invoke('playlist_tracks', { path });
  if (!current()) return;
  const box = document.createElement('div'), stage = document.createElement('div'), list = document.createElement('ol');
  box.className = 'playlist-view';
  stage.className = 'playlist-player';
  stage.setAttribute('role', 'status');
  box.append(stage, list);
  let playing = null, turn = 0;
  me.close = () => { turn++; playing?.close(); playing = null; };
  const play = async (at) => {
    me.close();
    const mine = turn, wanted = () => current() && mine === turn;
    [...list.children].forEach((row, i) => row.classList.toggle('playing', i === at));
    stage.textContent = 'Opening…';
    try {
      const loaded = await loadPlayer(tracks[at].path, wanted);
      if (!loaded) return;
      playing = loaded;
      stage.replaceChildren(loaded.player);
      const next = tracks.findIndex((t, i) => i > at && t.playable);
      loaded.player.onended = () => { if (next > 0) play(next); };
      loaded.player.play().catch(() => {});
    } catch (e) { if (wanted()) stage.textContent = e?.message || String(e); }
  };
  tracks.forEach((track, i) => {
    const row = document.createElement('li'), button = document.createElement('button'), title = document.createElement('span'), about = document.createElement('small'), time = document.createElement('time');
    title.textContent = track.title;
    about.textContent = track.target + (track.playable || track.url ? '' : track.path ? ' (cannot be played here)' : ' (file not found)');
    time.textContent = track.seconds ? playTime(track.seconds) : '';
    button.disabled = !track.playable && !track.url;
    button.title = track.playable ? 'Play' : track.url ? 'Open in the browser' : '';
    button.onclick = () => track.playable ? play(i) : invoke('open_url', { url: track.target }).catch(e => showError(String(e)));
    button.append(title, about, time);
    row.append(button);
    list.append(row);
  });
  if (!tracks.length) stage.textContent = 'This playlist is empty.';
  const total = tracks.reduce((sum, t) => sum + (t.seconds || 0), 0);
  me.note = `${tracks.length.toLocaleString()} ${tracks.length === 1 ? 'track' : 'tracks'}${total ? ', ' + playTime(total) : ''}`;
  viewerWrap.replaceChildren(box);
}

// ---- Subtitles: the texts with their times and styles ----
const cueTime = (ms) => { const two = (n) => String(Math.floor(n)).padStart(2, '0'); return `${Math.floor(ms / 3600000)}:${two(ms / 60000 % 60)}:${two(ms / 1000 % 60)}.${String(ms % 1000).padStart(3, '0')}`; };
async function openSubtitles(path, me, current) {
  const { title, cues, note } = await invoke('read_subtitles', { path });
  if (!current()) return;
  const box = document.createElement('div');
  box.className = 'subtitle-view';
  box.tabIndex = 0;
  if (title) box.append(Object.assign(document.createElement('h2'), { textContent: title }));
  if (note) box.append(Object.assign(document.createElement('p'), { textContent: note }));
  const list = document.createElement('ol');
  for (const cue of cues) {
    const row = document.createElement('li'), time = document.createElement('time'), text = document.createElement('div');
    time.textContent = cueTime(cue.start) + (cue.end === null ? '' : ' → ' + cueTime(cue.end));
    if (cue.label) text.append(Object.assign(document.createElement('small'), { textContent: cue.label }));
    for (const run of cue.runs) {
      const part = document.createElement('span');
      part.textContent = run.text;
      if (run.bold) part.style.fontWeight = 'bold';
      if (run.italic) part.style.fontStyle = 'italic';
      if (run.underline) part.style.textDecoration = 'underline';
      // White is how subtitles usually are; other colors need a background they can be read on.
      if (run.color && run.color !== '#ffffff') {
        const [r, g, b] = [1, 3, 5].map(i => parseInt(run.color.slice(i, i + 2), 16));
        part.className = r * 0.3 + g * 0.59 + b * 0.11 < 90 ? 'on-light' : 'on-dark';
        part.style.color = run.color;
      }
      text.append(part);
    }
    row.append(time, text);
    list.append(row);
  }
  if (cues.length) box.append(list);
  const end = cues.reduce((last, c) => Math.max(last, c.end ?? c.start), 0);
  me.note = `${cues.length.toLocaleString()} ${cues.length === 1 ? 'subtitle' : 'subtitles'}${end ? ', until ' + playTime(end / 1000) : ''}`;
  viewerWrap.replaceChildren(box);
}

// ---- Fonts: sample text in several sizes, and the characters they have ----
const FONT_SETS = [['Basic Latin', 0x21, 0x7e], ['Latin-1', 0xa1, 0xff], ['Latin Extended', 0x100, 0x17f], ['Greek', 0x370, 0x3ff], ['Cyrillic', 0x400, 0x45f],
  ['Hebrew', 0x5d0, 0x5ea], ['Arabic', 0x621, 0x64a], ['Punctuation', 0x2010, 0x203a], ['Currency', 0x20a0, 0x20bf], ['Arrows', 0x2190, 0x21ff],
  ['Mathematics', 0x2200, 0x22ff], ['Boxes and shapes', 0x2500, 0x25ff], ['Hiragana and Katakana', 0x3041, 0x30ff], ['Private use (icons)', 0xe000, 0xf8ff]];
const MAX_FONT_CHARS = 2000; // of a set; Chinese fonts have tens of thousands
let fontNumber = 0;
async function openFont(path, me, current) {
  const [bytes, info] = await Promise.all([invoke('read_document', { path, convert: null }), invoke('font_info', { path })]);
  const family = 'shown-font-' + ++fontNumber, face = new FontFace(family, bytes);
  try { await face.load(); } catch { throw new Error('The font is damaged, or its format is not supported'); }
  if (!current()) return;
  document.fonts.add(face);
  me.close = () => document.fonts.delete(face);

  const view = document.createElement('div');
  view.className = 'font-view';
  view.tabIndex = 0;
  const text = document.createElement('input'), lines = document.createElement('div');
  text.value = 'The quick brown fox jumps over the lazy dog 0123456789';
  text.setAttribute('aria-label', 'Sample text');
  const show = () => lines.replaceChildren(...[12, 16, 24, 36, 48, 72].map(size => {
    const line = document.createElement('div'), label = document.createElement('small'), sample = document.createElement('span');
    line.className = 'font-line';
    label.textContent = size;
    sample.textContent = text.value;
    sample.style.font = `${size}px "${family}"`;
    line.append(label, sample);
    return line;
  }));
  text.oninput = show;
  show();
  view.append(text, lines);
  if (info?.name) {
    const name = document.createElement('h1');
    name.textContent = info.name;
    view.prepend(name);
  }
  // Each character goes in the first set it belongs to.
  const sets = [...FONT_SETS.map(([name, from, to]) => ({ name, from, to, chars: [], count: 0 })), { name: 'Other characters', from: 0, to: Infinity, chars: [], count: 0 }];
  for (const [first, last] of info?.chars || []) {
    for (let c = first; c <= last; c++) {
      const text = String.fromCodePoint(c);
      if (/[\p{Cc}\p{Cf}\p{Cs}\p{Z}]/u.test(text)) continue; // nothing to see
      const set = sets.find(s => c >= s.from && c <= s.to);
      if (++set.count <= MAX_FONT_CHARS) set.chars.push(text);
    }
  }
  for (const { name, chars, count } of sets) {
    if (!count) continue;
    const title = document.createElement('h2'), grid = document.createElement('div');
    title.textContent = `${name} (${count.toLocaleString()}${count > chars.length ? `, the first ${chars.length.toLocaleString()} shown` : ''})`;
    grid.className = 'font-chars';
    grid.style.fontFamily = `"${family}"`;
    grid.append(...chars.map(c => {
      const cell = document.createElement('span');
      cell.textContent = c;
      cell.title = 'U+' + c.codePointAt(0).toString(16).toUpperCase().padStart(4, '0');
      return cell;
    }));
    view.append(title, grid);
  }
  viewerWrap.replaceChildren(view);
}

// DjVu-XML has the text of a document, and often where each word stands.
async function openDjvuText(path, me, current) {
  const doc = new DOMParser().parseFromString(await invoke('read_source', { path }), 'application/xml');
  const objects = [...doc.querySelectorAll('OBJECT')];
  if (!current()) return;
  if (!objects.length) throw new Error('It has no pages, or its XML has a mistake');
  const list = document.createElement('div');
  list.className = 'djvu-text';
  list.tabIndex = 0;
  const note = document.createElement('p');
  note.className = 'djvu-note';
  const source = (objects[0].getAttribute('data') || '').split('/').pop();
  note.textContent = 'This file has only the text of a DjVu document, without its page images.' + (source ? ` The images are in “${source}”.` : '');
  const box = (el) => { // left, top, right, bottom
    const own = el.getAttribute('coords');
    const all = (own ? [own] : [...el.querySelectorAll('CHARACTER[coords]')].map(c => c.getAttribute('coords'))).map(c => c.split(',').map(Number)).filter(c => c.length >= 4 && c.every(Number.isFinite));
    return all.length ? [Math.min(...all.map(c => c[0])), Math.min(...all.map(c => Math.min(c[1], c[3]))), Math.max(...all.map(c => c[2])), Math.max(...all.map(c => Math.max(c[1], c[3])))] : null;
  };
  const SVG = 'http://www.w3.org/2000/svg';
  const pages = objects.map((object, i) => {
    const page = document.createElement('section');
    page.setAttribute('aria-label', `Page ${i + 1}`);
    const width = +object.getAttribute('width'), height = +object.getAttribute('height');
    const lines = [...object.querySelectorAll('LINE')].map(line => ({ line, words: [...line.querySelectorAll('WORD')].map(w => ({ text: w.textContent.trim(), at: box(w) })).filter(w => w.text) })).filter(l => l.words.length);
    if (width > 0 && height > 0 && lines.length && lines.every(l => l.words.every(w => w.at))) {
      const svg = document.createElementNS(SVG, 'svg');
      svg.setAttribute('viewBox', `0 0 ${width} ${height}`);
      for (const { words } of lines) {
        const bottoms = words.map(w => w.at[3]).sort((a, b) => a - b), base = bottoms[bottoms.length >> 1];
        const size = (Math.max(...words.map(w => w.at[3])) - Math.min(...words.map(w => w.at[1]))) * 1.05;
        for (const { text, at } of words) {
          const t = document.createElementNS(SVG, 'text');
          t.setAttribute('x', at[0]);
          t.setAttribute('y', base);
          t.setAttribute('font-size', Math.max(1, size));
          t.setAttribute('textLength', Math.max(1, at[2] - at[0]));
          t.setAttribute('lengthAdjust', 'spacingAndGlyphs');
          t.textContent = text;
          svg.append(t, ' ');
        }
        svg.append('\n');
      }
      page.append(svg);
      page.style.aspectRatio = `${width} / ${height}`;
    } else {
      page.className = 'flow';
      const blocks = [...object.querySelectorAll('PARAGRAPH')];
      for (const block of blocks.length ? blocks : [object]) {
        const p = document.createElement('p'), inside = lines.filter(l => block.contains(l.line));
        p.textContent = (inside.length ? inside.map(l => l.words.map(w => w.text).join(' ')).join('\n') : block.textContent.trim());
        if (p.textContent) page.append(p);
      }
      if (!page.childNodes.length) page.innerHTML = '<p class="djvu-note">This page has no text</p>';
    }
    return page;
  });
  list.append(note, ...pages);
  viewerWrap.replaceChildren(list);
  let page = 1;
  const show = (n) => { page = n; setPosition(path, n); showPosition(n, pages.length); };
  Object.assign(me, {
    pages: pages.length, page: () => page, source: () => openAs('xml'),
    go: (n) => { n = Math.max(1, Math.min(pages.length, n)); list.scrollTop = n === 1 ? 0 : pages[n - 1].offsetTop - 12; show(n); },
  });
  const last = getPosition(path);
  if (last > 1) me.go(last);
  list.addEventListener('scroll', () => {
    const middle = list.scrollTop + list.clientHeight / 2;
    const at = pages.findLastIndex(p => p.offsetTop <= middle);
    if (at + 1 !== page && at >= 0) show(at + 1);
  }, { passive: true });
}

// Pages saved from the web still list larger pictures of the website, such as
// srcset="/static/a.png 2x". They are not here, but browsers prefer them to
// the saved picture in "src".
function useSavedPictures(source) {
  return source.replace(/<(?:img|source|link)\b[^>]*>/gi, tag => tag
    // Chrome writes names as they are on disk: with spaces, so "%40" is no code for "@".
    .replace(/(\s(?:src|href)=")([^"%?#]* [^"%?#]*_files\/)([^"]*%[^"]*)"/gi, (_, start, folder, name) => `${start}${folder}${name.replace(/%/g, '%25')}"`)
    .replace(/\s(?:image)?srcset\s*=\s*("[^"]*"|'[^']*')/gi,
    (attribute, value) => /(^|,)\s*\/(?!\/)/.test(value.slice(1, -1)) ? '' : attribute));
}
async function openPreview(path, me, current) {
  let source = await invoke('read_source', { path }).catch(() => null) ?? await invoke('read_text_file', { path });
  let base = '';
  if (isMht()) {
    const page = mhtPage(source);
    if (page === null) throw new Error('This web archive contains no page');
    source = mhtInline(source, page).html;
  } else {
    base = await pageBase(path);
    source = useSavedPictures(source);
  }
  if (!current()) return;
  const frame = document.createElement('iframe');
  const show = () => {
    // No same-origin: a page's scripts cannot reach the app or other files.
    frame.setAttribute('sandbox', me.scripts ? 'allow-scripts allow-forms' : '');
    const doctype = source.match(/^\s*(<\?xml[^>]*\?>\s*)?(<!doctype[^>]*>)?/i)[0];
    frame.srcdoc = doctype + (me.scripts ? '' : PAGE_CSP) + base + source.slice(doctype.length);
  };
  me.scripts = false;
  me.toggleScripts = () => { me.scripts = !me.scripts; frame.remove(); show(); viewerWrap.append(frame); renderDocBar(); };
  show();
  viewerWrap.replaceChildren(frame);
}

// Converting takes seconds, so the last results are kept.
const converted = new Map(); // path → { stamp, data }
async function pdfBytes(path, kind) {
  if (kind === 'pdf') return new Uint8Array(await invoke('read_document', { path, convert: null }));
  const key = kind + path, stamp = await invoke('file_stamp', { path });
  let entry = converted.get(key);
  if (entry?.stamp !== stamp || kind === 'latexpdf') { // LaTeX reads other files too
    entry = { stamp, data: new Uint8Array(await invoke('read_document', { path, convert: kind })) };
    converted.delete(key);
    converted.set(key, entry);
    if (converted.size > 5) converted.delete(converted.keys().next().value);
  }
  return entry.data.slice(); // the reader takes the buffer away
}
async function openPdf(path, me, current, kind) {
  const base = new URL('vendor/pdfjs/', document.baseURI).href;
  if (!document.getElementById('pdf-css')) {
    const css = document.createElement('link');
    css.id = 'pdf-css';
    css.rel = 'stylesheet';
    css.href = base + 'pdf_viewer.css';
    document.head.prepend(css); // the app's own rules win
  }
  const lib = await import(base + 'pdf.min.mjs');
  const ui = await import(base + 'pdf_viewer.mjs');
  lib.GlobalWorkerOptions.workerSrc = base + 'pdf.worker.min.mjs';
  const data = await pdfBytes(path, kind);
  if (!current()) return;
  const task = lib.getDocument({
    data, isEvalSupported: false, enableXfa: false,
    cMapUrl: base + 'cmaps/', cMapPacked: true, standardFontDataUrl: base + 'standard_fonts/', wasmUrl: base + 'wasm/', iccUrl: base + 'iccs/',
  });
  me.close = () => task.destroy();
  task.onPassword = async (reply, reason) => {
    const password = await ask(reason === 2 ? 'Wrong password. Try again' : 'This PDF needs a password');
    if (password === null) task.destroy(); else reply(password);
  };
  const pdf = await task.promise;
  if (!current()) { task.destroy(); return; }
  viewerWrap.innerHTML = '<div class="pdf-scroll"><div class="pdfViewer"></div></div>';
  const container = viewerWrap.firstChild;
  const eventBus = new ui.EventBus();
  const linkService = new ui.PDFLinkService({ eventBus });
  const findController = new ui.PDFFindController({ eventBus, linkService });
  const view = new ui.PDFViewer({ container, viewer: container.firstChild, eventBus, linkService, findController });
  linkService.setViewer(view);
  const resize = new ResizeObserver(() => { if (['page-width', 'page-fit'].includes(view.currentScaleValue)) view.currentScaleValue = view.currentScaleValue; });
  me.close = () => { resize.disconnect(); view.setDocument(null); task.destroy(); };
  const ready = new Promise(resolve => eventBus.on('pagesinit', resolve, { once: true }));
  view.setDocument(pdf);
  linkService.setDocument(pdf, null);
  await ready;
  view.currentScaleValue = 'page-width';
  const page = getPosition(path);
  if (page > 1 && page <= pdf.numPages) view.currentPageNumber = page;
  resize.observe(container);
  eventBus.on('pagechanging', ({ pageNumber }) => { if (current()) { setPosition(path, pageNumber); showPosition(pageNumber, pdf.numPages); } });
  Object.assign(me, {
    view, pages: pdf.numPages,
    page: () => view.currentPageNumber,
    go: (n) => { view.currentPageNumber = Math.max(1, Math.min(pdf.numPages, n)); },
    zoom: (d) => { view.currentScale = Math.max(0.25, Math.min(6, view.currentScale * (d > 0 ? 1.15 : 1 / 1.15))); },
    fit: () => { view.currentScaleValue = view.currentScaleValue === 'page-width' ? 'page-fit' : 'page-width'; },
    find: async () => {
      const query = await ask('Find in document', { value: me.query || '' });
      if (!query) return;
      eventBus.dispatch('find', { source: me, type: query === me.query ? 'again' : '', query, caseSensitive: false, entireWord: false, highlightAll: true, findPrevious: false });
      me.query = query;
    },
  });
  eventBus.on('updatefindcontrolstate', ({ state }) => { if (state === 1) toast(`“${me.query}” was not found`); });
  pdf.getOutline().then(async (outline) => {
    if (current() && outline?.length) showContents(outline.map(o => ({ label: o.title, items: o.items, dest: o.dest })), o => linkService.goToDestination(o.dest), 'items', o => o.title ?? o.label);
  }).catch(() => {});
}

// A book's own scripts must not run: its pages share this window's origin.
async function safeSection(url, cover) {
  const blob = await (await fetch(url)).blob();
  if (!/html|xml|svg/.test(blob.type)) return url;
  let doc = new DOMParser().parseFromString(await blob.text(), blob.type.split(';')[0]);
  let type = blob.type;
  if (doc.querySelector('parsererror')) { type = 'text/html'; doc = new DOMParser().parseFromString(await blob.text(), type); }
  doc.querySelectorAll('script, iframe, object, embed, base').forEach(e => e.remove());
  for (const el of doc.querySelectorAll('*'))
    for (const { name, value } of [...el.attributes])
      if (/^on/i.test(name) || /^\s*javascript:/i.test(value)) el.removeAttribute(name);
  if (cover && doc.body) {
    const page = doc.createElement('div'), img = doc.createElement('img');
    page.style.cssText = 'text-align: center; break-after: column; -webkit-column-break-after: always;';
    img.src = cover;
    img.alt = 'Cover';
    page.append(img);
    doc.body.prepend(page);
  }
  if (doc.head) {
    const csp = doc.createElement('meta');
    csp.setAttribute('http-equiv', 'Content-Security-Policy');
    csp.setAttribute('content', "default-src blob: data: 'unsafe-inline'; script-src 'none'");
    doc.head.prepend(csp);
  }
  const text = type === 'text/html' ? '<!DOCTYPE html>' + doc.documentElement.outerHTML : new XMLSerializer().serializeToString(doc);
  return URL.createObjectURL(new Blob([text], { type }));
}
// A cut off FB2 file would open as an empty book. Tells whether one with some
// text left is incomplete.
function checkFictionBook(bytes) {
  const start = new TextDecoder('latin1').decode(bytes.slice(0, 200));
  let decoder;
  try { decoder = new TextDecoder(start.match(/encoding=["']([\w-]+)/)?.[1] || 'utf-8'); } catch { decoder = new TextDecoder(); }
  const doc = new DOMParser().parseFromString(decoder.decode(bytes), 'application/xml');
  const broken = !!doc.querySelector('parsererror');
  const text = [...doc.querySelectorAll('body p, body v')].some(p => !p.closest('parsererror') && p.textContent.trim());
  if (!text && broken) throw new Error('This FB2 file is damaged or incomplete.');
  return broken;
}
async function openEbook(path, me, current) {
  const { makeBook } = await import(new URL('vendor/foliate/view.js', document.baseURI).href);
  const load = async (convert) => {
    const bytes = await invoke('read_document', { path, convert });
    const name = convert ? 'book.epub' : path.split('/').pop().toLowerCase();
    if (name.endsWith('.fb2')) me.incomplete = checkFictionBook(bytes);
    return makeBook(new File([bytes], name));
  };
  let book;
  if (CALIBRE_TYPES.includes(typeKey(path))) book = await load('ebook');
  else {
    try { book = await load(null); }
    catch (e) {
      if (typeKey(path) === 'fb2') throw e.message;
      // Calibre reads more variants, if it is installed.
      book = await load('ebook').catch((e2) => { throw new Error(/needs Calibre/.test(e2) ? `${e?.message || e}. The book may be damaged or protected (DRM).` : String(e2)); });
    }
  }
  // FB2 books keep their cover apart from the text.
  let cover = null;
  if (/^fb[2z]$/.test(typeKey(path))) try {
    const blob = await book.getCover?.();
    if (blob) {
      cover = URL.createObjectURL(blob);
      await Object.assign(new Image(), { src: cover }).decode();
    }
  } catch { URL.revokeObjectURL(cover); cover = null; }
  if (!current()) { if (cover) URL.revokeObjectURL(cover); return; }
  const urls = new Map();
  for (const section of book.sections) {
    const original = section.load?.bind(section), unload = section.unload?.bind(section);
    if (!original) continue;
    section.load = async () => {
      if (!urls.has(section)) urls.set(section, safeSection(await original(), section === book.sections[0] ? cover : null));
      return urls.get(section);
    };
    section.unload = () => {
      urls.get(section)?.then(url => URL.revokeObjectURL(url));
      urls.delete(section);
      unload?.();
    };
  }
  const view = document.createElement('foliate-view');
  viewerWrap.replaceChildren(view);
  me.close = () => {
    view.close();
    urls.forEach(p => p.then(url => URL.revokeObjectURL(url)));
    if (cover) URL.revokeObjectURL(cover);
    book.destroy?.();
  };
  await view.open(book);
  if (!current()) return;
  let size = parseInt(localStorage.getItem('bookFontSize'), 10) || 100;
  const style = () => {
    const theme = getComputedStyle(document.documentElement), dark = theme.colorScheme === 'dark';
    view.style.background = dark ? '#fff' : ''; // the margins
    // Books are made for light paper: many have black text and do not say on what.
    view.renderer.setStyles?.(`html { color-scheme: light; ${dark ? 'color: #1f2328; background: #fff' : 'color: ' + theme.getPropertyValue('--fg')}; font-size: ${size}% !important; }
      a:link { color: ${dark ? '#0969da' : theme.getPropertyValue('--accent')}; } p, li { line-height: 1.5; } img, svg { max-width: 100%; }`);
  };
  view.addEventListener('load', ({ detail: { doc } }) => {
    doc.addEventListener('keydown', bookKey);
    doc.addEventListener('keydown', viewerKey);
    doc.addEventListener('keydown', forwardKey);
    doc.addEventListener('wheel', bookWheel, { passive: false });
    // Old help files move lines over each other, to suit their own browser.
    if (typeKey(path) === 'chm') for (const el of doc.body?.querySelectorAll('*') || []) {
      const { marginTop, marginBottom } = doc.defaultView.getComputedStyle(el);
      if (parseFloat(marginTop) < 0) el.style.marginTop = '0';
      if (parseFloat(marginBottom) < 0) el.style.marginBottom = '0';
    }
  });
  view.addEventListener('external-link', (e) => {
    e.preventDefault();
    invoke('open_url', { url: e.detail.href }).catch(err => showError(String(err)));
  });
  view.addEventListener('relocate', ({ detail }) => {
    if (!current()) return;
    if (detail.cfi) setPosition(path, detail.cfi);
    showPosition(`${Math.round((detail.fraction || 0) * 100)}%`);
  });
  const flow = localStorage.getItem('bookFlow') || 'paginated';
  view.renderer.setAttribute('flow', flow);
  style();
  Object.assign(me, {
    view, flow: () => view.renderer.getAttribute('flow'), fixed: view.isFixedLayout,
    next: () => view.goRight(), prev: () => view.goLeft(),
    zoom: (d) => { size = Math.max(60, Math.min(250, size + d * 10)); localStorage.setItem('bookFontSize', size); style(); },
    toggleFlow: () => {
      const next = me.flow() === 'scrolled' ? 'paginated' : 'scrolled';
      view.renderer.setAttribute('flow', next);
      localStorage.setItem('bookFlow', next);
      renderDocBar();
    },
    restyle: style,
  });
  await view.init({ lastLocation: getPosition(path), showTextStart: false });
  const meta = book.metadata || {};
  const title = typeof meta.title === 'object' ? Object.values(meta.title || {})[0] : meta.title;
  if (current() && title) document.title = title + ' — toMarkdown Viewer';
  if (current() && book.toc?.length) showContents(book.toc, item => item.href && view.goTo(item.href), 'subitems', item => item.label);
}

async function openComic(path, me, current) {
  const names = await invoke('comic_pages', { path });
  if (!current()) return;
  const urls = new Map();
  const list = document.createElement('div');
  list.className = 'comic';
  list.tabIndex = 0;
  const pages = names.map((name, i) => {
    const img = document.createElement('img');
    img.alt = `Page ${i + 1}`;
    img.className = 'waiting';
    return img;
  });
  list.append(...pages);
  let page = 1, jumped = false;
  const show = (n) => { page = n; setPosition(path, n); showPosition(n, names.length); };
  // Load pages near the screen, one at a time; forget those far away.
  const near = new Set();
  let loading = false;
  const load = async () => {
    if (loading) return;
    loading = true;
    for (let i; current() && (i = [...near].find(n => !urls.has(n))) !== undefined;) {
      try {
        const data = await invoke('comic_page', { path, name: names[i] });
        const type = /\.svg$/i.test(names[i]) ? 'image/svg+xml' : '';
        urls.set(i, URL.createObjectURL(new Blob([data], { type })));
        pages[i].src = urls.get(i);
        await pages[i].decode().catch(() => {});
        pages[i].style.aspectRatio = pages[i].naturalWidth ? `${pages[i].naturalWidth} / ${pages[i].naturalHeight}` : '';
        const height = pages[i].offsetHeight, above = pages[i].offsetTop < list.scrollTop;
        pages[i].classList.remove('waiting');
        // Keep the page being read in place.
        if (above && pages[i].offsetHeight !== height) { jumped = true; list.scrollTop += pages[i].offsetHeight - height; }
      } catch (e) { urls.set(i, ''); pages[i].alt = `Page ${i + 1} could not be read: ${e}`; }
      for (const [n, url] of urls) if (urls.size > 30 && !near.has(n)) { URL.revokeObjectURL(url); pages[n].removeAttribute('src'); pages[n].classList.add('waiting'); urls.delete(n); }
    }
    loading = false;
  };
  const watch = new IntersectionObserver((entries) => {
    for (const e of entries) { const i = pages.indexOf(e.target); if (e.isIntersecting) near.add(i); else near.delete(i); }
    load();
  }, { root: list, rootMargin: '150% 0px' });
  me.close = () => { watch.disconnect(); urls.forEach(url => url && URL.revokeObjectURL(url)); };
  list.addEventListener('scroll', () => {
    if (jumped) { jumped = false; return; } // `go` has set the page
    const middle = list.scrollTop + list.clientHeight / 2;
    const at = pages.findIndex(p => p.offsetTop + p.offsetHeight >= middle);
    if (at >= 0 && at + 1 !== page) show(at + 1);
  }, { passive: true });
  list.classList.toggle('fit-page', localStorage.getItem('comicFit') !== 'width');
  viewerWrap.replaceChildren(list);
  pages.forEach(p => watch.observe(p));
  Object.assign(me, {
    pages: names.length, page: () => page,
    go: (n) => {
      n = Math.max(1, Math.min(names.length, n));
      const from = list.scrollTop;
      list.scrollTop = pages[n - 1].offsetTop;
      jumped = list.scrollTop !== from;
      show(n);
    },
    fit: () => { const at = page; localStorage.setItem('comicFit', list.classList.toggle('fit-page') ? 'page' : 'width'); me.go(at); },
  });
  const saved = getPosition(path);
  if (saved > 1) me.go(saved);
  list.focus({ preventScroll: true });
}

function viewerKey(e) {
  if (!viewer || viewMode !== 'read' || e.ctrlKey || e.metaKey || e.altKey) return;
  if (e.target.closest?.('input, textarea, select, button, [contenteditable="true"]')) return;
  const next = viewer.next || (viewer.go && (() => viewer.go(viewer.page() + 1)));
  const prev = viewer.prev || (viewer.go && (() => viewer.go(viewer.page() - 1)));
  if (!next) return;
  const run = { ArrowRight: next, PageDown: next, ArrowLeft: prev, PageUp: prev }[e.key];
  if (run) { e.preventDefault(); run(); }
}
document.addEventListener('keydown', viewerKey);
// The outline goes where a note's headings are listed.
function showContents(items, go, children, label) {
  const box = document.getElementById('toc-box');
  box.innerHTML = '<ul id="toc"></ul>';
  (function add(list, depth) {
    for (const item of list) {
      const li = document.createElement('li');
      li.style.paddingLeft = 6 + depth * 12 + 'px';
      li.textContent = label(item)?.trim() || '…';
      li.onclick = () => go(item);
      box.lastChild.append(li);
      if (item[children]?.length && depth < 5) add(item[children], depth + 1);
    }
  })(items, 0);
}
function showPosition(page, of) {
  if (viewer) viewer.position = page;
  const input = docBar.querySelector('.page-input');
  if (input && of) input.value = page;
  const label = docBar.querySelector('.page-label');
  if (label) label.textContent = of ? `of ${of}` : page;
  if (book.shown?.type === 'ebook') bookLabel();
}

// ---- Bars ----
const lineIcon = (...widths) => `<svg width="14" height="12" viewBox="0 0 14 12">${widths.map(([x, w], i) => `<rect x="${x}" y="${i * 3}" width="${w}" height="1.5" fill="currentColor"/>`).join('')}</svg>`;
const ICONS = {
  left: lineIcon([0, 14], [0, 9], [0, 14], [0, 9]), center: lineIcon([0, 14], [2.5, 9], [0, 14], [2.5, 9]),
  right: lineIcon([0, 14], [5, 9], [0, 14], [5, 9]), justify: lineIcon([0, 14], [0, 14], [0, 14], [0, 14]),
};
// Items: [label, title, action, id?], '|' (separator), or an element.
function barRow(items) {
  const row = document.createElement('div');
  row.className = 'bar-row';
  for (const item of items) {
    if (!item) continue;
    if (item === '|') { const s = document.createElement('span'); s.className = 'bar-sep'; row.append(s); continue; }
    if (item instanceof Element) { row.append(item); continue; }
    const [label, title, run, id] = item;
    const b = document.createElement('button');
    b.innerHTML = label;
    b.title = title;
    b.setAttribute('aria-label', title);
    if (id) b.dataset.id = id;
    b.onmousedown = (e) => e.preventDefault(); // keep the text selected
    b.onclick = run;
    row.append(b);
  }
  return row;
}
// A drop-down of the bar. `items` may be a function; entries as for showCtx.
function barMenu(label, title, items) {
  const b = document.createElement('button');
  b.textContent = label;
  b.title = title;
  b.setAttribute('aria-haspopup', 'menu');
  b.onmousedown = (e) => e.preventDefault();
  b.onclick = (e) => {
    e.stopPropagation();
    const at = b.getBoundingClientRect(), list = typeof items === 'function' ? items() : items;
    if (list.length) showCtx(at.left, at.bottom + 2, list); else toast('Nothing found');
  };
  return b;
}
function barSelect(title, options, run, id) {
  const s = document.createElement('select');
  s.title = title;
  s.setAttribute('aria-label', title);
  if (id) s.dataset.id = id;
  for (const o of options) s.add(Array.isArray(o) ? new Option(o[1], o[0]) : new Option(o, o));
  s.onchange = () => run(s.value);
  return s;
}
function barColor(label, title, value, run) {
  const box = document.createElement('label');
  box.className = 'bar-color';
  box.title = title;
  box.innerHTML = `<span style="border-bottom:3px solid ${value}">${label}</span><input type="color" value="${value}" aria-label="${title}">`;
  box.lastChild.oninput = (e) => { box.firstChild.style.borderBottomColor = e.target.value; };
  box.lastChild.onchange = (e) => run(e.target.value);
  return box;
}
const FONTS = ['Arial', 'Calibri', 'Cambria', 'Comic Sans MS', 'Courier New', 'Georgia', 'Helvetica', 'Impact', 'Tahoma', 'Times New Roman', 'Trebuchet MS', 'Verdana'];
const SIZES = [8, 9, 10, 11, 12, 14, 16, 18, 20, 22, 24, 26, 28, 36, 48, 72];
const SAVE = ['Save', `Save (Ctrl+S)`, () => saveCurrent()];
const DEFAULT_APP = ['Default app', 'Open in the default app of the system', () => invoke('open_external', { path: currentFile }).catch(e => showError(String(e)))];
const formatButtons = () => [
  ['<b>B</b>', 'Bold (Ctrl+B)', () => richExec('bold'), 'bold'], ['<i>I</i>', 'Italic (Ctrl+I)', () => richExec('italic'), 'italic'],
  ['<u>U</u>', 'Underline (Ctrl+U)', () => richExec('underline'), 'underline'],
];
const alignButtons = () => ['left', 'center', 'right', 'justify'].map(a =>
  [ICONS[a], { left: 'Align left', center: 'Center', right: 'Align right', justify: 'Justify' }[a], () => richExec(a === 'justify' ? 'justifyFull' : 'justify' + a[0].toUpperCase() + a.slice(1)), 'justify' + (a === 'justify' ? 'Full' : a[0].toUpperCase() + a.slice(1))]);
const listButtons = () => [
  ['1. List', 'Numbered list', () => richExec('insertOrderedList'), 'insertOrderedList'], ['• List', 'Bulleted list', () => richExec('insertUnorderedList'), 'insertUnorderedList'],
  ['⇤', 'Decrease indent', () => richExec('outdent')], ['⇥', 'Increase indent', () => richExec('indent')],
];
const fontControls = () => [
  barSelect('Font', FONTS, (v) => richExec('fontName', v), 'font'), barSelect('Font size', SIZES, (v) => setFontSizePt(+v), 'size'),
];
const colorControls = () => [
  barColor('A', 'Text color', '#c00000', (v) => richExec('foreColor', v)), barColor('ab', 'Highlight color', '#ffff00', (v) => richExec('hiliteColor', v)),
];
const undoButtons = () => [
  ['↶', 'Undo (Ctrl+Z)', () => editUndo('undo')], ['↷', 'Redo (Ctrl+Shift+Z)', () => editUndo('redo')],
];
const clipboardButtons = () => [
  ['Cut', 'Cut (Ctrl+X)', () => editUndo('cut')], ['Copy', 'Copy (Ctrl+C)', () => editUndo('copy')],
];
function editUndo(command) {
  if (viewMode === 'rich') { richExec(command); return; }
  if (viewMode === 'split') editor.focus();
  document.execCommand(command);
}

const BARS = {
  // WordPad: standard bar, then format bar.
  rtf: () => [
    [['New', 'New rich text document', () => newDocument('rtf')], SAVE, ['Print', 'Print', () => printDocument()], ['Find', `Find and replace (${MOD}+F)`, () => openFind()], '|',
      ...clipboardButtons(), ...undoButtons(), '|', ['Picture', 'Insert a picture', () => insertRichPicture()], ['Table', 'Insert a table', insertRichTable],
      ['Link', 'Insert a link', insertRichLink], ['Date/Time', 'Insert the date and time', () => richExec('insertText', new Date().toLocaleString())]],
    [...fontControls(), '|', ...formatButtons(), ['<s>S</s>', 'Strikethrough', () => richExec('strikeThrough'), 'strikeThrough'],
      ['x²', 'Superscript', () => richExec('superscript'), 'superscript'], ['x₂', 'Subscript', () => richExec('subscript'), 'subscript'], ...colorControls(), '|',
      ...alignButtons(), '|', ...listButtons(), '|', ['Clear', 'Remove formatting', () => richExec('removeFormat')]],
  ],
  // FrontPage: standard bar, then format bar; views are tabs at the bottom.
  html: () => [
    [['New', 'New web page', () => newDocument('html')], SAVE, ['Print', 'Print', () => printDocument()], ['Find', `Find and replace (${MOD}+F)`, () => openFind()], '|',
      ...clipboardButtons(), ...undoButtons(), '|', ['Table', 'Insert a table', insertRichTable], ['Picture', 'Insert a picture from a file', () => insertRichPicture()],
      ['Hyperlink', 'Insert a hyperlink', insertRichLink], ['Line', 'Insert a horizontal line', () => richExec('insertHorizontalRule')],
      barSelect('Insert a symbol', [['', 'Symbol'], ...'© ® ™ € £ ° ± × ÷ « » “ ” – — … • → ¿ ¡'.split(' ')], (v) => { if (v) richExec('insertText', v); docBar.querySelector('[data-id=symbol]').value = ''; }, 'symbol'),
      ['Page title', 'Change the page title', editPageTitle]],
    [barSelect('Style', [['p', 'Normal'], ['h1', 'Heading 1'], ['h2', 'Heading 2'], ['h3', 'Heading 3'], ['h4', 'Heading 4'], ['h5', 'Heading 5'], ['h6', 'Heading 6'], ['pre', 'Formatted'], ['address', 'Address'], ['blockquote', 'Quote']], (v) => richExec('formatBlock', v), 'style'),
      ...fontControls(), '|', ...formatButtons(), '|', ...alignButtons(), '|', ...listButtons(), '|', ...colorControls(), ['Clear', 'Remove formatting', () => richExec('removeFormat')]],
  ],
  preview: () => [[
    [viewer?.scripts ? 'Stop scripts' : 'Run scripts', 'Page scripts are off unless you turn them on', () => viewer?.toggleScripts()],
    ['Open in browser', 'Open in the default browser', DEFAULT_APP[2]], ['Print', 'Print', () => printDocument()], ['Duplicate', 'Duplicate this file', () => duplicateFile()]]],
  markdown: () => [[
    ...(viewMode === 'read' ? [['Edit', `Edit this file (${MOD}+E)`, () => setViewMode('live')]] : [SAVE, ...undoButtons()]), '|',
    barSelect('Paragraph style', [['', 'Style'], ['0', 'Normal'], ...[1, 2, 3, 4, 5, 6].map(n => [String(n), `Heading ${n}`])], (v) => { if (v) mdHeading(+v); docBar.querySelector('[data-id=style]').value = ''; }, 'style'),
    ['<b>B</b>', 'Bold (Ctrl+B)', () => mdWrap('**')], ['<i>I</i>', 'Italic (Ctrl+I)', () => mdWrap('*')], ['<s>S</s>', 'Strikethrough', () => mdWrap('~~')],
    ['<code>&lt;/&gt;</code>', 'Inline code', () => mdWrap('`')], ['<mark>ab</mark>', 'Highlight', () => mdWrap('==')], '|',
    ['• List', 'Bulleted list', () => mdPrefix('- ')], ['1. List', 'Numbered list', () => mdPrefix('1. ')], ['☑ Task', 'Task list', () => mdPrefix('- [ ] ')], ['❝ Quote', 'Quote', () => mdPrefix('> ')], '|',
    ['Link', 'Web link', () => mdWrap('[', '](url)')], ['[[ ]]', 'Link to a note', () => mdWrap('[[', ']]')], ['Picture', 'Picture link', () => mdWrap('![', '](picture.png)')],
    ['Table', 'Insert a table', () => mdInsert('\n| Column 1 | Column 2 | Column 3 |\n| --- | --- | --- |\n|  |  |  |\n|  |  |  |\n')],
    ['Code block', 'Insert a code block', () => mdWrap('\n```\n', '\n```\n')], ['Line', 'Horizontal line', () => mdInsert('\n\n---\n\n')], ['Math', 'Formula', () => mdWrap('$')], diagramMenu(), '|', ['Find', `Find and replace (${MOD}+F)`, () => openFind()]]],
  // Wikitext: shown for wiki pages only, while reading too.
  wiki: () => [[
    viewMode === 'read' ? ['Edit', `Edit the source (${MOD}+E)`, () => setViewMode('split')] : ['Reading', `Back to the finished page (${MOD}+E)`, () => setViewMode('read')],
    ...(viewMode === 'split' ? [SAVE, ...undoButtons()] : []), '|',
    barSelect('Heading', [['', 'Style'], ['0', 'Normal'], ...[2, 3, 4, 5, 6].map(n => [String(n), `Heading ${n}`])], (v) => { docBar.querySelector('[data-id=style]').value = ''; if (v) wikiEdit(() => wikiHeading(+v))(); }, 'style'),
    ['<b>B</b>', `Bold (${MOD}+B)`, wikiEdit(() => mdWrap("'''"))], ['<i>I</i>', `Italic (${MOD}+I)`, wikiEdit(() => mdWrap("''"))], ['<s>S</s>', 'Strikethrough', wikiEdit(() => mdWrap('<s>', '</s>'))],
    ['<code>&lt;/&gt;</code>', 'Code in the text', wikiEdit(() => mdWrap('<code>', '</code>'))], '|',
    ['• List', 'Bulleted list', wikiEdit(() => wikiPrefix('*'))], ['1. List', 'Numbered list', wikiEdit(() => wikiPrefix('#'))],
    ['⇤', 'List item one level up', wikiEdit(() => wikiLevel(-1))], ['⇥', 'List item one level down, or indent the text', wikiEdit(() => wikiLevel(1))],
    ['❝ Quote', 'Quote', wikiEdit(() => mdWrap('<blockquote>', '</blockquote>'))], '|',
    ['[[ ]]', 'Link to a page', wikiEdit(() => mdWrap('[[', ']]'))], ['Link', 'Web link', wikiEdit(() => mdWrap('[https://example.org ', ']'))],
    ['Picture', 'Picture with a caption', wikiEdit(() => mdWrap('[[File:', '|thumb|Caption]]'))],
    ['Table', 'Insert a table', wikiEdit(() => mdInsert('\n{| class="wikitable"\n|+ Caption\n|-\n! Column 1 !! Column 2 !! Column 3\n|-\n|  ||  || \n|-\n|  ||  || \n|}\n'))],
    ['{{ }}', 'Template', wikiEdit(() => mdWrap('{{', '}}'))], ['Reference', 'Reference, listed at the end of the page', wikiEdit(() => mdWrap('<ref>', '</ref>'))],
    barMenu('Insert', 'More parts of a wiki page', () => WIKI_PARTS.map(([label, before, after]) => ({ label, run: wikiEdit(() => after === undefined ? mdInsert(before) : mdWrap(before, after)) }))),
    '|', ['Find', `Find and replace (${MOD}+F)`, () => openFind()], ...(viewMode === 'split' ? [wrapButton()] : [['Copy all', 'Copy the source', copyAll]]), DEFAULT_APP]],
  // Notepad: its menus.
  text: () => [[
    barMenu('File', 'File menu', [
      { label: 'New', run: () => newDocument('txt') }, { label: 'Open…', key: `${MOD}+Alt+O`, run: () => MENU_ACTIONS['open-file']() },
      { label: 'Save', key: `${MOD}+S`, run: saveCurrent }, { label: 'Save as…', run: saveAs }, { label: 'Rename…', key: 'F2', run: () => renameItem(currentFile) },
      { label: 'Print…', key: `${MOD}+P`, run: () => printDocument() }, { label: 'Close', key: `${MOD}+W`, run: () => closeTabs([currentFile]) }]),
    barMenu('Edit', 'Edit menu', () => [
      { label: 'Undo', key: `${MOD}+Z`, run: inEditor(() => editUndo('undo')) }, { label: 'Redo', key: `${MOD}+Shift+Z`, run: inEditor(() => editUndo('redo')) },
      { label: 'Cut', key: `${MOD}+X`, run: inEditor(() => editUndo('cut')) }, { label: 'Copy', key: `${MOD}+C`, run: () => editUndo('copy') },
      { label: 'Paste', key: `${MOD}+V`, run: inEditor(pasteText) }, { label: 'Delete', key: 'Del', run: inEditor(() => editUndo('delete')) },
      { label: 'Find…', key: `${MOD}+F`, run: () => openFind() }, { label: 'Find next', key: 'F3', run: () => findNext() }, { label: 'Find previous', key: 'Shift+F3', run: () => findPrevious() },
      { label: 'Replace…', key: MOD === 'Cmd' ? 'Cmd+Option+F' : 'Ctrl+H', run: () => openFind(true) }, { label: 'Go to…', key: `${MOD}+G`, run: inEditor(codeGoTo) },
      { label: 'Select all', key: `${MOD}+A`, run: inEditor(() => editor.select()) }, { label: 'Time/Date', key: 'F5', run: inEditor(insertDate) }]),
    barMenu('Format', 'Format menu', () => [
      { label: (wrapOn() ? '✓ ' : '') + 'Word wrap', run: inEditor(() => setWrap(!wrapOn())) },
      { label: 'Font', submenu: TEXT_FONTS.map(([name, css]) => ({ label: (textFont().css === css ? '✓ ' : '') + name, run: inEditor(() => setTextFont({ css })) })) },
      { label: 'Font size', submenu: [9, 10, 11, 12, 14, 16, 18, 20, 24, 28, 36].map(size => ({ label: (textFont().size === size ? '✓ ' : '') + size, run: inEditor(() => setTextFont({ size })) })) }]),
    barMenu('View', 'View menu', () => [
      { label: 'Zoom in', run: inEditor(() => setTextFont({ size: Math.min(48, textFont().size + 1) })) }, { label: 'Zoom out', run: inEditor(() => setTextFont({ size: Math.max(7, textFont().size - 1) })) },
      { label: 'Restore default zoom', run: inEditor(() => setTextFont({ size: 11 })) },
      { label: viewMode === 'read' ? 'Edit' : 'Reading view', key: `${MOD}+E`, run: () => setViewMode(viewMode === 'read' ? 'split' : 'read') }]),
    barMenu('Help', 'Help menu', [{ label: 'Keyboard shortcuts', key: 'F1', run: () => openCheatsheet() }]),
  ]],
  // XML Notepad: tree and source are tabs at the bottom.
  xml: () => [[
    typeKey(currentFile) === 'svg' && ['View picture', 'Show the drawing', () => openAs('image')],
    /<(?:[\w.-]+:)?doclang[\s>]/.test(xmlSource().slice(0, 4000)) && ['View page', 'Show the finished page', () => openAs('doclang')],
    ['djvu', 'djv'].includes(typeKey(currentFile)) && ['View pages', 'Show the text as pages', () => openAs('djvu')],
    ['New', 'New XML document', () => newDocument('xml')], ...textStart(), '|',
    ['&lt;/&gt; Element', 'Insert an element, or put one around the selection', inEditor(xmlElement)], ['@ Attribute', 'Insert an attribute in the tag at the cursor', inEditor(xmlAttribute)],
    ['Comment', 'Insert a comment, or make the selection one', inEditor(() => mdWrap('<!-- ', ' -->'))], ['CDATA', 'Insert a CDATA section', inEditor(() => mdWrap('<![CDATA[', ']]>'))], '|',
    ['Format', 'Indent the whole document', inEditor(xmlFormat)], ['Check', 'Look for mistakes', xmlCheck],
    ...(viewMode === 'read' ? ['|', ['Expand all', 'Open every branch', () => xmlExpand(true)], ['Collapse all', 'Close every branch', () => xmlExpand(false)]] : ['|', wrapButton()])]],
  latex: () => {
    const bib = typeKey(currentFile) === 'bib';
    const run = docKind === 'tex' ? wikiEdit : inEditor, wrap = (a, b) => run(() => mdWrap(a, b));
    const end = [['%', 'Comment or uncomment lines', run(codeComment)], '|', ...(viewMode === 'split' || docKind !== 'tex' ? [outlineMenu()] : []), ...findButtons(), wrapButton()];
    if (bib) return [[...textStart(), '|', barMenu('Insert', 'Insert a reference', () => BIB_ENTRIES.map(([label, before, after]) => ({ label, run: inEditor(() => mdWrap(before, after)) }))), ...end]];
    return [[['New', 'New LaTeX document', () => newDocument('tex')], ...textStart(), '|',
      barSelect('Insert a heading', [['', 'Section'], ['chapter', 'Chapter'], ['section', 'Section'], ['subsection', 'Subsection'], ['subsubsection', 'Subsubsection'], ['paragraph', 'Paragraph']], (v) => { docBar.querySelector('[data-id=heading]').value = ''; if (v) wrap(`\\${v}{`, '}')(); }, 'heading'),
      ['<b>B</b>', `Bold (${MOD}+B)`, wrap('\\textbf{', '}')], ['<i>I</i>', `Italic (${MOD}+I)`, wrap('\\textit{', '}')], ['<u>U</u>', 'Underline', wrap('\\underline{', '}')], ['<code>&lt;/&gt;</code>', 'Code in the text', wrap('\\texttt{', '}')], '|',
      ['• List', 'Bulleted list', run(() => texList('itemize'))], ['1. List', 'Numbered list', run(() => texList('enumerate'))], ['❝ Quote', 'Quote', wrap('\\begin{quote}\n', '\n\\end{quote}')], '|',
      ['$x$', 'Formula in the text', wrap('$')], ['∑', 'Formula on its own line', wrap('\\[\n  ', '\n\\]')],
      barMenu('Symbols', 'Insert a part of a formula', () => TEX_SYMBOLS.map(([label, items]) => ({ label, submenu: items.split(' ').map(s => { const [shown, code] = s.split('='); return { label: `${shown}   \\${code}`, run: run(() => mdInsert(code.endsWith('}') ? '\\' + code : `\\${code} `)) }; }) }))),
      barMenu('Insert', 'Insert a block', () => LATEX_BLOCKS.map(([label, before, after]) => ({ label, run: wrap(before, after) }))), ...end, '|',
      ['Check', 'Look for what is not closed, and for labels that are missing', inEditor(texCheck)],
      ...(textKind() === 'latex' && ['tex', 'ltx', 'dtx'].includes(typeKey(currentFile)) ? [['View as PDF', 'Typeset the document and show it', () => openAs('latexpdf')]] : [])]];
  },
  code: () => [[
    languageLabel(), ...textStart(), '|', outlineMenu(), ...findButtons(), '|',
    ['⇤', 'Outdent lines (Shift+Tab)', inEditor(codeOutdent)], ['⇥', 'Indent lines', inEditor(() => codeLines(l => l && codeIndent() + l))],
    ['Comment', 'Comment or uncomment lines', inEditor(codeComment)], '|',
    ['Duplicate line', 'Duplicate the lines', inEditor(() => codeLines(l => l, 'duplicate'))], ['↑ Move', 'Move lines up', inEditor(() => codeMove(-1))],
    ['↓ Move', 'Move lines down', inEditor(() => codeMove(1))], ['Delete line', 'Delete the lines', inEditor(() => codeLines(() => '', 'delete'))], '|',
    ['Trim', 'Remove spaces at the ends of lines', inEditor(() => replaceAllText(editor.value.replace(/[ \t]+$/gm, '')))],
    typeKey(currentFile) === 'json' && ['Format', 'Indent the whole file', inEditor(jsonFormat)],
    ['Copy all', 'Copy the whole file', copyAll], wrapButton()]],
  picture: () => [[['Edit source', 'Edit the drawing as XML', () => openAs('xml')], ['Duplicate', 'Duplicate this file', () => duplicateFile()], DEFAULT_APP]],
  readCode: () => [[
    docEditable && ['Edit', 'Edit this file (Ctrl+E)', () => setViewMode('live')],
    ['Copy all', 'Copy the whole file', copyAll],
    ['Find', `Find and replace (${MOD}+F)`, () => openFind()], ['Duplicate', 'Duplicate this file', () => duplicateFile()], DEFAULT_APP]],
  viewer: () => {
    const v = viewer || {};
    if (TEXT_VIEWERS.includes(docKind) && docEditable) v.edit = () => setViewMode('split');
    const items = v.edit ? [['Edit', `Edit the text (${MOD}+E)`, v.edit], '|'] : docKind === 'latexpdf' ? [['⟳ Typeset', 'Make the PDF again, with the last changes', () => openAs('latexpdf')], ...(texProblems.length ? [barMenu(`Problems (${texProblems.length})`, 'What TeX reported', () => texProblems.map(p => ({ label: (p.line ? `Line ${p.line}: ` : '') + p.text.slice(0, 110), run: () => goToTexProblem(p) })))] : []), '|'] : [];
    if (v.go) {
      const input = document.createElement('input');
      input.className = 'page-input';
      input.value = v.page();
      input.setAttribute('aria-label', 'Page number');
      input.onchange = () => { if (parseInt(input.value, 10)) v.go(parseInt(input.value, 10)); };
      const label = document.createElement('span');
      label.className = 'page-label';
      label.textContent = `of ${v.pages}`;
      items.push(['◀', 'Previous page', () => v.go(v.page() - 1)], input, label, ['▶', 'Next page', () => v.go(v.page() + 1)], '|');
    } else if (v.next) {
      const label = document.createElement('span');
      label.className = 'page-label';
      label.textContent = v.position || '';
      items.push(['◀', 'Previous page', v.prev], label, ['▶', 'Next page', v.next], '|');
    }
    if (v.zoom && !v.fixed) items.push(['−', docKind === 'ebook' ? 'Smaller text' : 'Zoom out', () => v.zoom(-1)], ['+', docKind === 'ebook' ? 'Larger text' : 'Zoom in', () => v.zoom(1)]);
    if (v.fit) items.push(['Fit', 'Switch between page width and whole page', v.fit]);
    if (v.toggleFlow && !v.fixed) items.push([v.flow() === 'scrolled' ? 'Pages' : 'Scroll', 'Switch between pages and continuous scrolling', v.toggleFlow]);
    if (v.find) items.push(docKind === 'csv' || docKind === 'table' ? ['Filter', 'Show only rows with a text', v.find] : ['Find', 'Find text', v.find]);
    if (v.filtered?.()) items.push(['Show all', 'Remove the filter', v.clearFilter]);
    if (v.source) items.push(['XML source', 'Show the XML of this file', v.source]);
    if (v.extract) items.push(['Extract all', 'Unpack into a new folder next to the archive', v.extract]);
    if (v.note) { const note = document.createElement('span'); note.className = 'page-label'; note.textContent = v.note; items.push(note); }
    if (['pdf', 'epub', 'docx', 'xlsx', 'ods', 'csv', 'tsv'].includes(typeKey(currentFile))) items.push('|', ['Convert to Markdown', 'Save the text as a Markdown note', (e) => convertFile(currentFile, e.currentTarget)]);
    items.push('|', DEFAULT_APP);
    return [items];
  },
};
async function copyAll() {
  try {
    await navigator.clipboard.writeText(docKind === 'rtf' ? contentBox.innerText : await currentDocText() ?? '');
    flashLive('copied');
  } catch (e) { showError(String(e)); }
}
// These bars also show while reading; their edits start the editor first.
const inEditor = (run) => async () => {
  if (viewMode !== 'split') await setViewMode('split');
  if (viewMode === 'split') run();
};
const textStart = () => [
  viewMode === 'read' ? ['Edit', `Edit this file (${MOD}+E)`, () => setViewMode('split')] : ['Reading', `Back to the reading view (${MOD}+E)`, () => setViewMode('read')],
  SAVE, ['↶', 'Undo (Ctrl+Z)', inEditor(() => editUndo('undo'))], ['↷', 'Redo (Ctrl+Shift+Z)', inEditor(() => editUndo('redo'))], ...clipboardButtons(),
];
const findButtons = () => [['Find', `Find and replace (${MOD}+F)`, () => openFind()], ['Go to line', `Go to a line number (${MOD}+G)`, inEditor(codeGoTo)]];
const wrapButton = () => ['Wrap', 'Wrap long lines', inEditor(() => setWrap(!wrapOn())), 'wrap'];
// A .txt file can hold LaTeX.
const sourceType = () => docKind === 'tex' && isTxt(currentFile) ? 'tex' : typeKey(currentFile);
const outlineMenu = () => barMenu('Outline', 'Go to a function, class or section', () =>
  codeOutline(viewMode === 'split' ? editor.value : contentBox.querySelector('pre.code')?.textContent || '', sourceType())
    .slice(0, 500).map(({ line, label }) => ({ label, key: String(line), run: () => goToLine(line) })));
function languageLabel() {
  const el = document.createElement('span');
  el.className = 'bar-language';
  el.textContent = typeKey(currentFile);
  return el;
}
const LATEX_BLOCKS = [
  ['Bulleted list', '\\begin{itemize}\n  \\item ', '\n\\end{itemize}\n'], ['Numbered list', '\\begin{enumerate}\n  \\item ', '\n\\end{enumerate}\n'],
  ['Equation', '\\begin{equation}\n  ', '\n\\end{equation}\n'],
  ['Table', '\\begin{table}[ht]\n  \\centering\n  \\begin{tabular}{l|l}\n    ', ' & \\\\\n    \\hline\n    & \\\\\n  \\end{tabular}\n  \\caption{}\n\\end{table}\n'],
  ['Figure', '\\begin{figure}[ht]\n  \\centering\n  \\includegraphics[width=0.8\\textwidth]{', '}\n  \\caption{}\n\\end{figure}\n'],
  ['Citation', '\\cite{', '}'], ['Label', '\\label{', '}'], ['Reference', '\\ref{', '}'], ['Footnote', '\\footnote{', '}'], ['Link', '\\url{', '}'],
  ['Aligned equations', '\\begin{align}\n  ', ' &= \\\\\n    &= \n\\end{align}\n'], ['Matrix', '\\begin{pmatrix}\n  ', ' & \\\\\n   & \n\\end{pmatrix}'],
  ['Code block', '\\begin{verbatim}\n', '\n\\end{verbatim}\n'], ['Theorem', '\\begin{theorem}\n  ', '\n\\end{theorem}\n'], ['Proof', '\\begin{proof}\n  ', '\n\\end{proof}\n'],
  ['Command of your own', '\\newcommand{\\', '}[1]{#1}\n'], ['Another file', '\\input{', '}'], ['Table of contents', '\\tableofcontents\n', ''],
  ['Bibliography', '\\bibliographystyle{plain}\n\\bibliography{', '}\n'],
];
const BIB_ENTRIES = [
  ['Article', '@article{', ',\n  author  = {},\n  title   = {},\n  journal = {},\n  year    = {},\n  volume  = {},\n  pages   = {},\n}\n'],
  ['Book', '@book{', ',\n  author    = {},\n  title     = {},\n  publisher = {},\n  year      = {},\n}\n'],
  ['Conference paper', '@inproceedings{', ',\n  author    = {},\n  title     = {},\n  booktitle = {},\n  year      = {},\n  pages     = {},\n}\n'],
  ['Thesis', '@phdthesis{', ',\n  author = {},\n  title  = {},\n  school = {},\n  year   = {},\n}\n'],
  ['Web page', '@misc{', ',\n  author = {},\n  title  = {},\n  url    = {},\n  year   = {},\n  note   = {},\n}\n'],
];
const TEX_SYMBOLS = [
  ['Structures', 'a/b=frac{}{} √=sqrt{} ∑=sum_{}^{} ∏=prod_{}^{} ∫=int_{}^{} lim=lim_{} x̂=hat{} x⃗=vec{} x̄=overline{} (ⁿₖ)=binom{}{} ℝ=mathbb{R}'],
  ['Greek', 'α=alpha β=beta γ=gamma δ=delta ε=varepsilon ζ=zeta η=eta θ=theta κ=kappa λ=lambda μ=mu ν=nu ξ=xi π=pi ρ=rho σ=sigma τ=tau φ=varphi χ=chi ψ=psi ω=omega Γ=Gamma Δ=Delta Θ=Theta Λ=Lambda Π=Pi Σ=Sigma Φ=Phi Ψ=Psi Ω=Omega'],
  ['Relations', '≤=leq ≥=geq ≠=neq ≈=approx ≡=equiv ∼=sim ∝=propto ∈=in ∉=notin ⊂=subset ⊆=subseteq'],
  ['Operators', '±=pm ×=times ·=cdot ÷=div ∪=cup ∩=cap ∂=partial ∇=nabla ∞=infty ∀=forall ∃=exists ¬=neg ∧=wedge ∨=vee'],
  ['Arrows', '→=rightarrow ←=leftarrow ⇒=Rightarrow ⇔=Leftrightarrow ↦=mapsto ↑=uparrow ↓=downarrow'],
];
// Puts the lines in a list, or takes them out of it.
const texList = (name) => mapLines(editor, lines => {
  if (lines.length > 2 && /^\s*\\begin\{(itemize|enumerate)\}/.test(lines[0]) && /^\s*\\end\{(itemize|enumerate)\}/.test(lines.at(-1)))
    return lines[0].includes(name) ? lines.slice(1, -1).map(l => l.replace(/^\s*\\item ?/, '')) : [lines[0].replace(/itemize|enumerate/, name), ...lines.slice(1, -1), lines.at(-1).replace(/itemize|enumerate/, name)];
  return [`\\begin{${name}}`, ...lines.filter((l, i) => l.trim() || lines.length === 1).map(l => '  \\item ' + l.trim()), `\\end{${name}}`];
});
const openAs = (behavior) => { openOnceAs.set(currentFile, behavior); return openFile(currentFile, false); };
function renderDocBar() {
  let bar = null;
  if (!currentFile) bar = null;
  else if (viewMode === 'rich') bar = docKind;
  else if (viewMode === 'live') bar = 'markdown';
  else if (viewMode === 'split') bar = textKind() || (docKind === 'tex' ? 'latex' : ['markdown', 'wiki', 'doclang'].includes(docKind) ? docKind : 'code');
  else if (docKind === 'html') bar = 'preview';
  else if (docKind === 'wiki' || docKind === 'doclang') bar = docEditable ? docKind : 'readCode';
  else if (docKind === 'tex') bar = docEditable ? 'latex' : 'readCode';
  else if (VIEWER_KINDS.includes(docKind)) bar = 'viewer';
  else if (docKind === 'image' && typeKey(currentFile) === 'svg') bar = 'picture';
  else if (docKind === 'code' && docEditable) bar = textKind();
  else if (['code', 'canvas', 'notebook', 'rtf'].includes(docKind)) bar = 'readCode';
  // Notes have no bar while reading, but here it tells what the file is taken for.
  if (!bar && currentFile && isTxt(currentFile) && docKind === 'markdown') bar = docEditable ? 'markdown' : 'readCode';
  docBar.hidden = !bar;
  docBar.dataset.bar = bar || '';
  docBar.replaceChildren(...(bar ? BARS[bar]().map(barRow) : []));
  if (bar && isTxt(currentFile) && docKind !== 'hex') docBar.lastChild.append(formatSelect());
  const views = !currentFile ? null : DOC_VIEWS[docKind] ? DOC_VIEWS[docKind] : textKind() === 'xml' ? DOC_VIEWS.xml : null;
  const shown = docKind === 'latexpdf' ? 'pdf' : viewMode;
  htmlTabs.hidden = !views;
  htmlTabs.replaceChildren(...(views || []).filter(v => v[0] !== 'pdf' || typeKey(currentFile) !== 'bib').map(([mode, label, title]) => {
    const b = document.createElement('button');
    b.dataset.mode = mode;
    b.textContent = label;
    b.title = title;
    b.classList.toggle('active', mode === shown);
    b.disabled = !['read', 'pdf'].includes(mode) && !docEditable && docKind !== 'latexpdf';
    return b;
  }));
  editorWrap.classList.toggle('nowrap', viewMode === 'split' && docKind !== 'markdown' && !wrapOn());
  docBar.querySelector('[data-id=wrap]')?.classList.toggle('on', wrapOn());
  editorWrap.classList.toggle('notepad', viewMode === 'split' && textKind() === 'text');
  showCaret();
  if (viewMode === 'rich') updateRichBar();
  bookUpdate();
}
htmlTabs.addEventListener('click', (e) => { const { mode } = e.target.dataset; if (mode) (mode === 'pdf' || docKind === 'latexpdf' ? texOpen : setViewMode)(mode); });
const TEX_VIEWS = [['read', 'Page', 'See the document as a page, without TeX'], ['split', 'Source', 'Edit the source, with the page next to it'], ['pdf', 'PDF', 'Typeset the document and show its real pages']];
const DOC_VIEWS = {
  tex: TEX_VIEWS, latexpdf: TEX_VIEWS,
  html: [['rich', 'Normal', 'Edit the page as it looks'], ['split', 'HTML', 'Edit the HTML source'], ['read', 'Preview', 'See the finished page']],
  csv: [['read', 'Table', 'See the rows and columns'], ['split', 'Text', 'Edit the text']],
  diagram: [['read', 'Drawing', 'See the drawing'], ['split', 'Source', 'Edit the source']],
  xml: [['read', 'Tree View', 'See the document as a tree'], ['split', 'XML Source', 'Edit the XML source']],
};
function updateRichBar() {
  if (viewMode !== 'rich' || !rich) return;
  for (const b of docBar.querySelectorAll('button[data-id]')) b.classList.toggle('on', rich.doc.queryCommandState(b.dataset.id));
  const node = rich.range?.startContainer, el = node?.nodeType === 1 ? node : node?.parentElement;
  if (!el?.isConnected) return;
  const cs = getComputedStyle(el), show = (id, value) => {
    const s = docBar.querySelector(`select[data-id=${id}]`);
    if (!s) return;
    if (![...s.options].some(o => o.value === value)) s.add(new Option(value, value));
    s.value = value;
  };
  show('font', cs.fontFamily.split(',')[0].replace(/["']/g, '').trim());
  show('size', String(Math.round(parseFloat(cs.fontSize) * 7.5) / 10));
  if (rich.kind === 'html') show('style', el.closest('h1,h2,h3,h4,h5,h6,pre,address,blockquote')?.localName || 'p');
}
async function saveCurrent() {
  if (viewMode === 'live') { await commitActiveBlock(false); await saveLive(); }
  else await saveNow();
}
function printDocument() {
  if (viewMode === 'rich' && rich?.frame) rich.frame.contentWindow.print();
  else if (viewMode === 'read' && VIEWER_KINDS.includes(docKind)) {
    toast('Opening the default app to print');
    DEFAULT_APP[2]();
  } else printPage();
}

// ---- Markdown and code bar actions ----
// Replaces text so that Undo works.
function replaceText(el, from, to, text, selectFrom = from + text.length, selectTo = selectFrom) {
  el.focus();
  el.setSelectionRange(from, to);
  if (text) document.execCommand('insertText', false, text);
  else if (from !== to) document.execCommand('delete');
  el.setSelectionRange(selectFrom, selectTo);
}
// The source editor, or the paragraph being edited in live mode.
// From the reading view: opens the source at the selected text. Without a place
// to work on, nothing is written: the cursor would be at the start.
async function openAtSelection() {
  const selection = document.getSelection(), text = String(selection || '').trim();
  const line = hasSourceLines() && text && (selection.anchorNode?.parentElement?.closest('[data-line]')?.dataset.line);
  await setViewMode('split');
  if (viewMode !== 'split') return false;
  const at = text ? editor.value.indexOf(text) : -1;
  if (at < 0 || editor.value.includes(text, at + 1)) { if (line) goToLine(+line); toast(line ? 'This is its line. Select the text here, then choose it again' : 'Place the cursor in the source, then choose it again'); return false; }
  goToLine(editor.value.slice(0, at).split('\n').length);
  editor.setSelectionRange(at, at + text.length);
  return true;
}
async function mdTarget() {
  if (viewMode === 'read') return await openAtSelection() ? editor : null;
  if (viewMode === 'split') return editor;
  if (!activeBlockEl) {
    appendBlock();
    for (let i = 0; i < 20 && !activeBlockEl; i++) await new Promise(r => setTimeout(r, 25));
  }
  return activeBlockEl?.querySelector('textarea.block-edit');
}
async function mdWrap(before, after = before) {
  const el = await mdTarget();
  if (!el) return;
  const { selectionStart: a, selectionEnd: b, value } = el, text = value.slice(a, b);
  if (value.slice(a - before.length, a) === before && value.slice(b, b + after.length) === after)
    replaceText(el, a - before.length, b + after.length, text, a - before.length, b - before.length);
  else replaceText(el, a, b, before + text + after, a + before.length, b + before.length);
}
async function mdInsert(text) {
  const el = await mdTarget();
  if (el) replaceText(el, el.selectionEnd, el.selectionEnd, text);
}
function selectedLines(el) {
  const { value } = el;
  const from = value.lastIndexOf('\n', el.selectionStart - 1) + 1;
  // A selection that ends at the start of a line does not include that line.
  const last = el.selectionEnd > el.selectionStart && value[el.selectionEnd - 1] === '\n' ? el.selectionEnd - 1 : el.selectionEnd;
  const end = value.indexOf('\n', last);
  return { from, to: end < 0 ? value.length : end };
}
function mapLines(el, change) {
  const { from, to } = selectedLines(el);
  const text = change(el.value.slice(from, to).split('\n')).join('\n');
  replaceText(el, from, to, text, from, from + text.length);
}
const LINE_PREFIX = /^(\s*)(?:[-*+] \[.\] |[-*+] |\d+[.)] |> )?/;
async function mdPrefix(prefix) {
  const el = await mdTarget();
  if (!el) return;
  const { from, to } = selectedLines(el);
  const numbered = prefix === '1. ', has = (l) => numbered ? /^\s*\d+\. /.test(l) : l.trimStart().startsWith(prefix);
  const lines = el.value.slice(from, to).split('\n');
  const remove = lines.every(l => !l.trim() || has(l)) && lines.some(l => l.trim());
  let n = 0;
  const single = lines.length === 1;
  const text = lines.map(l => !l.trim() && !single ? l : l.replace(LINE_PREFIX, (_, space) => space + (remove ? '' : numbered ? `${++n}. ` : prefix))).join('\n');
  replaceText(el, from, to, text, single ? from + text.length : from, from + text.length);
}
async function mdHeading(level) {
  const el = await mdTarget();
  if (el) mapLines(el, lines => lines.map(l => (level ? '#'.repeat(level) + ' ' : '') + l.replace(/^#{1,6}\s+/, '')));
}
function codeIndent() {
  return /^\t/m.test(editor.value) || !/^ {2}/m.test(editor.value) ? '\t' : /^ {2}\S/m.test(editor.value) ? '  ' : '    ';
}
const codeOutdent = () => codeLines(l => l.replace(/^(\t| {1,4})/, ''));
function codeLines(change, how) {
  const { from, to } = selectedLines(editor), { value } = editor, text = value.slice(from, to);
  if (how === 'duplicate') replaceText(editor, to, to, '\n' + text);
  else if (how === 'delete') { const all = to < value.length; replaceText(editor, all ? from : Math.max(0, from - 1), all ? to + 1 : to, ''); }
  else mapLines(editor, lines => lines.map(change));
}
function codeMove(step) {
  const { value } = editor, { from, to } = selectedLines(editor), text = value.slice(from, to);
  if (step < 0 ? from === 0 : to === value.length) return;
  if (step < 0) {
    const above = value.lastIndexOf('\n', from - 2) + 1;
    replaceText(editor, above, to, text + '\n' + value.slice(above, from - 1), above, above + text.length);
  } else {
    const next = value.indexOf('\n', to + 1), end = next < 0 ? value.length : next, below = value.slice(to + 1, end);
    replaceText(editor, from, end, below + '\n' + text, from + below.length + 1, from + below.length + 1 + text.length);
  }
}
const COMMENTS = {
  '#': 'sh bash zsh py rb pl yaml yml toml conf cfg ini service env r jl ps1 tf mk makefile dockerfile jenkinsfile properties gitignore',
  '--': 'sql pkb pks pls plsql lua hs elm', '%': 'tex sty cls bib bst ltx dtx erl ps', ';': 'asm clj lisp el', "'": 'vb vbs bas', 'REM ': 'bat cmd',
  '<!-- ': 'html htm xhtml xml xsd xsl xslt dclg dclx svg vue wiki wikitext mediawiki mw', '/* ': 'css',
};
function codeComment() {
  const type = sourceType();
  if (type === 'json') { toast('JSON has no comments'); return; }
  const open = Object.keys(COMMENTS).find(c => COMMENTS[c].split(' ').includes(type)) || '//';
  const close = { '<!-- ': ' -->', '/* ': ' */' }[open] || '', start = open.trim();
  mapLines(editor, lines => {
    const used = lines.filter(l => l.trim()), on = used.length && used.every(l => l.trimStart().startsWith(start));
    return lines.map(l => {
      if (!l.trim()) return l;
      const space = l.match(/^\s*/)[0], rest = l.slice(space.length);
      if (!on) return space + start + ' ' + rest + close;
      const text = rest.slice(start.length).replace(/^ /, '');
      return space + (close && text.endsWith(close.trim()) ? text.slice(0, -close.trim().length).trimEnd() : text);
    });
  });
}
async function codeGoTo() {
  const n = parseInt(await ask(`Go to line (1-${editor.value.split('\n').length})`), 10);
  if (n) goToLine(n);
}
function goToLine(n) {
  if (viewMode === 'read') {
    const code = contentBox.querySelector('pre.code');
    if (!code) return;
    const height = code.scrollHeight / Math.max(1, code.textContent.split('\n').length);
    scrollBox.scrollTop += code.getBoundingClientRect().top - scrollBox.getBoundingClientRect().top + (n - 1) * height - 80;
    return;
  }
  const lines = editor.value.split('\n'), line = Math.max(1, Math.min(lines.length, n));
  const at = lines.slice(0, line - 1).join('\n').length + (line > 1 ? 1 : 0);
  editor.focus();
  editor.setSelectionRange(at, at + lines[line - 1].length);
  // The highlighted copy behind the text has the same layout: measure there,
  // so wrapped lines count.
  const walker = document.createTreeWalker(editorBackdrop, NodeFilter.SHOW_TEXT);
  let left = at, node;
  while ((node = walker.nextNode()) && left > node.length) left -= node.length;
  if (node) {
    const range = document.createRange();
    range.setStart(node, Math.min(left, node.length));
    range.setEnd(node, Math.min(left + 1, node.length));
    const y = range.getBoundingClientRect().top - editorBackdrop.getBoundingClientRect().top + editorBackdrop.scrollTop;
    editor.scrollTop = Math.max(0, y - editor.clientHeight / 3);
  }
  showCaret();
}
const wrapOn = () => localStorage.getItem('codeWrap') !== '0';
function setWrap(on) {
  localStorage.setItem('codeWrap', on ? '1' : '0');
  editorWrap.classList.toggle('nowrap', !on);
  docBar.querySelector('[data-id=wrap]')?.classList.toggle('on', on);
}
async function pasteText() {
  try { replaceText(editor, editor.selectionStart, editor.selectionEnd, await navigator.clipboard.readText()); }
  catch { toast(`Press ${MOD}+V to paste`); }
}
const insertDate = () => replaceText(editor, editor.selectionStart, editor.selectionEnd, new Date().toLocaleString([], { dateStyle: 'short', timeStyle: 'short' }));
function replaceAllText(text) {
  if (text === editor.value) return;
  const { scrollTop, selectionStart } = editor;
  replaceText(editor, 0, editor.value.length, text, Math.min(selectionStart, text.length));
  editor.scrollTop = scrollTop;
}
// Font of the Notepad view.
const TEXT_FONTS = [['Monospace', 'ui-monospace, Menlo, monospace'], ['Courier New', "'Courier New', monospace"], ['Arial', 'Arial, sans-serif'],
  ['Verdana', 'Verdana, sans-serif'], ['Georgia', 'Georgia, serif'], ['Times New Roman', "'Times New Roman', serif"]];
function textFont() {
  try { return { css: TEXT_FONTS[0][1], size: 11, ...JSON.parse(localStorage.getItem('textFont') || '{}') }; } catch { return { css: TEXT_FONTS[0][1], size: 11 }; }
}
function setTextFont(change = {}) {
  const font = { ...textFont(), ...change };
  localStorage.setItem('textFont', JSON.stringify(font));
  editorWrap.style.setProperty('--text-font', font.css);
  editorWrap.style.setProperty('--text-size', font.size + 'pt');
}
{
  const { css, size } = textFont(), { style } = document.getElementById('editor-wrap');
  style.setProperty('--text-font', css);
  style.setProperty('--text-size', size + 'pt');
}
function showCaret() {
  const label = document.getElementById('caret-pos');
  if (viewMode !== 'split') { label.textContent = ''; return; }
  const before = editor.value.slice(0, editor.selectionStart);
  label.textContent = `Ln ${before.split('\n').length}, Col ${before.length - before.lastIndexOf('\n')}`;
}
for (const event of ['input', 'keyup', 'click', 'focus', 'select']) document.getElementById('editor').addEventListener(event, showCaret);
document.addEventListener('keydown', (e) => {
  if (viewMode !== 'split' || docKind === 'markdown' || e.altKey || e.shiftKey) return;
  const mod = e.ctrlKey || e.metaKey, key = e.key.toLowerCase();
  const run = mod ? { g: codeGoTo, ...(docKind === 'wiki' ? { b: () => mdWrap("'''"), i: () => mdWrap("''") } : docKind === 'doclang' ? Object.fromEntries([['b', 'bold'], ['i', 'italic'], ['u', 'underline']].map(([k, n]) => [k, () => mdWrap(`<${n}>`, `</${n}>`)])) : isTexSource() ? { b: () => mdWrap('\\textbf{', '}'), i: () => mdWrap('\\textit{', '}') } : {}) }[key] : { f5: textKind() === 'text' && insertDate }[key];
  if (run) { e.preventDefault(); run(); }
});

// ---- Wikitext bar actions ----
const WIKI_PARTS = [
  ['Category', '[[Category:', ']]'], ['Template with values', '\n{{', '\n| name = \n| value = \n}}\n'], ['Formula', '<math>', '</math>'],
  ['Code block', '\n<syntaxhighlight lang="python">\n', '\n</syntaxhighlight>\n'], ['Gallery', '\n<gallery>\nFile:', '|Caption\n</gallery>\n'],
  ['Text without markup', '<nowiki>', '</nowiki>'], ['Comment', '<!-- ', ' -->'], ['Condition', '{{#if: ', ' | shown if it has text | shown if it is empty }}'],
  ['List of references', '\n== References ==\n<references />\n'], ['Horizontal line', '\n----\n'], ['Redirect to a page', '#REDIRECT [[', ']]'],
];
const wikiEdit = (run) => async () => { if (viewMode === 'split' || await openAtSelection()) run(); };
const wikiHeading = (level) => mapLines(editor, lines => lines.map(l => {
  const text = l.replace(/^(=+)\s*(.*?)\s*=+\s*$/, '$2'), marks = '='.repeat(level);
  return level && text.trim() ? `${marks} ${text.trim()} ${marks}` : text;
}));
const wikiPrefix = (mark) => mapLines(editor, lines => {
  const on = lines.some(l => l.trim()) && lines.every(l => !l.trim() || l.startsWith(mark));
  return lines.map(l => !l.trim() && lines.length > 1 ? l : on ? l.slice(1).trimStart() : `${mark} ${l.replace(/^[*#:;]+\s*/, '')}`);
});
const wikiLevel = (by) => mapLines(editor, lines => lines.map(l => {
  const marks = l.match(/^[*#:;]*/)[0];
  if (by < 0) return marks.length > 1 ? l.slice(1) : l.slice(marks.length).trimStart();
  return !l.trim() ? l : marks ? marks.at(-1) + l : ': ' + l;
}));

// ---- XML and JSON bar actions ----
const XML_NAME = /^[\p{L}_:][\p{L}\p{N}_:.-]*$/u;
async function xmlElement() {
  const { selectionStart: a, selectionEnd: b } = editor, name = await ask('Element name');
  if (!name) return;
  if (!XML_NAME.test(name)) { toast('That is not a valid XML name', 'error'); return; }
  editor.setSelectionRange(a, b);
  await mdWrap(`<${name}>`, `</${name}>`);
}
async function xmlAttribute() {
  const at = editor.selectionStart, { value } = editor;
  const open = value.lastIndexOf('<', at - 1), tag = /^<[^\s/>!?]+(?:"[^"]*"|'[^']*'|[^"'>])*?(?=\s*\/?>)/.exec(value.slice(open));
  if (open < 0 || !tag || value.slice(open, at).includes('>')) { toast('Put the cursor in an opening tag first'); return; }
  const name = await ask('Attribute name');
  if (!name) return;
  if (!XML_NAME.test(name)) { toast('That is not a valid XML name', 'error'); return; }
  const end = open + tag[0].length, text = ` ${name}=""`;
  replaceText(editor, end, end, text, end + text.length - 1);
}
const xmlSource = () => viewMode === 'split' ? editor.value : contentBox.querySelector('pre.code')?.textContent || '';
function xmlCheck() {
  const error = xmlError(xmlSource());
  if (!error) { toast('No mistakes found: this is well-formed XML'); return true; }
  inEditor(() => goToLine(error.line))();
  toast(`Line ${error.line}: ${error.message}`, 'error', 7000);
  return false;
}
function xmlFormat() {
  if (xmlError(editor.value)) { xmlCheck(); return; }
  replaceAllText(formatXml(editor.value));
}
function jsonFormat() {
  try { replaceAllText(formatJson(editor.value)); } catch (e) { toast('This is not valid JSON: ' + e.message, 'error', 7000); }
}
function xmlExpand(open) {
  const rows = contentBox.querySelector('.xml-tree')?.getElementsByClassName('branch') || [];
  // The list grows as branches open.
  for (let i = 0; i < rows.length && i < 20000; i++) if (open || i > 0) rows[i].toggle(open);
}
// Put the tree in front of the source; with mistakes, say where they are.
function showXmlTree() {
  if (textKind() !== 'xml') return;
  const code = contentBox.querySelector('.code-view'), source = code.querySelector('pre.code').textContent, error = xmlError(source);
  if (error) {
    const note = document.createElement('div');
    note.className = 'xml-error';
    note.textContent = `This XML has a mistake, so it is shown as text. Line ${error.line}: ${error.message}`;
    contentBox.prepend(note);
    return;
  }
  code.hidden = true;
  contentBox.append(xmlTree(source));
}

// ---- Width of the left bar ----
const SIDEBAR_WIDTH = 280;
function setSidebarWidth(width, save = true) {
  width = Math.round(Math.max(180, Math.min(innerWidth * 0.6, width)));
  document.getElementById('sidebar').style.width = width + 'px';
  if (save) localStorage.setItem('sidebarWidth', width);
}
function changeSidebarWidth(by) {
  toggleSidebar(false);
  setSidebarWidth(document.getElementById('sidebar').offsetWidth + by);
}
setSidebarWidth(parseInt(localStorage.getItem('sidebarWidth'), 10) || SIDEBAR_WIDTH, false);
{
  const grip = document.getElementById('sidebar-grip');
  grip.addEventListener('pointerdown', (e) => {
    e.preventDefault();
    grip.setPointerCapture?.(e.pointerId);
    const offset = document.getElementById('sidebar').offsetWidth - e.clientX;
    const move = (ev) => setSidebarWidth(ev.clientX + offset, false);
    const up = () => {
      grip.removeEventListener('pointermove', move);
      grip.classList.remove('dragging');
      setSidebarWidth(document.getElementById('sidebar').offsetWidth);
    };
    grip.classList.add('dragging');
    grip.addEventListener('pointermove', move);
    grip.addEventListener('pointerup', up, { once: true });
    grip.addEventListener('pointercancel', up, { once: true });
  });
  grip.addEventListener('dblclick', () => setSidebarWidth(SIDEBAR_WIDTH));
}

// Web links open in the browser and links to files in a tab; followed by the
// window itself they would replace the app.
document.addEventListener('click', async (e) => {
  const a = e.target.closest?.('a[href]'), href = a?.getAttribute('href').trim() || '';
  if (!a || e.defaultPrevented || a.download || /^(wikilink|hashtag|blob|data):/i.test(href)) return;
  const page = a.closest('#content, #edit-preview, #live-doc');
  if (href.startsWith('#')) {
    if (!page) return;
    e.preventDefault();
    if (href.length > 1 && !goToPart(href.slice(1), page)) toast('This document has no part named ' + href);
    return;
  }
  e.preventDefault();
  try {
    if (/^(https?|mailto):/i.test(href)) await invoke('open_url', { url: href });
    else if (/^[a-z][a-z0-9+.-]+:/i.test(href) && !/^file:/i.test(href)) toast('Links of this kind cannot be opened: ' + href, 'error');
    else {
      const path = await invoke('resolve_link', { root: currentFolder, href, from: currentFile || '' });
      const opened = await (e.ctrlKey || e.metaKey ? openInNewTab(path) : openFile(path));
      const part = href.split('#')[1];
      // After the scroll position of the file is restored.
      if (part && opened !== false && path === currentFile) setTimeout(() => goToPart(part, { live: liveDocEl, split: editPreview }[viewMode] || contentBox), 50);
    }
  } catch (err) { showError(String(err)); }
});
// Scrolls to the element or heading that `#part` of a link names.
function goToPart(part, page) {
  try { part = decodeURIComponent(part); } catch { /* as it is written */ }
  const headings = [...page.querySelectorAll('h1, h2, h3, h4, h5, h6')];
  const named = (name) => headings.filter(h => headingKey(h.textContent) === headingKey(name));
  const [, name, nth] = part.match(/^(.*)-(\d+)$/) || []; // "part-1": the second one
  const target = page.querySelector(`[id="${CSS.escape(part)}"], a[name="${CSS.escape(part)}"]`) || named(part)[0] || (name && named(name)[nth]);
  target?.scrollIntoView({ block: 'start' });
  return !!target;
}
