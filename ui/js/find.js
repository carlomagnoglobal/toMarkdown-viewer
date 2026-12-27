// Find and replace in the open document: one bar for reading, live editing,
// the source and the visual editor. PDF files and tables have their own search.
// Replacing works on the source, so what you see is what is replaced.

const findBar = document.getElementById('find-bar');
const findInput = document.getElementById('find-input');
const replaceInput = document.getElementById('replace-input');
const findCount = document.getElementById('find-count');
const FIND_MAX = 20000; // places listed; "Replace all" has no limit
const find = { matches: [], at: -1, timer: 0, options: { case: false, word: false } };
const findOpen = () => !findBar.hidden;

// ---- Matching ----
// `loose`: a space in the query is any white space, as lines wrap on a page.
function findPlaces(text, max = Infinity, loose = false) {
  const query = findInput.value;
  if (!query) return [];
  let pattern = query.replace(/[.*+?^${}()|[\]\\\/]/g, '\\$&');
  if (loose) pattern = pattern.replace(/\s+/g, '\\s+');
  const places = [], letter = (c) => !!c && /[\p{L}\p{N}_]/u.test(c);
  for (const m of text.matchAll(new RegExp(pattern, find.options.case ? 'gu' : 'giu'))) {
    const from = m.index, to = from + m[0].length;
    if (find.options.word && ((letter(query[0]) && letter(text[from - 1])) || (letter(query.at(-1)) && letter(text[to])))) continue;
    places.push({ from, to });
    if (places.length >= max) break;
  }
  return places;
}

const FIND_BLOCKS = 'p, li, td, th, h1, h2, h3, h4, h5, h6, pre, dt, dd, blockquote, summary, figcaption, div, section';
const FIND_SKIP = 'script, style, noscript, textarea, select, button, .dg, .katex, .query-embed, .block-append, .block-backdrop';
// The text nodes of a page, and their text with a mark between paragraphs.
function pageText(roots) {
  const nodes = [];
  let text = '', last = null;
  for (const root of roots) {
    const walker = root.ownerDocument.createTreeWalker(root, NodeFilter.SHOW_TEXT);
    for (let n; (n = walker.nextNode());) {
      const parent = n.parentElement;
      if (!n.data || !parent || parent.closest(FIND_SKIP)) continue;
      // What a closed <details> hides is opened when its place is shown.
      if (parent.checkVisibility && !parent.checkVisibility() && !parent.closest('details:not([open])')) continue;
      const block = parent.closest(FIND_BLOCKS);
      if (last && block !== last) text += '\0';
      last = block;
      nodes.push([text.length, n]);
      text += n.data;
    }
  }
  return { nodes, text };
}
// Places in order → ranges.
function toRanges(places, nodes) {
  let i = 0;
  return places.map(({ from, to }) => {
    while (i < nodes.length - 1 && nodes[i + 1][0] <= from) i++;
    let j = i;
    while (j < nodes.length - 1 && nodes[j + 1][0] < to) j++;
    const range = nodes[i][1].ownerDocument.createRange();
    range.setStart(nodes[i][1], from - nodes[i][0]);
    range.setEnd(nodes[j][1], Math.min(to - nodes[j][0], nodes[j][1].length));
    return range;
  });
}
function findRoots() {
  if (viewMode === 'rich') return rich ? [rich.root] : [];
  if (viewMode === 'live') return [liveDocEl];
  if (!viewerWrap.classList.contains('show')) return [contentBox];
  const frames = [...viewerWrap.querySelectorAll('iframe')].map(f => { try { return f.contentDocument?.body; } catch { return null; } });
  return [viewerWrap, ...frames.filter(Boolean)];
}
function collect() {
  if (viewMode === 'split') {
    const places = findPlaces(editor.value, FIND_MAX);
    // The coloured copy behind the text has the same characters.
    const { nodes } = plainNodes(editorBackdrop), ranges = nodes.length ? toRanges(places, nodes) : [];
    return places.map((p, i) => ({ ...p, range: ranges[i] }));
  }
  const { nodes, text } = pageText(findRoots());
  return toRanges(findPlaces(text, FIND_MAX, true), nodes).map(range => ({ range }));
}
function plainNodes(root) {
  const nodes = [], walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  let length = 0;
  for (let n; (n = walker.nextNode());) { if (n.length) nodes.push([length, n]); length += n.length; }
  return { nodes };
}

// ---- Showing ----
const canHighlight = !!(globalThis.Highlight && globalThis.CSS?.highlights);
function unpaint() { if (canHighlight) for (const name of ['find-all', 'find-now']) CSS.highlights.delete(name); }
function paint() {
  unpaint();
  const now = find.matches[find.at];
  if (canHighlight) {
    const here = find.matches.map(m => m.range).filter(r => r && r.startContainer.ownerDocument === document);
    if (here.length) CSS.highlights.set('find-all', new Highlight(...here));
    if (now?.range && now.range.startContainer.ownerDocument === document) {
      const one = new Highlight(now.range);
      one.priority = 1;
      CSS.highlights.set('find-now', one);
    }
  }
  const n = find.matches.length, total = n >= FIND_MAX ? `${n.toLocaleString()}+` : n.toLocaleString();
  findCount.textContent = !findInput.value ? '' : n ? `${(find.at + 1).toLocaleString()} of ${total}` : 'No results';
  findBar.classList.toggle('none', !!findInput.value && !n);
  for (const id of ['find-prev', 'find-next']) document.getElementById(id).disabled = !n;
  for (const id of ['replace-one', 'replace-all']) document.getElementById(id).disabled = !n || !canReplace();
}
const canReplace = () => docEditable && (viewMode === 'split' || viewMode === 'rich');

function scrollerOf(range) {
  const doc = range.startContainer.ownerDocument;
  for (let el = range.startContainer.parentElement; el && el !== doc.body; el = el.parentElement) {
    if (el.scrollHeight > el.clientHeight + 1 && /auto|scroll/.test(doc.defaultView.getComputedStyle(el).overflowY)) return el;
  }
  return doc === document ? activeScroller() : doc.scrollingElement;
}
function reveal() {
  const now = find.matches[find.at];
  if (!now) return;
  if (viewMode === 'split') editor.setSelectionRange(now.from, now.to);
  const { range } = now;
  if (!range) return;
  for (let d = range.startContainer.parentElement?.closest('details'); d; d = d.parentElement?.closest('details')) d.open = true;
  // The copy behind the source follows the editor, which is what scrolls.
  const scroller = viewMode === 'split' ? editor : scrollerOf(range);
  if (viewMode === 'read' && bookReveal(range)) { /* its page is shown */ }
  else if (scroller) {
    const inner = scroller === scroller.ownerDocument.scrollingElement;
    const box = inner ? { top: 0, left: 0 } : scroller.getBoundingClientRect(), at = range.getBoundingClientRect();
    if (at.top < box.top + 8 || at.bottom > box.top + scroller.clientHeight - 8) scroller.scrollTop += at.top - box.top - scroller.clientHeight / 3;
    if (at.left < box.left || at.right > box.left + scroller.clientWidth) scroller.scrollLeft += at.left - box.left - scroller.clientWidth / 3;
  }
  // In a frame, or without highlights, the place is selected instead.
  const doc = range.startContainer.ownerDocument;
  if (viewMode !== 'split' && (doc !== document || !canHighlight)) {
    const sel = doc.getSelection();
    sel.removeAllRanges();
    sel.addRange(range);
  }
}
// The first place from the cursor, or from the top of what is on screen.
function nearest() {
  const { matches } = find;
  if (!matches.length) return -1;
  const i = viewMode === 'split' ? matches.findIndex(m => m.from >= editor.selectionStart)
    : matches.findIndex(m => m.range.getBoundingClientRect().bottom > (m.range.startContainer.ownerDocument === document ? (activeScroller()?.getBoundingClientRect().top ?? 0) : 0));
  return Math.max(0, i);
}
// `move`: look from the cursor and go there. Otherwise only bring the list up to date.
function refreshFind(move) {
  if (!findOpen()) return;
  clearTimeout(find.timer);
  find.matches = collect();
  if (move) find.at = nearest();
  else find.at = find.matches.length ? Math.min(Math.max(find.at, 0), find.matches.length - 1) : -1;
  paint();
  if (move) reveal();
}
function stepFind(by) {
  if (!findOpen() || !findInput.value) { openFind(); return; }
  // Changes inside a frame are not announced.
  if (viewMode === 'rich' || find.matches.some(m => m.range && !m.range.startContainer.isConnected)) refreshFind(false);
  const n = find.matches.length;
  if (!n) return;
  find.at = (find.at + by + n) % n;
  paint();
  reveal();
}
const findNext = () => stepFind(1), findPrevious = () => stepFind(-1);

// ---- Replacing ----
const keepingFocus = (run) => {
  const had = document.activeElement;
  run();
  if (findBar.contains(had)) had.focus({ preventScroll: true });
};
function replaceOne() {
  if (viewMode === 'rich') refreshFind(false);
  const now = find.matches[find.at], text = replaceInput.value;
  if (!now || !canReplace()) return;
  keepingFocus(() => replacePlace(now, text));
  // The next place, not one inside the text just written.
  const inside = findPlaces(text).length;
  find.matches = collect();
  find.at = find.matches.length ? (find.at + inside) % find.matches.length : -1;
  paint();
  reveal();
}
function replacePlace(place, text) {
  if (viewMode === 'split') { replaceText(editor, place.from, place.to, text); return; }
  rich.range = place.range.cloneRange();
  if (text) richExec('insertText', text); else richExec('delete');
}
function replaceEvery() {
  if (!canReplace()) return;
  const text = replaceInput.value;
  let n;
  if (viewMode === 'split') {
    const old = editor.value, places = findPlaces(old), parts = [];
    let from = 0;
    for (const p of places) { parts.push(old.slice(from, p.from), text); from = p.to; }
    n = places.length;
    // One step to undo.
    if (n) keepingFocus(() => replaceAllText(parts.join('') + old.slice(from)));
  } else {
    refreshFind(false);
    n = find.matches.length;
    keepingFocus(() => { for (const place of [...find.matches].reverse()) replacePlace(place, text); });
  }
  refreshFind(false);
  toast(n ? `Replaced ${n.toLocaleString()} ${n === 1 ? 'place' : 'places'} · ${MOD}+Z in the text undoes it` : 'Nothing to replace', n ? 'success' : 'info');
}

// ---- The bar ----
function selectedText() {
  const area = viewMode === 'split' ? editor : activeBlockEl?.querySelector('textarea.block-edit');
  const text = area ? area.value.slice(area.selectionStart, area.selectionEnd) : String((viewMode === 'rich' && rich ? rich.doc : document).getSelection() || '');
  return text.trim() && text.length <= 200 && !text.includes('\n') ? text : '';
}
async function openFind(replace = false) {
  if (document.querySelector('.overlay.show')) return;
  if (!currentFile) { toast('Open a document first'); return; }
  if (viewMode === 'read' && viewer?.find) {
    if (replace) toast('This file can only be searched');
    viewer.find();
    return;
  }
  const inBar = findBar.contains(document.activeElement), text = inBar ? '' : selectedText();
  if (replace && !docEditable) { toast('This file can only be viewed, so there is only Find'); replace = false; }
  if (replace && !canReplace()) {
    const file = currentFile;
    await setViewMode('split');
    if (file !== currentFile || !canReplace()) return;
    toast('Showing the source: this is the text that is replaced');
  }
  if (text) findInput.value = text;
  findBar.hidden = false;
  showReplace(replace);
  if (viewMode === 'live') await commitActiveBlock();
  watch.disconnect();
  for (const el of [contentBox, viewerWrap, liveDocEl, editorBackdrop, document.getElementById('rich-wrap')]) watch.observe(el, { childList: true, subtree: true, characterData: true });
  const field = replace && inBar && findInput.value ? replaceInput : findInput;
  field.focus();
  field.select();
  refreshFind(!inBar);
}
function showReplace(on) {
  document.getElementById('replace-row').hidden = !on;
  const toggle = document.getElementById('find-toggle');
  toggle.textContent = on ? '▾' : '▸';
  toggle.setAttribute('aria-expanded', on);
}
function closeFind() {
  if (!findOpen()) return;
  findBar.hidden = true;
  watch.disconnect();
  clearTimeout(find.timer);
  unpaint();
  const now = find.matches[find.at];
  find.matches = [];
  if (viewMode === 'split') editor.focus({ preventScroll: true });
  else if (viewMode === 'rich' && rich) { if (now) rich.range = now.range.cloneRange(); richFocus(); }
  else findInput.blur();
}
// The page was drawn again: another file or view, or an edit.
const watch = new MutationObserver(() => {
  clearTimeout(find.timer);
  find.timer = setTimeout(() => refreshFind(false), 80);
});

findInput.addEventListener('input', () => refreshFind(true));
findBar.addEventListener('keydown', (e) => {
  if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); closeFind(); }
  else if (e.key === 'Enter' && !e.isComposing && e.target === findInput) { e.preventDefault(); stepFind(e.shiftKey ? -1 : 1); }
  else if (e.key === 'Enter' && !e.isComposing && e.target === replaceInput) { e.preventDefault(); if (e.ctrlKey || e.metaKey) replaceEvery(); else replaceOne(); }
});
for (const [id, run] of Object.entries({
  'find-next': findNext, 'find-prev': findPrevious, 'find-close': closeFind, 'replace-one': replaceOne, 'replace-all': replaceEvery,
  'find-toggle': () => { if (document.getElementById('replace-row').hidden) openFind(true); else showReplace(false); },
})) document.getElementById(id).onclick = run;
for (const name of ['case', 'word']) {
  const button = document.getElementById('find-' + name);
  button.onclick = () => { find.options[name] = !find.options[name]; button.setAttribute('aria-pressed', find.options[name]); refreshFind(true); };
}
// The app's menu has the same shortcuts: one key press must not count twice.
const findCommands = { find: () => openFind(), replace: () => openFind(true), 'find-next': findNext, 'find-previous': findPrevious };
let lastFind = { from: '', time: 0 };
function runFind(name, from) {
  const time = performance.now(), twice = from !== lastFind.from && time - lastFind.time < 100;
  lastFind = { from, time };
  if (!twice) findCommands[name]();
}
document.addEventListener('keydown', (e) => {
  const mac = MOD === 'Cmd', mod = mac ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey;
  let run = null;
  // Option changes the letter on a Mac, so its key is read by place.
  if (mod && !e.shiftKey && !e.altKey && e.key.toLowerCase() === 'f') run = () => runFind('find', 'key');
  else if (mod && !e.shiftKey && (mac ? e.altKey && e.code === 'KeyF' : !e.altKey && e.key.toLowerCase() === 'h')) run = () => runFind('replace', 'key');
  else if (e.key === 'F3' && !mod && !e.altKey) run = () => runFind(e.shiftKey ? 'find-previous' : 'find-next', 'key');
  else if (e.key === 'Escape' && findOpen() && viewMode === 'read' && !document.querySelector('.overlay.show')) run = closeFind;
  if (run) { e.preventDefault(); run(); }
});
