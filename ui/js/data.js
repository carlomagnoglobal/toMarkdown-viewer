// What is inside archives, packages and programs, and binary data as a tree.
// Uses functions of documents.js and of the main script at run time.

function dataFacts(facts) {
  const table = document.createElement('table');
  table.className = 'science-notes data-facts';
  for (const [name, value] of facts) {
    const tr = table.insertRow(), th = document.createElement('th');
    th.textContent = name;
    tr.append(th);
    tr.insertCell().textContent = value;
  }
  return table;
}
function dataNote(text, warning) {
  const p = document.createElement('p');
  p.className = 'data-note' + (warning ? ' warning' : '');
  if (warning) p.setAttribute('role', 'alert');
  p.textContent = text;
  return p;
}
// Long lists are added in parts, when asked.
const DATA_PART = 500;
function addInParts(box, items, make, moreRow) {
  let shown = 0;
  const next = () => {
    box.append(...items.slice(shown, shown += DATA_PART).map(make));
    if (shown < items.length) {
      const button = document.createElement('button');
      button.className = 'data-more';
      button.textContent = `Show more (${(items.length - shown).toLocaleString()} left)`;
      const row = moreRow(button);
      button.onclick = () => { row.remove(); next(); };
      box.append(row);
    }
  };
  next();
}
const moreInTable = (columns) => (button) => {
  const tr = document.createElement('tr'), td = tr.insertCell();
  td.colSpan = columns;
  td.append(button);
  return tr;
};

function archiveFiles(path, entries) {
  const table = document.createElement('table');
  table.className = 'zip';
  // Many formats do not say how small each file was packed.
  const packed = entries.some(e => e.packed), dates = entries.some(e => e.modified);
  const titles = ['Name', 'Size', packed && 'Packed', dates && 'Modified'].filter(Boolean);
  table.innerHTML = `<thead><tr>${titles.map(t => `<th>${t}</th>`).join('')}</tr></thead><tbody></tbody>`;
  addInParts(table.tBodies[0], entries.filter(e => !e.dir), (e) => {
    const tr = document.createElement('tr'), open = document.createElement('button');
    open.textContent = e.name;
    open.title = e.encrypted ? 'Protected with a password' : e.link && !e.same ? 'A link has no content of its own' : 'Open a read-only copy';
    open.disabled = e.encrypted || !!e.link && !e.same;
    open.onclick = async () => { try { await openInNewTab(await invoke('archive_view', { path, name: e.name })); } catch (err) { showError(String(err)); } };
    const name = tr.insertCell();
    name.append(open);
    if (e.link) { const to = document.createElement('small'); to.textContent = e.same ? ` same as ${e.link}` : ` → ${e.link}`; name.append(to); }
    tr.insertCell().textContent = e.link ? '' : formatFileSize(e.size);
    if (packed) tr.insertCell().textContent = e.packed ? formatFileSize(e.packed) : '';
    if (dates) tr.insertCell().textContent = e.modified;
    return tr;
  }, moreInTable(titles.length));
  return table;
}

function archiveSheet(sheet) {
  const table = document.createElement('table');
  table.className = 'zip';
  const head = table.createTHead().insertRow(), body = table.createTBody();
  for (const name of sheet.columns) { const th = document.createElement('th'); th.textContent = name; head.append(th); }
  addInParts(body, sheet.rows, (row) => {
    const tr = document.createElement('tr');
    for (const text of row) { const td = tr.insertCell(); td.textContent = text; if (text.length > 50) td.title = text; }
    return tr;
  }, moreInTable(sheet.columns.length));
  if (sheet.total > sheet.rows.length) {
    const td = body.insertRow().insertCell();
    td.colSpan = sheet.columns.length;
    td.className = 'null';
    td.textContent = `${(sheet.total - sheet.rows.length).toLocaleString()} more are not shown`;
  }
  return table;
}

async function openArchive(path, me, current) {
  const report = await invoke('archive_report', { path });
  if (!current()) return;
  const box = document.createElement('div');
  box.className = 'table-view';
  box.innerHTML = '<div class="data-head"></div><div class="table-scroll" tabindex="0"></div><div class="sheet-tabs" role="tablist"></div>';
  const [head, scroll, tabs] = box.children;
  if (report.note) head.append(dataNote(report.note, true));
  const files = report.entries.filter(e => !e.dir);
  const pages = [];
  if (report.facts.length) pages.push(['About', () => dataFacts(report.facts)]);
  if (report.unpacks) pages.push([`Files (${files.length.toLocaleString()})`, () => archiveFiles(path, report.entries)]);
  for (const s of report.sheets) pages.push([`${s.title} (${s.total.toLocaleString()})`, () => archiveSheet(s)]);
  const show = (i) => {
    scroll.replaceChildren(pages[i][1]());
    scroll.scrollTop = 0;
    [...tabs.children].forEach((b, n) => { b.classList.toggle('active', n === i); b.setAttribute('aria-selected', n === i); });
  };
  tabs.append(...pages.map(([title], i) => {
    const b = document.createElement('button');
    b.textContent = title;
    b.setAttribute('role', 'tab');
    b.onclick = () => show(i);
    return b;
  }));
  tabs.hidden = pages.length < 2;
  if (pages.length) show(0);
  head.hidden = !head.childNodes.length;
  viewerWrap.replaceChildren(box);
  me.note = report.format + (report.unpacks ? ` · ${files.length.toLocaleString()} ${files.length === 1 ? 'file' : 'files'}, ${formatFileSize(files.reduce((sum, e) => sum + e.size, 0))}` : '');
  if (report.unpacks && files.length) me.extract = async () => {
    try {
      const folder = await invoke('archive_extract', { path });
      const links = files.filter(e => e.link && !e.same).length;
      toast('Extracted to ' + folder + (links ? `. Without ${links === 1 ? 'one link' : `${links} links`}, which could lead anywhere` : ''));
      await refreshTree();
    } catch (e) { showError(String(e)); }
  };
}

// A value, or a group that is filled when it is opened first.
function dataNode(node, open) {
  const li = document.createElement('li');
  const label = (box) => {
    const add = (name, text) => { const s = document.createElement('span'); s.className = name; s.textContent = text; box.append(s, ' '); };
    if (node.k) add('data-key', node.k);
    if (node.v || !node.c && !node.m) add('data-value', node.v ?? (node.t === 'text' ? '(empty)' : ''));
    add('data-kind', node.t);
  };
  if (!node.c && !node.m) { label(li); return li; }
  const details = document.createElement('details'), summary = document.createElement('summary'), list = document.createElement('ul');
  label(summary);
  details.append(summary, list);
  const fill = () => {
    if (list.childNodes.length) return;
    addInParts(list, node.c || [], (c) => dataNode(c, false), (button) => { const row = document.createElement('li'); row.append(button); return row; });
    if (node.m) { const row = document.createElement('li'); row.className = 'data-kind'; row.textContent = `${node.m.toLocaleString()} more are not shown`; list.append(row); }
  };
  details.fill = fill;
  details.ontoggle = () => { if (details.open) fill(); };
  if (open) { fill(); details.open = true; }
  li.append(details);
  return li;
}

async function openData(path, me, current) {
  const data = await invoke('read_data', { path });
  if (!current()) return;
  const box = document.createElement('div'), tree = document.createElement('ul');
  box.className = 'data-view';
  tree.className = 'data-tree';
  if (data.warning) box.append(dataNote(data.warning, true));
  if (data.note) box.append(dataNote(data.note));
  const root = dataNode(data.root, true);
  tree.append(root);
  // Small files are shown open.
  let left = 300;
  const unfold = (nodes) => {
    const next = [];
    for (const d of nodes) {
      if (left <= 0) return;
      d.fill();
      d.open = true;
      left -= d.lastChild.childNodes.length;
      next.push(...d.lastChild.querySelectorAll(':scope > li > details'));
    }
    if (next.length) unfold(next);
  };
  unfold([...root.querySelectorAll(':scope > details')]);
  box.append(tree);
  viewerWrap.replaceChildren(box);
  me.note = data.format;
}
