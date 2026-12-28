// Selecting several files and folders in the Files tab, moving them to another
// folder of the vault, and renaming. The checks are in src/move_items.rs.

const picked = new Set(); // paths selected in the tree
let pickedFrom = null; // where a selection with Shift starts
const treeNodes = () => [...document.querySelectorAll('#tree-box .node')];
const baseName = (path) => path.split('/').pop();
const isInside = (path, folder) => path === folder || path.startsWith(folder + '/');

function showPicked() {
  for (const n of treeNodes()) { const on = picked.has(n.title); n.classList.toggle('picked', on); if (on) n.setAttribute('aria-selected', 'true'); else n.removeAttribute('aria-selected'); }
  const bar = document.getElementById('picked-bar');
  bar.hidden = !picked.size;
  document.getElementById('picked-rename').hidden = picked.size !== 1;
  document.getElementById('picked-count').textContent = `${picked.size} selected`;
}
function clearPicked() { picked.clear(); showPicked(); }
function togglePicked(path) {
  if (!picked.delete(path)) picked.add(path);
  pickedFrom = path;
  showPicked();
}
// After the tree was read again: what is gone is not selected any more.
function keepPicked() {
  const there = new Set(treeNodes().map(n => n.title));
  for (const p of picked) if (!there.has(p)) picked.delete(p);
  showPicked();
}
// Alt+click selects one more, Shift+click all up to there. Ctrl+click opens a
// new tab, so it cannot be used, as in Obsidian. Before the row's own click.
document.getElementById('tree-box').addEventListener('click', (e) => {
  const node = e.target.closest('.node');
  if (!node) return;
  if (!e.altKey && !e.shiftKey) { if (picked.size) clearPicked(); pickedFrom = node.title; return; }
  e.stopPropagation();
  e.preventDefault();
  if (e.altKey) { togglePicked(node.title); return; }
  const shown = treeNodes().filter(n => n.offsetParent), from = shown.findIndex(n => n.title === pickedFrom), to = shown.indexOf(node);
  if (from < 0) { togglePicked(node.title); return; }
  picked.clear();
  shown.slice(Math.min(from, to), Math.max(from, to) + 1).forEach(n => picked.add(n.title));
  showPicked();
}, true);
document.getElementById('files-pane').addEventListener('keydown', (e) => {
  const node = e.target.closest?.('#tree-box .node');
  if (e.key === 'Escape' && picked.size) { e.stopPropagation(); clearPicked(); }
  else if (node && e.key === ' ' && (e.altKey || e.shiftKey || e.ctrlKey)) { e.preventDefault(); e.stopPropagation(); togglePicked(node.title); }
});
document.getElementById('picked-move').onclick = () => openMove([...picked]);
document.getElementById('picked-rename').onclick = () => renameItem([...picked][0]);
document.getElementById('picked-clear').onclick = clearPicked;

// For the tree's menu: the selection if the row is in it, else the row.
const pickedWith = (path) => picked.has(path) ? [...picked] : [path];
function pickMenu(path) {
  const paths = pickedWith(path);
  return [
    ...(paths.length > 1 ? [] : [{ label: 'Rename…', key: 'F2', run: () => renameItem(path) }]),
    { label: paths.length > 1 ? `Move ${paths.length} items…` : 'Move to folder…', key: `${MOD}+Shift+M`, run: () => openMove(paths) },
    { label: picked.has(path) ? 'Unselect' : 'Select', key: 'Alt+Click', run: () => togglePicked(path) },
  ];
}

// ---- The dialog ----
const moveOverlay = document.getElementById('move-overlay');
const moveFilter = document.getElementById('move-filter');
const moveList = document.getElementById('move-folders');
const moveStatus = document.getElementById('move-status');
const moveButton = document.getElementById('move-ok');
let moving = null; // { root, paths, folders, choice: { folder, create }, busy, check }

function allFolders() {
  const out = [''];
  const add = (nodes) => { for (const n of nodes) if (n.is_dir) { out.push(n.path.slice(currentFolder.length + 1)); add(n.children); } };
  try { add(JSON.parse(shownTree)); } catch {}
  return out;
}
// Without paths: the selection, or the open document.
async function openMove(paths) {
  if (!currentFolder) { showError('Open a vault folder first.'); return; }
  if (moving) return;
  paths ??= picked.size ? [...picked] : currentFile ? [currentFile] : [];
  if (!paths.length) { toast('Select files or folders in the Files tab first: Alt+click adds one, Shift+click adds all up to there.', 'info', 7000); return; }
  if (paths.some(p => !p.startsWith(currentFolder + '/'))) { toast('This file is not in the open vault, so it cannot be moved here.', 'error', 6000); return; }
  await refreshTree();
  moving = { root: currentFolder, paths, choice: null, busy: false, check: 0 };
  // Not where everything already is, nor inside a moved folder.
  const parents = new Set(paths.map(p => p.slice(0, p.lastIndexOf('/'))));
  moving.folders = allFolders().filter(f => { const full = f ? currentFolder + '/' + f : currentFolder; return !(parents.size === 1 && parents.has(full)) && !paths.some(p => isInside(full, p)); });
  document.getElementById('move-title').textContent = paths.length === 1 ? `Move “${baseName(paths[0])}”` : `Move ${paths.length} items`;
  const names = paths.slice(0, 6).map(baseName).join(', ') + (paths.length > 6 ? ` and ${paths.length - 6} more` : '');
  document.getElementById('move-items').textContent = paths.length === 1 ? 'From: ' + (paths[0].slice(currentFolder.length + 1, -baseName(paths[0]).length - 1) || 'the top of the vault') : names;
  moveFilter.value = '';
  listFolders();
  moveOverlay.classList.add('show');
  trapFocus(moveOverlay);
  moveFilter.focus();
}
function closeMove() {
  if (!moving || moving.busy) return;
  moving = null;
  moveOverlay.classList.remove('show');
  releaseFocus(moveOverlay);
}
function listFolders() {
  const typed = moveFilter.value.trim().replace(/^\/+|\/+$/g, '').replace(/\/{2,}/g, '/');
  const words = typed.toLowerCase().split(/\s+/).filter(Boolean);
  const found = moving.folders.filter(f => words.every(w => (f || baseName(currentFolder)).toLowerCase().includes(w)));
  const row = (label, note, choice) => {
    const d = document.createElement('div'), t = document.createElement('span');
    d.className = 'result move-folder';
    d.setAttribute('role', 'option');
    t.textContent = label;
    d.append(t);
    if (note) { const n = document.createElement('span'); n.className = 'where'; n.textContent = note; d.append(' ', n); }
    d.onclick = () => chooseFolder(choice, d);
    d.ondblclick = () => doMove();
    return d;
  };
  const rows = found.slice(0, 300).map(f => row(f || '/', f ? '' : `${baseName(currentFolder)}, the top of the vault`, { folder: f, create: false }));
  if (found.length > 300) { const rest = document.createElement('div'); rest.className = 'empty-state'; rest.textContent = `${found.length - 300} more folders. Type a part of the name.`; rows.push(rest); }
  if (typed && !allFolders().some(f => f === typed)) rows.push(row(`New folder “${typed}”`, 'create it and move there', { folder: typed, create: true }));
  moveList.replaceChildren(...rows);
  moving.choice = null;
  moving.check++;
  moveButton.disabled = true;
  moveStatus.className = '';
  moveStatus.textContent = rows.length ? 'Choose the folder to move to.' : 'There is no other folder yet. Type a name to create one.';
  // While searching, the best one is chosen already.
  if (typed && rows.length) { const exact = found.indexOf(typed); moveList.children[Math.max(0, exact)].click(); }
}
// Shows what the move will do, or why it is not possible.
async function chooseFolder(choice, row) {
  if (moving.busy) return;
  const check = ++moving.check, { root, paths } = moving;
  moving.choice = null;
  moveButton.disabled = true;
  moveList.querySelectorAll('.sel').forEach(r => { r.classList.remove('sel'); r.removeAttribute('aria-selected'); });
  row.classList.add('sel');
  row.setAttribute('aria-selected', 'true');
  row.scrollIntoView({ block: 'nearest' });
  moveStatus.className = '';
  moveStatus.textContent = 'Checking…';
  try {
    const r = await invoke('move_items', { root, paths, ...choice, apply: false });
    if (check !== moving?.check) return;
    moving.choice = choice;
    moveButton.disabled = false;
    moveStatus.textContent = (r.links ? `${count(r.links, 'link')} in ${count(r.notes, 'note')} will be updated.` : 'No links need to change.') + skippedText(r, 'cannot be updated');
  } catch (e) {
    if (check !== moving?.check) return;
    moveStatus.className = 'bad';
    moveStatus.textContent = String(e);
  }
}
const count = (n, word) => `${n.toLocaleString()} ${word}${n === 1 ? '' : 's'}`;
const skippedText = (r, what) => r.skipped.length ? ` Links in ${r.skipped.slice(0, 3).join(', ')}${r.skipped.length > 3 ? ` and ${r.skipped.length - 3} more` : ''} ${what}.` : '';

async function doMove() {
  if (!moving?.choice || moving.busy) return;
  const { root, paths, choice } = moving;
  moving.busy = true;
  moveButton.disabled = true;
  moveStatus.textContent = 'Moving…';
  let error = null, result = null;
  try {
    // Edits belong to the file before it moves.
    if (!(await flushEdits())) error = 'The open document has changes that are not saved. Save it first.';
    else {
      result = await moveOnDisk('move_items', { root, paths, ...choice, apply: true });
    }
  } catch (e) { error = String(e); }
  moving.busy = false;
  if (error && !result) { moveStatus.className = 'bad'; moveStatus.textContent = error; return; }
  closeMove();
  clearPicked();
  if (error) showError(error);
  const what = result.moved.length === 1 ? `“${baseName(result.moved[0][0])}”` : count(result.moved.length, 'item');
  toastWithButton(`Moved ${what} to ${choice.folder || 'the top of the vault'}.` + (result.links ? ` ${count(result.links, 'link')} updated.` : '') + skippedText(result, 'could not be updated'), 'Undo', () => undoMove());
}
async function moveOnDisk(command, args) {
  let followed;
  // Only the last move can be undone, so an older button must not do it.
  document.querySelectorAll('.toast-action').forEach(b => b.parentElement.remove());
  opening++; // the open file is not "deleted by another program" meanwhile
  try {
    const result = await invoke(command, args);
    followed = followMove(result.moved);
    return result;
  } finally { opening--; await followed; }
}
async function undoMove(root = currentFolder, what = 'move') {
  if (!root || !(await flushEdits())) return;
  try {
    const r = await moveOnDisk('undo_move', { root });
    toast(`The ${what} was undone.` + (r.skipped.length ? ` ${r.skipped.join(', ')} changed since then and kept the new links.` : ''), 'success', r.skipped.length ? 9000 : 3500);
  } catch (e) { toast(friendlyError(e), 'error', 8000); }
}

// ---- Renaming ----
// Without a path: the row of the Files tab that has the focus or is selected,
// or the open document.
async function renameItem(path) {
  if (moving || promptOverlay.classList.contains('show')) return;
  if (!path) {
    const row = document.activeElement?.closest?.('#tree-box .node')?.title;
    if (picked.size > 1) { toast('Select only one file or folder to rename it', 'info', 5000); return; }
    path = [...picked][0] || (row && treePaths().has(row) ? row : currentFile);
  }
  if (!path) { toast('Open a document first, or choose a file or folder in the Files tab', 'info', 6000); return; }
  const inVault = !!currentFolder && path.startsWith(currentFolder + '/');
  const root = inVault ? currentFolder : path.slice(0, path.lastIndexOf('/')) || '/';
  const old = baseName(path), dot = treePaths().get(path) ? -1 : old.lastIndexOf('.'), extension = dot > 0 ? old.slice(dot) : '';
  let name = (await ask(`Rename “${old}”` + (inVault ? ' (links to it are updated)' : ''), { value: old, select: old.length - extension.length }))?.trim();
  if (!name) return;
  if (extension && !name.includes('.')) name += extension;
  if (name === old) return;
  try {
    // Edits belong to the file before it gets its new name.
    if (!(await flushEdits())) { toast('The open document has changes that are not saved. Save it first.', 'error', 6000); return; }
    const r = await moveOnDisk('rename_item', { root, path, name, links: inVault });
    clearPicked();
    toastWithButton(`Renamed to “${name}”.` + (r.links ? ` ${count(r.links, 'link')} updated.` : '') + skippedText(r, 'could not be updated'), 'Undo', () => undoMove(root, 'new name'));
  } catch (e) { toast(friendlyError(e), 'error', 8000); }
}
// What the Files tab lists: path → whether it is a folder.
function treePaths() {
  const all = new Map(), add = (nodes) => { for (const n of nodes) { all.set(n.path, n.is_dir); if (n.is_dir) add(n.children); } };
  try { add(JSON.parse(shownTree)); } catch {}
  return all;
}
function toastWithButton(text, label, run) {
  toast(text, 'success', 15000);
  const el = document.getElementById('toast-stack').lastElementChild, b = document.createElement('button');
  b.textContent = label;
  b.className = 'toast-action';
  b.onclick = (e) => { e.stopPropagation(); el.remove(); run(); };
  el.append(b);
}

// Everything that remembers paths gets the new ones. `moved`: [[old, new]].
async function followMove(moved) {
  const now = (path) => { const m = path && moved.find(([from]) => isInside(path, from)); return m ? m[1] + path.slice(m[0].length) : path; };
  const stored = (key, change) => { try { const v = JSON.parse(localStorage.getItem(key) || 'null'); if (v) localStorage.setItem(key, JSON.stringify(change(v))); } catch {} };
  for (const t of [...tabs, ...closedTabs]) t.path = now(t.path);
  shownTab = now(shownTab);
  const file = currentFile;
  currentFile = now(currentFile);
  for (const set of [openDirs, highlightedNotes, backedUp]) for (const p of [...set]) if (now(p) !== p) { set.delete(p); set.add(now(p)); }
  stored(pinsKey(), pins => pins.map(now));
  stored('recents', list => list.map(r => ({ ...r, path: now(r.path) })));
  stored('textFormats', all => Object.fromEntries(Object.entries(all).map(([p, v]) => [now(p), v])));
  stored('positions', all => Object.fromEntries(Object.entries(all).map(([p, v]) => [now(p), v])));
  window._tagCache = null;
  saveTabs();
  renderPins();
  renderRecents();
  await refreshTree();
  for (const [, to] of moved) revealInTree(to);
  // Its links may have changed too.
  if (currentFile) await openFile(currentFile, file !== currentFile, true);
  renderTabs();
}
function revealInTree(path) {
  const node = treeNodes().find(n => n.title === path);
  for (let li = node?.parentElement.parentElement.closest('li'); li; li = li.parentElement.closest('li')) {
    li.classList.remove('collapsed');
    li.firstElementChild.classList.add('open');
    openDirs.add(li.firstElementChild.title);
  }
}

moveFilter.addEventListener('input', listFolders);
moveOverlay.addEventListener('keydown', (e) => {
  if (e.key === 'Escape') { e.stopPropagation(); closeMove(); return; }
  if (e.key === 'Enter' && e.target.id !== 'move-cancel') { e.preventDefault(); e.stopPropagation(); doMove(); return; }
  if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return;
  e.preventDefault();
  const rows = [...moveList.querySelectorAll('.move-folder')], at = rows.findIndex(r => r.classList.contains('sel'));
  rows[Math.max(0, Math.min(rows.length - 1, at + (e.key === 'ArrowDown' ? 1 : -1)))]?.click();
});
moveOverlay.addEventListener('click', (e) => { if (e.target === moveOverlay) closeMove(); });
document.getElementById('move-cancel').onclick = closeMove;
moveButton.onclick = doMove;
