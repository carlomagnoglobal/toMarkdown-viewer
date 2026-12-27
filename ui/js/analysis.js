// Text analysis: the sections made by src/text_analysis.rs and
// src/vault_metrics.rs, in groups of tabs, with tables to sort, filter, save
// and click. Also the colors of the vault graph by what the notes are like.

const sizeText = (n) => n < 1024 ? `${n} B` : n < 1048576 ? `${(n / 1024).toFixed(1)} KB` : n < 1073741824 ? `${(n / 1048576).toFixed(1)} MB` : `${(n / 1073741824).toFixed(1)} GB`;
const make = (tag, props = {}, ...children) => { const el = Object.assign(document.createElement(tag), props); el.append(...children); return el; };

function cellText(value, kind) {
  if (value === null) return '–';
  if (kind === 'size') return sizeText(value);
  if (kind === 'percent') return value.toFixed(1) + '%';
  if (kind === 'change') return (value > 0 ? '+' : '') + value.toLocaleString();
  return typeof value === 'number' ? value.toLocaleString() : value;
}

// ---- Tabs ----
// `at`: { groups, tabs, body } elements. `context`: { sections, open(row action, …) }.
function showAnalysis(at, context) {
  const { sections } = context, names = [...new Set(sections.map(s => s.group))], pages = new Map(), last = {};
  context.pages = pages;
  const tabKeys = (e) => {
    if (e.key !== 'ArrowRight' && e.key !== 'ArrowLeft') return;
    const all = [...e.currentTarget.children], i = all.indexOf(document.activeElement);
    if (i >= 0) { const next = all[(i + (e.key === 'ArrowRight' ? 1 : -1) + all.length) % all.length]; next.focus(); next.click(); e.preventDefault(); }
  };
  const mark = (el, i) => [...el.children].forEach((b, j) => { b.classList.toggle('active', i === j); b.setAttribute('aria-selected', i === j); });
  function showGroup(name) {
    mark(at.groups, names.indexOf(name));
    const own = sections.filter(s => s.group === name);
    at.tabs.replaceChildren(...own.map(s => { const b = make('button', { textContent: s.label.replace(/\d{4,}/, n => (+n).toLocaleString()), onclick: () => showPage(s) }); b.setAttribute('role', 'tab'); return b; }));
    showPage(own.find(s => s.id === last[name]) ?? own[0]);
  }
  function showPage(s) {
    last[s.group] = s.id;
    context.last = s.id;
    mark(at.tabs, sections.filter(x => x.group === s.group).indexOf(s));
    // Kept, with its filter and order.
    if (!pages.has(s.id)) pages.set(s.id, sectionPage(s, context));
    at.body.replaceChildren(pages.get(s.id));
    at.body.scrollTop = 0;
  }
  context.show = (id) => { const s = sections.find(s => s.id === id); if (s) { last[s.group] = id; showGroup(s.group); } };
  at.groups.replaceChildren(...names.map(n => { const b = make('button', { textContent: n, onclick: () => showGroup(n) }); b.setAttribute('role', 'tab'); return b; }));
  at.groups.onkeydown = at.tabs.onkeydown = tabKeys;
  context.show(context.start && sections.some(s => s.id === context.start) ? context.start : sections[0].id);
}

function sectionPage(section, context) {
  const page = make('div', { className: 'analysis-page' });
  for (const text of section.notes) page.append(make('p', { className: 'analysis-note', textContent: text }));
  context.controls?.[section.id]?.(page, section);
  addTables(page, section, context);
  return page;
}
function addTables(page, section, context) {
  let before = null;
  for (const t of section.tables) {
    const table = analysisTable(t, section, context);
    if (before) before.next = table;
    before = table;
    page.append(table.element);
  }
}

// ---- Tables ----
const cellClass = (kind) => kind === 'code' ? 'mono' : kind; // `code` has a style of its own
const TABLE_STEP = 200; // rows shown at first, and more with each click
function analysisTable(table, section, context) {
  const box = make('section', { className: 'analysis-table' }), self = { element: box, next: null };
  const name = table.title || section.label.replace(/ \([\d.,\s]+\)$/, '');
  let filter = '', sort = null, limit = TABLE_STEP;
  const count = make('span', { className: 'analysis-count' }), body = make('tbody'), head = make('tr');
  const input = make('input', { type: 'search', placeholder: 'Filter…', oninput: () => { filter = input.value.toLowerCase(); limit = TABLE_STEP; draw(); } });
  input.setAttribute('aria-label', `Filter ${name}`);
  const more = make('button', { className: 'analysis-more', onclick: () => { limit += TABLE_STEP * 5; draw(); } });
  if (table.title) box.append(make('h4', { textContent: `${table.title} (${table.rows.length.toLocaleString()})` }));
  if (!table.rows.length) { if (table.none) box.append(make('p', { className: 'analysis-note', textContent: table.none })); self.setFilter = () => {}; return self; }
  const summary = section.id === 'summary';
  const bar = make('div', { className: 'analysis-bar' });
  if (!summary && table.rows.length > 8) bar.append(input, count);
  bar.append(make('button', { textContent: 'Save as CSV…', onclick: () => saveCsv(name, table, sorted()) }));
  box.append(bar);
  table.columns.forEach((c, i) => {
    const th = make('th', { className: cellClass(c.kind) });
    th.scope = 'col';
    if (summary || !c.name) th.textContent = c.name;
    else th.append(make('button', { textContent: c.name, title: 'Sort by this column', onclick: () => {
      const down = sort?.i === i ? !sort.down : !['text', 'code'].includes(c.kind);
      sort = { i, down };
      [...head.children].forEach((h, j) => h.setAttribute('aria-sort', i === j ? (down ? 'descending' : 'ascending') : 'none'));
      draw();
    } }));
    head.append(th);
  });
  function sorted() {
    let rows = filter ? table.rows.filter(r => r.cells.some(c => String(c).toLowerCase().includes(filter))) : table.rows;
    if (sort) {
      const { i, down } = sort, order = (a, b) => typeof a === 'number' && typeof b === 'number' ? a - b : String(a).localeCompare(String(b), undefined, { numeric: true });
      const last = (r) => r.cells[0] === 'Total' ? 2 : r.cells[i] === null ? 1 : 0; // always at the end
      rows = [...rows].sort((a, b) => last(a) - last(b) || (down ? -1 : 1) * order(a.cells[i], b.cells[i]));
    }
    return rows;
  }
  function draw() {
    const rows = sorted();
    count.textContent = `${rows.length.toLocaleString()} of ${table.rows.length.toLocaleString()}`;
    body.replaceChildren(...rows.slice(0, limit).map(row));
    more.hidden = rows.length <= limit;
    more.textContent = `Show more (${(rows.length - limit).toLocaleString()} left)`;
  }
  function row(r) {
    const tr = make('tr');
    if (r.cells[0] === 'Total') tr.className = 'total';
    // The column that says what a click opens; numbers in front of it do not.
    const main = table.columns.findIndex(c => ['text', 'code'].includes(c.kind));
    r.cells.forEach((value, i) => {
      const { kind } = table.columns[i], td = make('td', { className: cellClass(kind) }), text = cellText(value, kind);
      if (kind === 'bar') { const bar = make('i'); bar.style.width = Math.max(1, value) + '%'; td.append(bar); td.title = String(value); }
      else if (r.open && i === main) {
        const b = make('button', { className: 'analysis-open' + (kind === 'code' ? ' mono' : ''), textContent: text || '(empty)', onclick: () => context.open(r.open, { tr, table: self, row: r }) });
        td.append(b);
      } else if (kind === 'code') td.append(make('code', { textContent: text }));
      else td.textContent = text;
      tr.append(td);
    });
    return tr;
  }
  self.setFilter = (text) => { input.value = text; filter = text.toLowerCase(); limit = TABLE_STEP; draw(); box.scrollIntoView({ block: 'nearest' }); };
  box.append(make('table', {}, make('thead', {}, head), body), more);
  draw();
  return self;
}

// Open or close more about a row, under it.
function rowDetail(tr, fill) {
  const button = tr.querySelector('.analysis-open');
  if (tr.nextElementSibling?.classList.contains('detail')) { tr.nextElementSibling.remove(); button.setAttribute('aria-expanded', 'false'); return; }
  const td = make('td', { colSpan: tr.children.length }), detail = make('tr', { className: 'detail' }, td);
  tr.after(detail);
  button.setAttribute('aria-expanded', 'true');
  Promise.resolve(fill(td)).catch(e => { td.textContent = friendlyError(e); });
}

function csvText(table, rows) {
  // A text that starts like a formula is run by spreadsheets.
  const cell = (v) => { const s = v === null ? '' : typeof v === 'number' ? String(v) : /^[=+@\t\r-]/.test(v) ? "'" + v : v.trim(); return /[",\n\r]/.test(s) ? '"' + s.replace(/"/g, '""') + '"' : s; };
  return [table.columns.map(c => c.name), ...rows.map(r => r.cells)].map(r => r.map(cell).join(',')).join('\r\n') + '\r\n';
}
async function saveCsv(name, table, rows) {
  const bytes = new TextEncoder().encode('\ufeff' + csvText(table, rows));
  let data = '';
  for (let i = 0; i < bytes.length; i += 32768) data += String.fromCharCode(...bytes.subarray(i, i + 32768));
  try {
    const file = await invoke('save_attachment', { name: name + '.csv', data: btoa(data) });
    if (file) toast('Saved ' + file);
  } catch (e) { toast(friendlyError(e), 'error', 6000); }
}

function sectionsMarkdown(sections) {
  const cell = (v, kind) => { const s = cellText(v, kind).replace(/\|/g, '\\|').replace(/\n/g, ' '); return kind === 'code' ? '`' + s.replace(/`/g, "'") + '`' : s; };
  return sections.map(s => [`## ${s.label}`, ...s.notes, ...s.tables.filter(t => t.rows.length).map(t => (t.title ? `### ${t.title}\n\n` : '')
    + `| ${t.columns.map(c => c.name).join(' | ')} |\n|${' --- |'.repeat(t.columns.length)}\n` + t.rows.map(r => `| ${r.cells.map((v, i) => cell(v, t.columns[i].kind)).join(' | ')} |`).join('\n'))].join('\n\n')).join('\n\n') + '\n';
}

// ---- Places in the open document ----
const isWordChar = (c) => !!c && /[\p{L}\p{N}]/u.test(c);
// Every place of a word or phrase: { line, text }. Markup may stand between two words.
function placesOf(content, word) {
  const parts = word.split(/\s+/).map(w => w.replace(/[.*+?^${}()|[\]\\\/-]/g, '\\$&').replace(/'/g, "['’]"));
  const find = new RegExp(parts.join('[\\s*_`~|()\\[\\]"\'’“”,>]{1,8}'), 'giu'), places = [];
  let line = 1, seen = 0;
  for (const m of content.matchAll(find)) {
    const end = m.index + m[0].length;
    if ((isWordChar(word[0]) && isWordChar(content[m.index - 1])) || (isWordChar(word.at(-1)) && isWordChar(content[end]))) continue;
    for (let i = content.indexOf('\n', seen); i >= 0 && i < m.index; i = content.indexOf('\n', i + 1)) { line++; seen = i + 1; }
    const from = content.lastIndexOf('\n', m.index - 1) + 1, to = content.indexOf('\n', end);
    places.push({ line, text: content.slice(from, to < 0 ? undefined : to), at: m.index - from, length: m[0].length });
  }
  return places;
}
function listPlaces(td, content, word, go) {
  const places = placesOf(content, word), list = make('ol', { className: 'analysis-places' });
  for (const p of places.slice(0, 300)) {
    const start = Math.max(0, p.at - 60), b = make('button', { onclick: () => go(p.line, p.text, word) });
    b.append(`${start ? '…' : ''}${p.text.slice(start, p.at)}`, make('mark', { textContent: p.text.slice(p.at, p.at + p.length) }), p.text.slice(p.at + p.length, p.at + p.length + 80));
    list.append(make('li', {}, make('span', { textContent: `Line ${p.line}` }), b));
  }
  td.append(places.length ? list : 'Not found as written in the document.');
  if (places.length > 300) td.append(`The first 300 of ${places.length.toLocaleString()}.`);
}

const wordSet = (text) => new Set(text.toLowerCase().match(/[\p{L}\p{N}]+/gu) ?? []);
// Show a place of the open document. `must`: a word or phrase that is there.
function goToPlace(line, text, must) {
  if (viewMode === 'split') { goToLine(line); return; }
  const box = viewMode === 'live' ? liveDocEl : contentBox;
  if (viewMode === 'read' && box.querySelector(':scope > pre.code, :scope > .code-view pre.code')) { goToLine(line); return; }
  const wanted = wordSet(text), needed = must?.toLowerCase().replace(/’/g, "'");
  let best = null, bestScore = 0;
  const all = [...box.querySelectorAll('h1, h2, h3, h4, h5, h6, p, li, td, th, dt, dd, pre, figcaption, .callout-title')];
  all.forEach((el, i) => {
    const own = el.textContent.toLowerCase().replace(/’/g, "'").replace(/\s+/g, ' ');
    if (needed && !own.includes(needed)) return;
    const words = wordSet(own);
    let same = 0;
    for (const w of wanted) if (words.has(w)) same++;
    // Of equal texts, the one about as far down.
    const score = 2 * same / (wanted.size + words.size || 1) - Math.abs(i / all.length - line / (goToPlace.lines || line * 2)) * 0.01;
    if (score > bestScore) { best = el; bestScore = score; }
  });
  if (!best) { toast(`The place is in line ${line}, which this view does not show`); return; }
  best.scrollIntoView({ block: 'center' });
  best.classList.add('place-found');
  setTimeout(() => best.classList.remove('place-found'), 2500);
}

// ---- One document ----
async function showTextMetrics() {
  const content = await currentDocText();
  if (!content) { showError('Open a document first.'); return; }
  toast('Analyzing text…');
  const path = currentFile || '', root = currentFolder && path.startsWith(currentFolder + '/') ? currentFolder : null;
  try {
    const sections = await invoke('text_metrics', { content, path });
    goToPlace.lines = content.split('\n').length;
    const go = (line, text, must) => { resultOverlay.classList.remove('show'); goToPlace(line, text, must); };
    const context = {
      sections,
      open(action, { tr }) {
        if (action.word) rowDetail(tr, td => listPlaces(td, content, action.word, go));
        else if (action.line) go(action.line.line, action.line.text);
      },
      controls: { 'summary': (page) => outsideControls(page, content), 'key-terms': loadKeyTerms, 'ai-size': contextSize },
    };
    async function loadKeyTerms(page, section) {
      const wait = page.appendChild(make('p', { className: 'analysis-note', textContent: root ? 'Comparing with the notes of the vault…' : 'Looking for terms…' }));
      try {
        const found = await invoke('key_terms', { root, content, path });
        Object.assign(section, { notes: found.notes, tables: found.tables });
        wait.textContent = found.notes.join(' ');
        addTables(page, section, context);
        lastResultMd = sectionsMarkdown(sections);
      } catch (e) { wait.textContent = friendlyError(e); }
    }
    lastResultMd = sectionsMarkdown(sections);
    document.getElementById('result-title').textContent = 'Text analysis';
    document.getElementById('result-box').classList.add('analysis');
    showAnalysis({ groups: document.getElementById('result-groups'), tabs: resultTabs, body: document.getElementById('result-body') }, context);
    document.getElementById('result-insert').style.display = editMode ? '' : 'none';
    resultOverlay.classList.add('show');
  } catch (e) { toast(friendlyError(e), 'error'); }
}

// How much of what an AI model can read a document takes.
function contextSize(page, section) {
  const table = section.tables[0], total = table.rows.reduce((n, r) => n + r.cells[1], 0);
  const saved = parseInt(localStorage.getItem('contextSize'), 10) || 200000;
  const input = make('input', { type: 'number', min: 1, step: 1000, value: saved }), text = make('span');
  const sizes = make('datalist', { id: 'context-sizes' }, ...[8000, 32000, 128000, 200000, 1000000].map(value => make('option', { value })));
  input.setAttribute('list', 'context-sizes');
  const show = () => {
    const size = Math.max(1, +input.value || 1), share = total * 100 / size;
    localStorage.setItem('contextSize', size);
    text.textContent = share > 100 ? `The document has ${total.toLocaleString()} tokens: too long. Cut it into ${Math.ceil(share / 100)} parts or more.`
      : `The document has ${total.toLocaleString()} tokens: ${share < 0.1 ? 'under 0.1' : share.toFixed(1)}% of it.`;
    text.className = share > 100 ? 'too-long' : '';
  };
  input.oninput = show;
  page.append(make('div', { className: 'analysis-controls' }, make('label', {}, 'Tokens the model can read ', input), sizes, text));
  show();
}

// ---- What sends text out ----
// Asked once; Settings can take it back.
function maySend(what) {
  if (localStorage.getItem('analysisSend') === '1') return Promise.resolve(true);
  return new Promise(resolve => {
    const done = (answer) => { overlay.remove(); document.removeEventListener('keydown', key, true); if (answer) localStorage.setItem('analysisSend', '1'); resolve(answer); };
    const key = (e) => { if (e.key === 'Escape') { e.stopPropagation(); done(false); } };
    const no = make('button', { textContent: 'Cancel', onclick: () => done(false) });
    const box = make('div', { className: 'dialog-box' }, make('h3', { id: 'send-title', textContent: 'Send text to Anthropic?' }),
      make('p', { textContent: `${what} Everything else in Text analysis stays on this computer.` }),
      make('p', { textContent: 'If you allow it, you will not be asked again. You can turn it off in Settings.' }),
      make('div', { className: 'dialog-buttons' }, no, make('button', { className: 'primary', textContent: 'Allow and send', onclick: () => done(true) })));
    const overlay = make('div', { className: 'overlay show', id: 'send-overlay' }, box);
    overlay.setAttribute('role', 'alertdialog');
    overlay.setAttribute('aria-modal', 'true');
    overlay.setAttribute('aria-labelledby', 'send-title');
    document.body.append(overlay);
    document.addEventListener('keydown', key, true);
    no.focus();
  });
}
const AI_REVIEW_LIMIT = 40000; // characters, in `ai_action`
function outsideAction(label, what, run) {
  const answer = make('div', { className: 'analysis-answer' });
  const button = make('button', { textContent: label, title: 'Sends text to Anthropic. Needs an API key.', onclick: async () => {
    if (!(await maySend(what))) return;
    await withBusy(button, async () => {
      answer.textContent = 'Asking Claude…';
      try { await run(answer); } catch (e) { answer.textContent = friendlyError(e); }
    });
  } });
  return [button, answer];
}
async function showReview(answer, kind, content, cut) {
  const text = await invoke('ai_action', { kind, content, extra: null });
  answer.innerHTML = await invoke('render_markdown', { md: text, vaultRoot: null, filePath: null });
  if (cut) answer.prepend(make('p', { className: 'analysis-note', textContent: cut }));
}
function outsideControls(page, content) {
  const long = content.length > AI_REVIEW_LIMIT;
  const [count, counted] = outsideAction('Exact Claude tokens', 'To count its tokens exactly, the whole text of this document is sent to Anthropic.', async (answer) => {
    const [n, model] = await invoke('claude_tokens', { content });
    answer.textContent = `${n.toLocaleString()} tokens for ${model}, with the few that every message adds.`;
  });
  const [review, reviewed] = outsideAction('AI review', `To review it, ${long ? `the first ${AI_REVIEW_LIMIT.toLocaleString()} characters` : 'the whole text'} of this document ${long ? 'are' : 'is'} sent to Anthropic. It uses credit of your API key.`,
    (answer) => showReview(answer, 'review', content, long && `Only the first ${AI_REVIEW_LIMIT.toLocaleString()} of ${content.length.toLocaleString()} characters were reviewed.`));
  page.append(make('div', { className: 'analysis-controls' }, count, review), counted, reviewed);
}

// ---- The whole vault ----
let vaultMetrics = null; // last analysis: { root, scope, sections, time, stale, context }
let vaultScope = { folder: null, tag: null, notesOnly: false };
const graphText = () => ({ groups: document.getElementById('graph-text-groups'), tabs: document.getElementById('graph-text-tabs'), body: document.getElementById('graph-text-body') });

async function loadVaultMetrics(root, stale) {
  if (vaultMetrics && vaultMetrics.root !== root) vaultScope = { folder: null, tag: null, notesOnly: false };
  const scope = { ...vaultScope }, at = graphText();
  showScope(root);
  if (vaultMetrics?.root !== root || JSON.stringify(vaultMetrics.scope) !== JSON.stringify(scope)) {
    const start = vaultMetrics?.root === root ? vaultMetrics.context?.last : undefined;
    for (const el of Object.values(at)) el.replaceChildren();
    graphStatus.textContent = 'Analyzing files…';
    const sections = await invoke('vault_metrics', { root, scope });
    if (stale()) return;
    vaultMetrics = { root, scope, sections, time: new Date().toLocaleString(), stale: false, start };
  }
  const context = vaultContext(root, vaultMetrics.sections);
  context.start = vaultMetrics.context?.last ?? vaultMetrics.start;
  vaultMetrics.context = context;
  showAnalysis(at, context);
  document.getElementById('graph-timestamp').textContent = `Last updated: ${vaultMetrics.time}`
    + (vaultMetrics.stale ? ' · files changed since, use Refresh' : '');
  graphStatus.textContent = root.split('/').pop();
}

function vaultContext(root, sections) {
  const openNote = async (path, line = 1) => {
    closeGraph();
    await openFile(root + '/' + path);
    if (line < 2 || currentFile !== root + '/' + path) return;
    const lines = (await currentDocText())?.split('\n') ?? [];
    goToPlace.lines = lines.length;
    if (lines[line - 1] !== undefined) goToPlace(line, lines[line - 1]);
  };
  const context = {
    sections,
    open(action, { tr, table }) {
      if (action.word) { closeGraph(); runSearch(quoted(action.word)); }
      else if (action.note) openNote(action.note.path, action.note.line);
      else if (action.notes) rowDetail(tr, td => td.append(make('ol', { className: 'analysis-places' }, ...action.notes.map(([path, line]) =>
        make('li', {}, make('span', { textContent: `Line ${line}` }), make('button', { textContent: path, onclick: () => openNote(path, line) }))))));
      else if (action.filter) table.next?.setFilter(action.filter);
      else if (action.folder) { vaultScope = { ...vaultScope, folder: action.folder, tag: null }; loadGraph('text'); }
      else if (action.compare) rowDetail(tr, td => showDifference(td, root, action.compare, openNote));
    },
    controls: {
      'compare': (page) => compareForm(page, root, context),
      'key-terms': (page, section) => {
        const terms = () => sections.find(s => s.id === 'key-terms').tables[0].rows.slice(0, 150).map(r => `${r.cells[0]}: ${r.cells[1]}`).join('\n');
        const [button, answer] = outsideAction('AI review of the topics', 'To describe the topics of the vault, the names of its topics and its 150 most important key terms are sent to Anthropic, not the notes. It uses credit of your API key.', async (answer) => {
          const { nodes } = await invoke('topic_graph', { root });
          const topics = nodes.filter(n => n.kind === 'topic').map(n => `${n.label}: ${n.count}`).join('\n');
          await showReview(answer, 'topics', `Key terms: notes\n${terms()}\n\nTopics of the whole vault: notes\n${topics}`);
        });
        if (section.tables[0].rows.length) page.append(make('div', { className: 'analysis-controls' }, button), answer);
      },
    },
  };
  return context;
}

// The paragraphs of one note that the other does not have.
async function showDifference(td, root, [a, b], openNote) {
  const texts = await Promise.all([a, b].map(p => invoke('read_source', { path: root + '/' + p })));
  const lines = texts.map(t => t.split('\n').map(l => l.trim()).filter(Boolean)), sets = lines.map(l => new Set(l));
  td.replaceChildren(...[a, b].map((path, i) => {
    const only = lines[i].filter(l => !sets[1 - i].has(l));
    const list = make('ul', {}, ...only.slice(0, 100).map(l => make('li', { textContent: l.length > 300 ? l.slice(0, 300) + '…' : l })));
    return make('div', { className: 'analysis-difference' }, make('button', { className: 'analysis-open', textContent: path, onclick: () => openNote(path) }),
      make('p', { className: 'analysis-note', textContent: only.length ? `Only here: ${only.length.toLocaleString()} line${only.length === 1 ? '' : 's'}${only.length > 100 ? ', the first 100:' : ''}` : 'Nothing the other does not have.' }), list);
  }));
}

// A choice of folder or tag. `extra`: options before those two.
function partChooser(root, extra, id) {
  const kind = make('select', {}, ...extra.map(([value, text]) => make('option', { value, textContent: text })), make('option', { value: 'folder', textContent: 'Folder' }), make('option', { value: 'tag', textContent: 'Tag' }));
  const list = make('datalist', { id }), name = make('input', { type: 'text' });
  name.setAttribute('list', id);
  kind.setAttribute('aria-label', 'What to analyze');
  const sync = async () => {
    const chosen = kind.value;
    name.hidden = !['folder', 'tag'].includes(chosen);
    name.placeholder = chosen === 'tag' ? 'Tag…' : 'Folder…';
    name.setAttribute('aria-label', chosen === 'tag' ? 'Tag' : 'Folder');
    let values = [];
    if (chosen === 'tag') values = await invoke('tag_list', { root }).catch(() => []);
    else if (chosen === 'folder') values = vaultFolders.root === root ? vaultFolders.list : [];
    if (kind.value === chosen) list.replaceChildren(...values.map(value => make('option', { value })));
  };
  kind.onchange = () => { name.value = ''; sync(); if (!name.hidden) name.focus(); };
  sync();
  return { kind, name, list, sync };
}
const vaultFolders = { root: null, list: [] }; // seen in the last analysis of all files

function showScope(root) {
  const whole = vaultMetrics?.root === root && !vaultMetrics.scope.folder && !vaultMetrics.scope.tag && vaultMetrics.sections.find(s => s.id === 'folders');
  if (whole) Object.assign(vaultFolders, { root, list: whole.tables[0].rows.slice(1).map(r => r.cells[0]) });
  const { kind, name, list, sync } = partChooser(root, [['all', 'The whole vault']], 'scope-names');
  kind.value = vaultScope.folder ? 'folder' : vaultScope.tag ? 'tag' : 'all';
  name.value = vaultScope.folder ?? vaultScope.tag ?? '';
  sync();
  const notes = make('input', { type: 'checkbox', checked: vaultScope.notesOnly });
  const apply = () => {
    const value = name.value.trim();
    if (kind.value !== 'all' && !value) { name.focus(); return; }
    vaultScope = { folder: kind.value === 'folder' ? value : null, tag: kind.value === 'tag' ? value : null, notesOnly: notes.checked };
    loadGraph('text');
  };
  notes.onchange = apply;
  name.onkeydown = (e) => { if (e.key === 'Enter') apply(); };
  kind.addEventListener('change', () => { if (kind.value === 'all') apply(); });
  document.getElementById('graph-text-scope').replaceChildren('Analyze', kind, name, list, make('label', {}, notes, ' Notes only'), make('button', { textContent: 'Analyze', onclick: apply }));
}

function compareForm(page, root, context) {
  const own = currentFile?.startsWith(root + '/') && docKind === 'markdown' ? currentFile : null;
  const { kind, name, list } = partChooser(root, own ? [['note', `The open note: ${own.split('/').pop()}`]] : [], 'compare-names');
  const result = make('div');
  const run = make('button', { textContent: 'Compare', onclick: () => {
    const value = name.value.trim(), what = kind.value;
    if (what !== 'note' && !value) { name.focus(); return; }
    withBusy(run, async () => {
      result.textContent = 'Comparing…';
      try {
        const found = await invoke('compare_text', { root, path: what === 'note' ? own : null, name: `${what === 'tag' ? 'Tag' : 'Folder'} ${value}`,
          scope: { folder: what === 'folder' ? value : null, tag: what === 'tag' ? value : null, notesOnly: true } });
        result.replaceChildren(sectionPage(found, context));
      } catch (e) { result.textContent = friendlyError(e); }
    });
  } });
  name.onkeydown = (e) => { if (e.key === 'Enter') run.click(); };
  page.append(make('p', { className: 'analysis-note', textContent: 'What is typical of a folder or tag, and what it lacks, against the other notes. The open note is compared with the notes most like it.' }),
    make('div', { className: 'analysis-controls' }, 'Compare', kind, name, list, run), result);
}

// ---- Colors of the vault graph ----
const STEPS = ['#2fb7a5', '#3b8fd6', '#7a6ee0', '#c2529f', '#e8730c'];
const LANGUAGE_COLORS = { English: '#3b8fd6', Spanish: '#e8730c', French: '#7a6ee0', German: '#2fb7a5', Portuguese: '#c2529f', Italian: '#b59a00', 'Not known': '#8a8f98' };
const steps = (limits, names) => ({ of: (n) => { const i = limits.findIndex(l => n < l); return i < 0 ? limits.length : i; }, names });
const GRAPH_COLORS = {
  length: { title: 'Notes by length, in words', ...steps([50, 200, 500, 1500], ['under 50', '50 to 199', '200 to 499', '500 to 1,499', '1,500 or more']), value: (m) => m[0] },
  language: { title: 'Notes by language' },
  ease: { title: 'Notes by reading ease (English and Spanish)', ...steps([30, 50, 60, 80], ['under 30, hardest', '30 to 49', '50 to 59', '60 to 79', '80 or more, easiest']), value: (m) => m[2] },
};
async function colorGraph(root, stale) {
  const by = document.getElementById('graph-color').value, choice = GRAPH_COLORS[by];
  const legend = document.getElementById('graph-legend');
  document.getElementById('graph-header').style.display = choice ? 'flex' : 'none';
  legend.replaceChildren();
  if (!choice) { for (const n of graphNodes) delete n.color; drawGraph(); return; }
  document.getElementById('graph-title').textContent = choice.title;
  const measures = await invoke('note_measures', { root });
  if (stale()) return;
  const used = new Map(); // color → [name, order]
  for (const n of graphNodes) {
    const m = measures[n.id];
    let entry = ['#8a8f98', 'not available', 99];
    if (m && by === 'language') entry = [LANGUAGE_COLORS[m[1]], m[1], Object.keys(LANGUAGE_COLORS).indexOf(m[1])];
    else if (m && choice.value(m) !== null) { const i = choice.of(choice.value(m)); entry = [STEPS[i], choice.names[i], i]; }
    n.color = entry[0];
    used.set(entry[0], [entry[1], entry[2], (used.get(entry[0])?.[2] ?? 0) + 1]);
  }
  legend.append(...[...used].sort((a, b) => a[1][1] - b[1][1]).map(([color, [name, , count]]) => {
    const dot = make('i');
    dot.style.background = color;
    return make('span', {}, dot, `${name} (${count.toLocaleString()})`);
  }));
  drawGraph();
}
