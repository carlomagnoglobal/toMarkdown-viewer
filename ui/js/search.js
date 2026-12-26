// Vault search: the box above the left bar's tabs, its results in the Search
// tab, and ```query blocks. Search terms work as in Obsidian:
// https://obsidian.md/help/plugins/search (src/vault_search.rs).

const searchInput = document.getElementById('search-input');
const searchPane = document.getElementById('search-pane');
const searchBox = document.getElementById('search-results');
const searchOptionsBox = document.getElementById('search-options');

const SEARCH_SORTS = [['', 'Relevance'], ['name', 'File name (A to Z)'], ['name-desc', 'File name (Z to A)'],
  ['modified', 'Modified time (new to old)'], ['modified-asc', 'Modified time (old to new)'],
  ['created', 'Created time (new to old)'], ['created-asc', 'Created time (old to new)']];
const SEARCH_TOGGLES = [
  ['matchCase', 'Match case', 'Only find text with the same capitalization'],
  ['collapse', 'Collapse results', 'Hide the matching text under each file name'],
  ['moreContext', 'Show more context', 'Show more text around each match'],
  ['explain', 'Explain search terms', 'Show in plain words what is searched'],
  ['semantic', 'Search by meaning', 'Find notes about the same subject. Press Enter to search; operators do not apply'],
];
const SEARCH_OPERATORS = [['path:', 'text in the file path'], ['file:', 'text in the file name'], ['tag:', 'notes with a tag'],
  ['line:', 'words on the same line'], ['block:', 'words in the same block'], ['section:', 'words under the same heading'],
  ['task-todo:', 'open tasks'], ['[property]', 'notes with a property'], ['"exact text"', 'words in this order'], ['/regex/', 'a regular expression']];

const searchSettings = (() => { try { return JSON.parse(localStorage.getItem('searchSettings')) || {}; } catch { return {}; } })();
const recentSearches = () => { try { return JSON.parse(localStorage.getItem('recentSearches')) || []; } catch { return []; } };
const SEARCH_PAGE = 100; // files added to the list at a time

let searchTimer = null, searchNumber = 0;
let searchShown = null; // { key, json, results } of the list
let searchFolded = new Map(); // path → folded, where it differs from "Collapse results"
let paneBeforeSearch = 'files-pane';

function rememberSearch() {
  const text = searchInput.value.trim();
  if (text) localStorage.setItem('recentSearches', JSON.stringify([text, ...recentSearches().filter(r => r !== text)].slice(0, 15)));
}
function showSearchPane() {
  const active = document.querySelector('.pane.active')?.id;
  if (active === 'search-pane') return;
  if (active) paneBeforeSearch = active;
  switchTab('search-pane');
}
// Opens the search with the selected text, if there is any.
function openSearch() {
  const field = document.activeElement;
  const inField = field?.matches?.('textarea, input') && field !== searchInput;
  const selected = (inField ? field.value.slice(field.selectionStart ?? 0, field.selectionEnd ?? 0) : field === searchInput ? '' : String(getSelection())).trim();
  document.body.classList.remove('zen');
  toggleSidebar(false);
  showSearchPane();
  // As it is written: more than one word is an exact phrase.
  if (selected && selected.length <= 500) setSearch(/^[\p{L}\p{N}_]+$/u.test(selected) && selected !== 'OR' ? selected : quoted(selected.split('\n')[0].trim()));
  searchInput.focus();
  searchInput.select();
}
const quoted = (text) => '"' + text.replace(/[\\"]/g, '\\$&') + '"';

function setSearch(text) {
  searchInput.value = text;
  startSearch();
}
// Searches for a tag, or for `query` as it is.
function runSearch(query, mode) {
  if (!currentFolder) { showError('Open a vault folder first.'); return; }
  toggleSidebar(false);
  showSearchPane();
  if (searchSettings.semantic !== (mode === 'semantic')) setSearchOption('semantic', mode === 'semantic', false);
  setSearch(mode === 'tag' ? 'tag:' + (/[\s()"]/.test(query) ? quoted('#' + query.replace(/^#/, '')) : '#' + query.replace(/^#/, '')) : query);
  rememberSearch();
}

function setSearchOption(name, value, search = true) {
  searchSettings[name] = value;
  localStorage.setItem('searchSettings', JSON.stringify(searchSettings));
  if (name === 'collapse') searchFolded.clear();
  syncSearchControls();
  if (search) startSearch();
}
function syncSearchControls() {
  const matchCase = document.getElementById('search-case');
  matchCase.classList.toggle('on', !!searchSettings.matchCase);
  matchCase.setAttribute('aria-pressed', String(!!searchSettings.matchCase));
  document.getElementById('search-clear').hidden = !searchInput.value;
  for (const box of searchOptionsBox.querySelectorAll('input')) box.checked = !!searchSettings[box.name];
  document.querySelectorAll('.search-sort').forEach(s => { s.value = searchSettings.sort || ''; });
}

const searchMessage = (text) => { const d = document.createElement('div'); d.className = 'empty-state'; d.textContent = text; return d; };

async function startSearch(refresh = false) {
  clearTimeout(searchTimer);
  syncSearchControls();
  const query = searchInput.value.trim();
  // Higher than those of the page before a reload.
  const number = searchNumber = Math.max(searchNumber + 1, Date.now());
  const current = () => number === searchNumber;
  const head = document.getElementById('search-head'), explained = document.getElementById('search-explained'), count = document.getElementById('search-count');
  if (!query || !currentFolder) {
    head.hidden = explained.hidden = true;
    searchShown = null;
    if (currentFolder) showSearchStart(); else searchBox.replaceChildren(searchMessage('Open a vault to search it.'));
    return;
  }
  if (searchSettings.semantic) return searchByMeaning(query, current);
  // Only replace what is shown when it takes a while.
  const slow = setTimeout(() => { if (current() && !refresh) { head.hidden = false; count.textContent = 'Searching…'; } }, 250);
  try {
    const options = { matchCase: !!searchSettings.matchCase, moreContext: !!searchSettings.moreContext, sort: searchSettings.sort || '', number };
    const root = currentFolder, results = await invoke('vault_search', { root, query, options });
    if (!current() || results.stopped) return;
    head.hidden = false;
    count.textContent = resultCount(results);
    count.title = `in ${results.found.toLocaleString()} file${results.found === 1 ? '' : 's'}`;
    explained.hidden = !searchSettings.explain || !results.explained.length;
    explained.replaceChildren(...results.explained.map(([level, text]) => { const d = document.createElement('div'); d.style.paddingLeft = level * 12 + 'px'; d.textContent = text; return d; }));
    const json = JSON.stringify([results.files, results.found, searchSettings.collapse]), key = root + '\n' + query;
    if (searchShown?.key !== key) searchFolded.clear();
    if (searchShown?.key === key && searchShown.json === json) return; // keeps the place in the list
    const top = searchShown?.key === key ? sidebarScroll().scrollTop : null;
    searchShown = { key, json, results };
    showResults(searchBox, results, { folded: searchFolded, collapse: searchSettings.collapse, empty: 'No matches found.' });
    if (top !== null) sidebarScroll().scrollTop = top;
  } catch (e) {
    if (!current()) return;
    searchShown = null;
    head.hidden = explained.hidden = true;
    searchBox.replaceChildren(searchMessage(String(e)));
  } finally { clearTimeout(slow); }
}
const sidebarScroll = () => document.getElementById('sidebar');
const resultCount = (r) => `${r.matches.toLocaleString()} result${r.matches === 1 ? '' : 's'}`;

async function searchByMeaning(query, current) {
  const head = document.getElementById('search-head');
  head.hidden = document.getElementById('search-explained').hidden = true;
  searchShown = null;
  searchBox.replaceChildren(searchMessage('Searching…'));
  try {
    const hits = await invoke('semantic_search', { root: currentFolder, query });
    if (!current()) return;
    searchBox.replaceChildren(...hits.map(h => {
      const div = document.createElement('div');
      div.className = 'result';
      div.innerHTML = `<div>${escapeHtml(h.path.split('/').pop())}${h.heading ? ' › ' + escapeHtml(h.heading) : ''} (${h.score.toFixed(2)})</div><div class="where">${escapeHtml(h.snippet)}</div>`;
      div.onclick = () => openFile(h.path);
      return div;
    }));
    if (!hits.length) searchBox.replaceChildren(searchMessage('No notes about this were found.'));
  } catch (e) { if (current()) searchBox.replaceChildren(searchMessage(String(e))); }
}

// Without a search term: the recent ones, and what can be written.
function showSearchStart() {
  const section = (title) => { const d = document.createElement('div'); d.className = 'section-title'; d.textContent = title; return d; };
  const row = (html, run) => { const d = document.createElement('div'); d.className = 'result'; d.innerHTML = html; d.onclick = run; return d; };
  const recent = recentSearches(), out = [];
  if (recent.length) {
    const title = section('Recent searches'), clear = document.createElement('button');
    clear.textContent = 'Clear';
    clear.className = 'search-forget';
    clear.onclick = () => { localStorage.removeItem('recentSearches'); showSearchStart(); };
    title.append(clear);
    out.push(title, ...recent.map(r => row(escapeHtml(r), () => { setSearch(r); rememberSearch(); searchInput.focus(); })));
  }
  out.push(section('Search options'), ...SEARCH_OPERATORS.map(([name, what]) => row(`<b>${escapeHtml(name)}</b> <span class="where">${what}</span>`, () => {
    setSearch(name);
    searchInput.focus();
    // The part to write over.
    const inside = /^(\[|"|\/)(.+)(\]|"|\/)$/.exec(name);
    searchInput.setSelectionRange(inside ? 1 : name.length, inside ? 1 + inside[2].length : name.length);
  })));
  searchBox.replaceChildren(...out);
}

// ---- The list ----
function markedText(pieces) {
  return pieces.map(([text, hit]) => {
    if (!hit) return document.createTextNode(text);
    const mark = document.createElement('mark');
    mark.textContent = text;
    return mark;
  });
}
function showResults(box, results, { folded = new Map(), collapse = false, empty = '' } = {}) {
  box.replaceChildren();
  if (!results.files.length) { box.append(searchMessage(empty)); return; }
  let next = 0;
  const more = document.createElement('div');
  more.className = 'result search-more-files';
  const add = () => {
    const files = results.files.slice(next, next + SEARCH_PAGE);
    next += files.length;
    const list = files.map(f => fileResult(f, folded, collapse));
    if (next < results.files.length) more.textContent = `Show more files (${(results.found - next).toLocaleString()} left)`;
    else {
      more.remove();
      if (results.found > next) list.push(searchMessage(`The first ${next.toLocaleString()} of ${results.found.toLocaleString()} files are shown. Add a word to narrow the search.`));
    }
    if (more.isConnected) more.before(...list); else box.append(...list);
  };
  if (results.files.length > SEARCH_PAGE) box.append(more);
  more.onclick = () => { const last = more.previousElementSibling; add(); last?.nextElementSibling?.querySelector('.result')?.focus(); };
  add();
}
function fileResult(file, folded, collapse) {
  const item = document.createElement('div'), name = document.createElement('div');
  item.className = 'search-file';
  name.className = 'result search-name';
  name.title = file.rel;
  const fold = document.createElement('button'), text = document.createElement('span'), count = document.createElement('span');
  fold.className = 'search-fold';
  fold.tabIndex = -1;
  text.className = 'search-title';
  text.append(...markedText(file.name.filter((p, i, all) => !(i === all.length - 1 && !p[1] && p[0] === '.md')).map((p, i, all) => i === all.length - 1 && !p[1] ? [p[0].replace(/\.md$/, ''), false] : p)));
  if (file.folder.length) { const folder = document.createElement('span'); folder.className = 'where'; folder.append(...markedText(file.folder)); text.append(' ', folder); }
  count.className = 'search-badge';
  count.textContent = file.count ? file.count.toLocaleString() : '';
  name.append(fold, text, count);
  name.onclick = () => openMatch(file);
  item.append(name);

  let rows = null;
  const sync = () => {
    const closed = folded.get(file.path) ?? !!collapse;
    fold.textContent = file.rows.length ? (closed ? '▸' : '▾') : '';
    fold.setAttribute('aria-label', closed ? 'Show the matching text' : 'Hide the matching text');
    if (file.rows.length) name.setAttribute('aria-expanded', String(!closed));
    if (!closed && !rows) {
      rows = document.createElement('div');
      let shown = 0;
      for (const row of file.rows) {
        const div = document.createElement('div');
        div.className = 'result search-row';
        div.append(...markedText(row.pieces));
        div.onclick = () => openMatch(file, row);
        shown += Math.max(1, row.pieces.filter(p => p[1]).length);
        rows.append(div);
      }
      if (file.count > shown && file.rows.length) { const rest = searchMessage(`${(file.count - shown).toLocaleString()} more in this file`); rest.classList.add('search-rest'); rows.append(rest); }
      item.append(rows);
    }
    if (rows) rows.hidden = closed;
  };
  const toggle = (closed) => { if (file.rows.length) { folded.set(file.path, closed); sync(); } };
  fold.onclick = (e) => { e.stopPropagation(); toggle(!(folded.get(file.path) ?? !!collapse)); };
  name.onkeydown = (e) => { if (e.key === 'ArrowLeft' || e.key === 'ArrowRight') { e.preventDefault(); toggle(e.key === 'ArrowLeft'); } };
  sync();
  return item;
}

function copyResults() {
  const files = searchShown?.results.files || [];
  const names = files.map(f => f.rel.split('/').pop());
  // The path too when two files have the same name.
  const text = files.map((f, i) => {
    const short = (s) => s.replace(/\.md$/, '');
    return names.filter(n => n === names[i]).length > 1 && f.rel !== names[i] ? `- [[${short(f.rel)}|${short(names[i])}]]` : `- [[${short(names[i])}]]`;
  }).join('\n');
  return navigator.clipboard.writeText(text).then(() => toast(`Copied links to ${files.length.toLocaleString()} files`, 'success'), e => toast('Copy failed: ' + friendlyError(e), 'error'));
}

// ---- Going to a match ----
async function openMatch(file, row) {
  if (searchBox.contains(document.activeElement) || document.activeElement === searchInput) rememberSearch();
  if (file.path !== currentFile && !(await openFile(file.path))) return;
  if (!row) return;
  // After the place where the file was left is restored.
  await new Promise(ok => requestAnimationFrame(() => requestAnimationFrame(ok)));
  if (file.path === currentFile) showMatch(row);
}
const clearMatch = () => globalThis.CSS?.highlights?.delete('search-match');
const letters = (text) => text.toLowerCase().replace(/[^\p{L}\p{N}]/gu, '');
function showMatch(row) {
  clearMatch();
  if (viewMode === 'split') {
    const at = editor.value.split('\n').slice(0, row.line - 1).join('\n').length + (row.line > 1 ? 1 : 0) + row.column;
    goToLine(row.line);
    editor.setSelectionRange(at, at + row.hit.length);
    return;
  }
  const root = viewMode === 'live' ? liveDocEl : contentBox;
  const nodes = [], walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  let text = '';
  for (let n; (n = walker.nextNode());) {
    if (n.parentElement.closest('.dg, .katex, .query-embed, .block-append, textarea')) continue;
    nodes.push([text.length, n]);
    text += n.data;
  }
  // The page has no Markdown marks, so they may be missing in the text.
  const literal = (s) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&').replace(/\s+/g, '\\s+');
  const places = [row.hit, row.hit.replace(/[*_`~=[\]#>|]/g, '').trim()].filter(Boolean)
    .map(h => [...text.matchAll(new RegExp(literal(h), 'gi'))]).find(m => m.length);
  if (!places) return;
  // The one with the same letters before and after it as in the row.
  const first = row.pieces.findIndex(p => p[1]), join = (pieces) => letters(pieces.map(p => p[0]).join(''));
  const before = join(row.pieces.slice(0, first)), after = join(row.pieces.slice(first + 1));
  const same = (a, b, at) => { let n = 0; while (n < Math.min(a.length, b.length) && a.at(at(n)) === b.at(at(n))) n++; return n; };
  let best = null, score = -1;
  for (const m of places.slice(0, 3000)) {
    const end = m.index + m[0].length;
    const s = same(before, letters(text.slice(Math.max(0, m.index - 80), m.index)), n => -1 - n) + same(after, letters(text.slice(end, end + 160)), n => n);
    if (s > score) { score = s; best = m; }
  }
  const point = (at) => { let i = nodes.length - 1; while (i > 0 && nodes[i][0] > at) i--; return [nodes[i][1], Math.min(at - nodes[i][0], nodes[i][1].length)]; };
  const range = document.createRange(), last = point(best.index + best[0].length - 1);
  range.setStart(...point(best.index));
  range.setEnd(last[0], last[1] + 1);
  for (let d = range.startContainer.parentElement?.closest('details'); d; d = d.parentElement?.closest('details')) d.open = true;
  const scroller = activeScroller();
  scroller.scrollTop += range.getBoundingClientRect().top - scroller.getBoundingClientRect().top - scroller.clientHeight / 3;
  if (globalThis.Highlight && CSS.highlights) CSS.highlights.set('search-match', new Highlight(range));
  else { getSelection().removeAllRanges(); getSelection().addRange(range); }
}
document.getElementById('main').addEventListener('mousedown', clearMatch);

// ---- ```query blocks ----
function renderQueries(container, again = false) {
  return Promise.all([...container.querySelectorAll('.query-embed')].filter(el => again || !el.firstChild).map(async el => {
    const query = el.dataset.query;
    const title = document.createElement('div'), list = document.createElement('div');
    title.className = 'query-title';
    list.className = 'query-results';
    let results = null;
    try {
      if (!query) list.append(searchMessage('Write a search term in this block.'));
      else if (!currentFolder) list.append(searchMessage('Open the vault of this note to see the results.'));
      else {
        results = await invoke('vault_search', { root: currentFolder, query, options: {} });
        const json = JSON.stringify(results.files);
        if (el.shownResults === json) return;
        el.shownResults = json;
        showResults(list, results, { empty: 'No matches found.' });
      }
    } catch (e) { list.append(searchMessage(String(e))); }
    title.textContent = query;
    if (results) { const count = document.createElement('span'); count.textContent = resultCount(results); title.append(count); }
    el.replaceChildren(title, list);
  }));
}
// In a note that is being edited, a click on a result does not edit the block.
document.getElementById('live-doc').addEventListener('click', (e) => {
  if (!e.target.closest('.query-results')) return;
  e.stopPropagation();
  e.target.closest('.search-fold, .result')?.onclick(e);
}, true);

let searchRefresh = null;
// Files of the vault changed.
function refreshSearch() {
  clearTimeout(searchRefresh);
  searchRefresh = setTimeout(() => {
    if (searchInput.value.trim() && !searchSettings.semantic && searchPane.classList.contains('active')) startSearch(true);
    renderQueries(viewMode === 'live' ? liveDocEl : contentBox, true);
  }, 700);
}
// Another vault was opened.
function resetSearch() { searchShown = null; startSearch(); }

// ---- Controls ----
searchOptionsBox.append(...SEARCH_TOGGLES.map(([name, label, title]) => {
  const l = document.createElement('label'), box = document.createElement('input');
  box.type = 'checkbox';
  box.name = name;
  box.onchange = () => setSearchOption(name, box.checked);
  l.title = title;
  l.append(box, label);
  return l;
}));
{
  const l = document.createElement('label'), s = document.createElement('select');
  s.className = 'search-sort';
  l.append('Sort', s);
  searchOptionsBox.append(l);
  document.querySelectorAll('.search-sort').forEach(select => {
    select.append(...SEARCH_SORTS.map(([value, label]) => new Option(label, value)));
    select.setAttribute('aria-label', 'Sort the results');
    select.onchange = () => setSearchOption('sort', select.value);
  });
}
document.getElementById('search-case').onclick = () => { setSearchOption('matchCase', !searchSettings.matchCase); searchInput.focus(); };
document.getElementById('search-clear').onclick = () => { rememberSearch(); setSearch(''); searchInput.focus(); };
document.getElementById('search-more').onclick = (e) => {
  searchOptionsBox.hidden = !searchOptionsBox.hidden;
  e.currentTarget.setAttribute('aria-expanded', String(!searchOptionsBox.hidden));
};
document.getElementById('search-menu').onclick = (e) => {
  const r = e.currentTarget.getBoundingClientRect();
  e.stopPropagation();
  showCtx(r.left, r.bottom + 2, [{ label: 'Copy search results', run: copyResults }]);
};
searchInput.addEventListener('focus', () => { if (!searchInput.value.trim()) { showSearchPane(); startSearch(); } });
searchInput.addEventListener('input', () => {
  showSearchPane();
  syncSearchControls();
  clearTimeout(searchTimer);
  if (searchSettings.semantic && searchInput.value.trim()) return; // slow, so only with Enter
  searchTimer = setTimeout(startSearch, searchInput.value.trim() ? 200 : 0);
});
searchInput.addEventListener('keydown', (e) => {
  if (e.isComposing) return;
  if (e.key === 'Enter') { e.preventDefault(); showSearchPane(); rememberSearch(); startSearch(); }
  if (e.key === 'ArrowDown') { e.preventDefault(); showSearchPane(); searchBox.querySelector('.result')?.focus(); }
  if (e.key === 'Escape') {
    e.preventDefault();
    e.stopPropagation();
    if (searchInput.value) { rememberSearch(); setSearch(''); }
    else { searchInput.blur(); switchTab(paneBeforeSearch); }
  }
});
searchBox.addEventListener('keydown', (e) => {
  if (e.key === 'Escape') { e.stopPropagation(); searchInput.focus(); return; }
  if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return;
  e.preventDefault();
  const rows = [...searchBox.querySelectorAll('.result')].filter(r => r.offsetParent);
  const next = rows[rows.indexOf(document.activeElement) + (e.key === 'ArrowDown' ? 1 : -1)];
  if (next) next.focus(); else if (e.key === 'ArrowUp') searchInput.focus();
});
syncSearchControls();
