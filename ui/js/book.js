// Reading mode: whole pages instead of scrolling. A vertical window shows one
// page, a horizontal one shows one, two or three next to each other.
// Texts are laid out in columns; PDF files and comics show their own pages in
// rows; e-books have a reader that already makes pages.

const book = { on: false, before: 'read', shown: null, group: 0, pages: 1, count: 1, anchor: null, file: null, target: null, places: new Map() };
const bookBar = document.getElementById('book-bar');
const bookVertical = () => innerHeight > innerWidth;
const bookChoice = () => { const n = parseInt(localStorage.getItem('bookPages'), 10); return n >= 1 && n <= 3 ? n : 2; };
const bookCount = () => bookVertical() ? 1 : bookChoice();

// How the open document can be shown as pages; null if it cannot.
function bookType() {
  if (!currentFile || viewMode !== 'read') return null;
  if (VIEWER_KINDS.includes(docKind)) {
    if (viewer?.view?.pdfDocument && viewer.go) return 'pdf';
    if (viewer?.restyle) return 'ebook';
    return viewer?.go && viewerWrap.querySelector('.comic') ? 'comic' : null;
  }
  return ['hex', 'image', 'diagram'].includes(docKind) || contentBox.matches('.image-mode, .diagram-file') ? null : 'flow';
}

async function toggleBook(on = !book.on) {
  if (on === book.on) return;
  if (!on) {
    const file = currentFile, at = book.places.get(file), { from } = book;
    bookClose();
    if (book.before === 'read' || viewMode !== 'read' || file !== book.start || !docEditable) return;
    await setViewMode(book.before);
    if (viewMode !== book.before || currentFile !== file || at === undefined) return;
    // Go on at the page that was read; without turning pages, where it was.
    const scroller = activeScroller();
    scroller.scrollTop = at === from.place ? from.top : at * scroller.scrollHeight;
    return;
  }
  if (!currentFile) { showError('Open a document first.'); return; }
  const before = viewMode, file = currentFile, scroller = activeScroller();
  const from = { top: scroller.scrollTop, ratio: scroller.scrollHeight ? scroller.scrollTop / scroller.scrollHeight : 0 };
  if (before !== 'read') { await setViewMode('read'); if (viewMode !== 'read' || currentFile !== file) return; }
  if (!bookType()) {
    toast('Reading mode is for texts, PDF files, e-books and comics');
    if (before !== 'read') await setViewMode(before);
    return;
  }
  // What is at the top of the screen now goes on the first page shown.
  book.anchor = bookType() === 'flow' ? bookCaret(contentBox.getBoundingClientRect().left + parseFloat(getComputedStyle(contentBox).paddingLeft) + 3, scrollBox.getBoundingClientRect().top + 12) : null;
  Object.assign(book, { on: true, before, from, start: file, file, group: 0, target: null });
  if (before !== 'read') { book.anchor = null; book.places.set(file, from.ratio); }
  document.body.classList.add('book');
  document.activeElement?.blur?.();
  bookLayout();
  from.place = book.places.get(file);
}
function bookClose() {
  if (!book.on) return;
  book.on = false;
  const { shown, anchor } = book;
  document.body.classList.remove('book', 'book-flow');
  book.shown = null;
  shown?.undo();
  if (shown?.type === 'flow') {
    scrollBox.scrollLeft = 0;
    const at = anchor && bookRect(anchor);
    scrollBox.scrollTop = at ? scrollBox.scrollTop + at.top - scrollBox.getBoundingClientRect().top - 24 : 0;
  }
}

// ---- Places in a text ----
function bookCaret(x, y) {
  const range = document.caretRangeFromPoint?.(x, y);
  return range && contentBox.contains(range.startContainer) && range.startContainer !== contentBox ? range : null;
}
function bookRect(range) {
  const { startContainer: node, startOffset: at } = range;
  if (!node.isConnected || node === contentBox) return null;
  if (node.nodeType === 3 && node.length) {
    const one = document.createRange(), from = Math.min(at, node.length - 1);
    one.setStart(node, from);
    one.setEnd(node, from + 1);
    const rect = one.getClientRects()[0];
    if (rect) return rect;
  }
  const el = node.nodeType === 1 ? node.childNodes[at]?.getClientRects ? node.childNodes[at] : node : node.parentElement;
  return el.getClientRects()[0] || null;
}
const bookPageOf = (rect) => Math.max(0, Math.floor((rect.left - scrollBox.getBoundingClientRect().left + scrollBox.scrollLeft + 2) / book.shown.slot));
// The page with the end of the text.
function bookLastPage() {
  let node = contentBox, page = 0;
  const walker = document.createTreeWalker(contentBox, NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT);
  while (walker.lastChild()) { /* to the deepest */ }
  for (let i = 0; i < 40 && (node = walker.currentNode) !== contentBox; i++) {
    let rect = null;
    if (node.nodeType === 1) rect = [...node.getClientRects()].pop();
    else if (node.data.trim()) { const r = document.createRange(); r.selectNodeContents(node); rect = [...r.getClientRects()].pop(); }
    if (rect && (rect.width || rect.height)) { page = Math.max(page, bookPageOf(rect)); if (node.nodeType === 3) break; }
    if (!walker.previousNode()) break;
  }
  return page + 1;
}

// ---- Layout ----
function bookFlow() {
  const n = book.count, step = Math.floor(scrollBox.clientWidth / n) * n, slot = step / n, height = scrollBox.clientHeight;
  const font = parseFloat(getComputedStyle(contentBox).fontSize) || 16;
  const text = Math.floor(Math.min(slot - 2 * Math.max(20, Math.min(60, slot * 0.07)), font * 48));
  for (const [name, value] of Object.entries({ width: step, height, text, gap: slot - text })) scrollBox.style.setProperty('--book-' + name, value + 'px');
  if (book.shown?.type !== 'flow') {
    const end = document.createElement('div');
    end.id = 'book-end';
    scrollBox.append(end);
    book.shown = { type: 'flow', el: scrollBox, undo: () => end.remove(), end };
  }
  Object.assign(book.shown, { step, slot });
  // WebKit breaks pages differently when it only updates a layout: start anew.
  const { display } = scrollBox.style;
  scrollBox.style.display = 'none';
  void scrollBox.offsetHeight;
  scrollBox.style.display = display;
  book.shown.end.style.left = '0px';
  book.pages = bookLastPage();
  // So that the last pages can be at the left too.
  book.shown.end.style.left = Math.ceil(book.pages / n) * step - 1 + 'px';
  const rect = book.anchor && bookRect(book.anchor);
  const page = rect ? bookPageOf(rect) : Math.floor((book.places.get(currentFile) || 0) * book.pages + 0.01);
  bookGo(Math.floor(page / n), false);
}
function bookRows(type) {
  const el = viewerWrap.querySelector(type === 'pdf' ? '.pdf-scroll' : '.comic'), now = viewer, page = now.page();
  if (book.shown?.el !== el) {
    book.shown?.undo();
    const scale = type === 'pdf' ? now.view.currentScaleValue : null;
    book.shown = { type, el, undo: () => {
      if (!el.isConnected || viewer !== now) return;
      const at = Math.min(book.group * book.count + 1, now.pages);
      el.classList.remove('book-rows');
      if (scale) now.view.currentScaleValue = scale;
      now.go(at);
    } };
    el.classList.add('book-rows');
    el.addEventListener('scroll', () => { if (book.shown?.el === el) bookScrolled(); }, { passive: true });
  }
  el.style.setProperty('--book-count', book.count);
  el.style.setProperty('--book-height', el.clientHeight + 'px');
  book.pages = now.pages;
  bookGo(Math.floor((page - 1) / book.count), false);
}
// PDF pages have their size from the scale: the largest at which they all fit.
function bookFitPdf(group) {
  const { view } = viewer, { el } = book.shown;
  let wide = 0, high = 0;
  for (let i = group * book.count; i < Math.min(book.pages, (group + 1) * book.count); i++) {
    const page = view.getPageView(i);
    wide = Math.max(wide, page.width / view.currentScale);
    high = Math.max(high, page.height / view.currentScale);
  }
  const scale = Math.min((el.clientHeight - 12) / high, (el.clientWidth / book.count - 10) / wide);
  if (scale > 0 && isFinite(scale) && Math.abs(scale / view.currentScale - 1) > 0.003) view.currentScale = scale;
}
function bookBook() {
  const { renderer } = viewer.view, el = viewer.view;
  if (book.shown?.el !== el) {
    book.shown?.undo();
    const flow = renderer.getAttribute('flow');
    book.shown = { type: 'ebook', el, undo: () => {
      if (!el.isConnected) return;
      for (const name of ['max-column-count', 'max-inline-size']) renderer.removeAttribute(name);
      if (flow) renderer.setAttribute('flow', flow);
    } };
    if (!viewer.fixed) renderer.setAttribute('flow', 'paginated');
  }
  if (viewer.fixed) return; // its pages are made in pairs
  const set = (name, value) => { if (renderer.getAttribute(name) !== String(value)) renderer.setAttribute(name, value); };
  set('max-inline-size', Math.floor(Math.min(viewerWrap.clientWidth / book.count, 860)) + 'px');
  set('max-column-count', book.count);
}
function bookLayout() {
  if (!book.on) return;
  if (!currentFile || viewMode !== 'read') { bookClose(); return; }
  book.count = bookCount();
  if (book.file !== currentFile) Object.assign(book, { file: currentFile, anchor: null, group: 0, target: null });
  const type = bookType();
  if (book.shown && book.shown.type !== type) { book.shown.undo(); book.shown = null; }
  document.body.classList.toggle('book-flow', type === 'flow');
  bookDraw(type);
  if (type === 'flow') bookFlow(); else if (type === 'ebook') bookBook(); else if (type) bookRows(type);
  bookLabel();
}
let bookTimer = null;
function bookUpdate() { // after a change of the document, the mode or the window
  if (!book.on) return;
  if (!currentFile || viewMode !== 'read') { bookClose(); return; }
  clearTimeout(bookTimer);
  bookTimer = setTimeout(bookLayout, 40);
}

// ---- Turning pages ----
function bookGo(group, byUser = true) {
  const { shown } = book;
  if (!shown || shown.type === 'ebook') return;
  const last = Math.max(0, Math.ceil(book.pages / book.count) - 1);
  book.group = group = Math.max(0, Math.min(last, group));
  if (shown.type === 'flow') {
    book.target = group * shown.step;
    shown.el.scrollTo({ left: book.target, top: 0, behavior: 'instant' });
    book.places.set(currentFile, group * book.count / book.pages);
    if (byUser) {
      const box = shown.el.getBoundingClientRect(), style = getComputedStyle(contentBox);
      book.anchor = bookCaret(box.left + parseFloat(style.paddingLeft) + 3, box.top + parseFloat(style.paddingTop) + 8);
      // Between two paragraphs the text found can be of the page before.
      const rect = book.anchor && bookRect(book.anchor);
      if (!rect || Math.floor(bookPageOf(rect) / book.count) !== group) book.anchor = null;
    }
  } else {
    if (shown.type === 'pdf') bookFitPdf(group);
    book.target = group * shown.el.clientHeight;
    shown.el.scrollTo({ top: book.target, left: 0, behavior: 'instant' });
  }
  bookLabel();
}
function bookTurn(by) {
  if (book.shown?.type === 'ebook') { if (by > 0) viewer.next(); else viewer.prev(); } else bookGo(book.group + by);
}
// Links, the contents and searches scroll to a place: show all of its page.
let bookSettle = null;
function bookScrolled() {
  if (!book.on || !book.shown) return;
  const { el, type, step } = book.shown, at = () => type === 'flow' ? el.scrollLeft : el.scrollTop;
  clearTimeout(bookSettle);
  if (book.target !== null && Math.abs(at() - book.target) < 2) return;
  bookSettle = setTimeout(() => {
    if (!book.on || book.shown?.el !== el) return;
    if (type !== 'flow') bookGo(Math.floor((at() + 64) / el.clientHeight));
    else bookGo(at() > book.group * step ? Math.ceil((at() - 2) / step) : Math.floor((at() + 2) / step));
  }, 90);
}
// For the search in the document.
function bookReveal(range) {
  if (!book.on || book.shown?.type !== 'flow') return false;
  const rect = range.getClientRects()[0];
  if (rect) bookGo(Math.floor(bookPageOf(rect) / book.count));
  return true;
}

// ---- The bar ----
function bookLabel() {
  if (!book.on) return;
  const label = document.getElementById('book-label'), { type } = book.shown || {};
  const first = book.group * book.count + 1, last = Math.min(book.pages, first + book.count - 1);
  label.textContent = !type ? 'This document has no pages' : type === 'ebook' ? String(viewer?.position ?? '')
    : `${first === last ? `Page ${first}` : `Pages ${first}–${last}`} of ${book.pages}`;
  document.getElementById('book-progress').style.width = !type ? '0' : type === 'ebook' ? parseFloat(viewer?.position) + '%' : last / book.pages * 100 + '%';
  for (const [id, end] of [['prev', book.group === 0], ['next', last >= book.pages]])
    for (const b of document.querySelectorAll(`[data-book=${id}]`)) b.disabled = !type || (type !== 'ebook' && end);
}
function bookDraw(type) {
  const vertical = bookVertical(), choice = bookBar.querySelector('.book-count');
  choice.hidden = vertical || !type || (type === 'ebook' && viewer.fixed);
  for (const b of choice.children) b.setAttribute('aria-pressed', String(+b.dataset.count === book.count));
  bookBar.querySelector('.book-size').hidden = !['flow', 'ebook'].includes(type) || (type === 'ebook' && viewer.fixed);
}
function setBookPages(n) {
  localStorage.setItem('bookPages', n);
  if (!book.on) return;
  if (bookVertical()) toast('A vertical window shows one page');
  bookLayout();
}
function bookText(by) {
  if (book.shown?.type === 'ebook') viewer.zoom(by);
  else { setFontSize((parseInt(localStorage.getItem('fontSize'), 10) || 16) + by); bookLayout(); }
}
document.getElementById('main').addEventListener('click', (e) => {
  const b = e.target.closest('[data-book], [data-count]');
  if (!b) return;
  if (b.dataset.count) setBookPages(+b.dataset.count);
  else ({ prev: () => bookTurn(-1), next: () => bookTurn(1), smaller: () => bookText(-1), larger: () => bookText(1), close: () => toggleBook(false) })[b.dataset.book]();
  b.blur(); // the keys turn pages again
});
document.getElementById('tabs-book').addEventListener('click', () => toggleBook());

// ---- Keys, wheel and touch ----
function bookKey(e) {
  if (!book.on || e.ctrlKey || e.metaKey || e.altKey || e.defaultPrevented) return;
  if (e.target.closest?.('input, textarea, select, [contenteditable="true"]')) return;
  if (document.querySelector('.overlay.show, [id$="-overlay"].show, #lightbox.show, #dg-full') || document.getElementById('ctx-menu').style.display === 'block') return;
  if (e.key === 'Escape' && !document.getElementById('find-bar').hidden) return;
  const ebook = book.shown?.type === 'ebook', end = Math.ceil(book.pages / book.count);
  const run = {
    ArrowRight: () => bookTurn(1), ArrowDown: () => bookTurn(1), PageDown: () => bookTurn(1), ArrowLeft: () => bookTurn(-1), ArrowUp: () => bookTurn(-1), PageUp: () => bookTurn(-1),
    ' ': () => bookTurn(e.shiftKey ? -1 : 1), Escape: () => toggleBook(false),
    ...(ebook ? { Home: () => viewer.view.goToFraction?.(0), End: () => viewer.view.goToFraction?.(1) } : { Home: () => bookGo(0), End: () => bookGo(end) }),
    1: () => setBookPages(1), 2: () => setBookPages(2), 3: () => setBookPages(3),
  }[e.key];
  if (!run || (!book.shown && e.key !== 'Escape')) return;
  e.preventDefault();
  e.stopImmediatePropagation();
  run();
}
window.addEventListener('keydown', bookKey, true);
let bookWheeled = 0, bookWheelSum = 0;
function bookWheel(e) {
  if (!book.on || !book.shown || e.ctrlKey || e.target.closest?.('#book-bar, .overlay, #lightbox, #ctx-menu, #find-bar')) return;
  e.preventDefault();
  // A touchpad sends many small steps for one movement.
  const now = Date.now(), by = Math.abs(e.deltaY) > Math.abs(e.deltaX) ? e.deltaY : e.deltaX;
  if (now - bookWheeled > 400) bookWheelSum = 0;
  if (now - bookWheeled < 220 && bookWheelSum === 0) return;
  bookWheelSum += e.deltaMode ? by * 40 : by;
  if (Math.abs(bookWheelSum) < 40) { bookWheeled = now - 220; return; }
  bookWheeled = now;
  bookTurn(Math.sign(bookWheelSum));
  bookWheelSum = 0;
}
const mainBox = document.getElementById('main');
mainBox.addEventListener('wheel', bookWheel, { passive: false });
let bookTouch = null;
mainBox.addEventListener('touchstart', (e) => { bookTouch = book.on && e.touches.length === 1 ? e.touches[0] : null; }, { passive: true });
mainBox.addEventListener('touchend', (e) => {
  if (!bookTouch || !book.on) return;
  const dx = e.changedTouches[0].clientX - bookTouch.clientX, dy = e.changedTouches[0].clientY - bookTouch.clientY;
  bookTouch = null;
  if (Math.abs(dx) > 50 && Math.abs(dx) > Math.abs(dy) * 1.5 && !String(getSelection())) bookTurn(dx < 0 ? 1 : -1);
}, { passive: true });

// ---- What changes the pages ----
{
  const text = document.getElementById('content'), scroll = document.getElementById('scroll');
  new MutationObserver(bookUpdate).observe(text, { childList: true, subtree: true });
  new MutationObserver(bookUpdate).observe(text, { attributes: true, attributeFilter: ['style', 'class'] });
  text.addEventListener('load', bookUpdate, true);
  text.addEventListener('toggle', bookUpdate, true);
  scroll.addEventListener('scroll', () => { if (book.shown?.type === 'flow') bookScrolled(); }, { passive: true });
  const size = new ResizeObserver(bookUpdate);
  size.observe(scroll);
  size.observe(document.getElementById('viewer-wrap'));
  addEventListener('resize', bookUpdate);
  document.fonts?.addEventListener?.('loadingdone', bookUpdate);
}
