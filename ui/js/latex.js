// LaTeX: checking, completion and going between the page, its source and the PDF.

const TEX_ENVIRONMENTS = ['itemize', 'enumerate', 'description', 'equation', 'equation*', 'align', 'align*', 'gather', 'gather*', 'figure', 'table', 'tabular', 'center', 'quote', 'quotation', 'verse', 'verbatim', 'lstlisting', 'abstract', 'minipage', 'theorem', 'lemma', 'proof', 'definition', 'matrix', 'pmatrix', 'bmatrix', 'cases', 'array', 'thebibliography', 'document', 'frame', 'tikzpicture'];
const TEX_COMMANDS = ('section subsection subsubsection chapter paragraph textbf textit emph underline texttt textsc footnote label ref eqref autoref cite citep citet item caption includegraphics input include begin end usepackage newcommand renewcommand newenvironment newtheorem documentclass title author date maketitle tableofcontents bibliography bibliographystyle printbibliography addbibresource url href centering hline toprule midrule bottomrule multicolumn appendix newpage noindent vspace hspace '
  + 'frac sqrt sum prod int oint lim infty partial nabla cdot cdots ldots times div pm mp leq geq neq approx equiv sim subset subseteq supset cup cap in notin forall exists rightarrow leftarrow Rightarrow Leftrightarrow mapsto left right mathbb mathbf mathcal mathrm text operatorname overline hat bar vec dot tilde binom '
  + 'alpha beta gamma delta epsilon varepsilon zeta eta theta iota kappa lambda mu nu xi pi rho sigma tau upsilon phi varphi chi psi omega Gamma Delta Theta Lambda Xi Pi Sigma Phi Psi Omega').split(' ');

// The source without comments and literal text; lines stay where they are.
function texBare(text) {
  const blank = (s) => s.replace(/[^\n]/g, ' ');
  return text.replace(/\\begin\{(verbatim\*?|Verbatim|lstlisting|minted|alltt|comment|filecontents\*?)\}[^]*?\\end\{\1\}|\\verb\*?([^\w\s*])[^\n]*?\2|\\(?:url|href|path)\{[^{}\n]*\}|\\[^]|%[^\n]*/g, (s) =>
    s.length > 2 || s[0] === '%' ? blank(s) : s === '\\\n' ? ' \n' : /\\[a-zA-Z]/.test(s) ? s : '  ');
}
// The first mistake in how things open and close: { line, message }.
function texMistake(text) {
  const open = [];
  let line = 1;
  const bare = texBare(text);
  // Definitions may open in one part and close in another.
  let body = !/\\begin\{document\}|\\(?:re)?new(?:environment|command)/.test(bare);
  for (const m of bare.matchAll(/\n|\\(begin|end)\s*\{([^{}\n]*)\}|[{}]/g)) {
    if (m[0] === '\n') { line++; continue; }
    const last = open.at(-1);
    if (m[0] === '{') open.push({ line, brace: true });
    else if (m[0] === '}') {
      if (!last) return { line, message: 'This } has no { before it' };
      if (!last.brace) return { line, message: `This } closes nothing: \\begin{${last.name}} of line ${last.line} is still open` };
      open.pop();
    } else if (/[#\\]/.test(m[2]) || (!body && open.some(o => o.brace))) continue;
    else if (m[1] === 'begin') { open.push({ line, name: m[2] }); body ||= m[2] === 'document'; }
    else {
      if (last?.brace && open.some(o => o.name === m[2])) return { line: last.line, message: 'This { is not closed' };
      if (!last || last.brace) return { line, message: `\\end{${m[2]}} has no \\begin{${m[2]}}` };
      if (last.name !== m[2]) return { line, message: `\\end{${m[2]}} closes \\begin{${last.name}} of line ${last.line}` };
      open.pop();
      if (m[2] === 'document') return null; // TeX stops here
    }
  }
  const rest = open.filter(o => o.name !== undefined || o.brace).pop();
  return rest ? { line: rest.line, message: rest.brace ? 'This { is not closed' : `\\begin{${rest.name}} is not closed` } : null;
}
function texLabelMistake(text) {
  const bare = texBare(text), seen = new Set();
  let found = null;
  for (const m of bare.matchAll(/\\label\{([^{}]*)\}/g)) {
    if (seen.has(m[1])) found ||= { at: m.index, message: `The label ${m[1]} is used twice` };
    seen.add(m[1]);
  }
  // Labels can also be in the other files of the document.
  if (!/\\(?:input|include|subfile)\b/.test(bare) && /\\documentclass/.test(bare)) for (const m of bare.matchAll(/\\(?:eq|auto|page|c|C)?ref\*?\{([^{}]*)\}/g)) {
    const name = m[1].split(',').map(n => n.trim()).find(n => n && !n.includes('#') && !seen.has(n));
    if (name && !(found?.at < m.index)) found = { at: m.index, message: `There is no label ${name}` };
  }
  return found && { line: bare.slice(0, found.at).split('\n').length, message: found.message };
}

// What can follow at the cursor: { from, list: [[text, detail]], close }.
async function texChoices(before, text) {
  const m = before.match(/\\(begin|end|[a-zA-Z]*ref\*?|[a-zA-Z]*cite[a-zA-Z]*\*?)(?:\[[^\]\n]*\])*\{([^{}\n]*)$/);
  if (m) {
    const part = m[2].split(',').pop().trimStart(), from = before.length - part.length;
    let list;
    if (m[1] === 'begin' || m[1] === 'end') {
      const own = [...text.matchAll(/\\(?:newenvironment|newtheorem)\*?\{([^{}]+)\}/g)].map(x => x[1]);
      const open = [];
      for (const x of texBare(before).matchAll(/\\(begin|end)\{([^{}\n]+)\}/g)) if (x[1] === 'begin') open.push(x[2]); else open.pop();
      list = (m[1] === 'end' ? open.slice(-1) : [...own, ...TEX_ENVIRONMENTS]).map(n => [n, '']);
    } else if (/ref\*?$/.test(m[1])) list = [...text.matchAll(/\\label\{([^{}\n]+)\}/g)].map(x => [x[1], '']);
    else {
      const file = currentFile;
      list = await invoke('latex_references', { source: text, vaultRoot: currentFolder, filePath: file }).catch(() => []);
      list = [...[...text.matchAll(/\\bibitem(?:\[[^\]\n]*\])?\{([^{}\n]+)\}/g)].map(x => [x[1], '']), ...list];
    }
    return { from, part, list, close: '}', begin: m[1] === 'begin' };
  }
  const c = before.match(/(?<!\\)(?:\\\\)*\\([a-zA-Z]{2,})$/);
  if (!c) return null;
  const own = [...text.matchAll(/\\(?:re)?(?:newcommand|DeclareMathOperator|providecommand)\*?\{?\\([a-zA-Z]+)/g)].map(x => x[1]);
  return { from: before.length - c[1].length, part: c[1], list: [...new Set([...own, ...TEX_COMMANDS])].filter(n => n.startsWith(c[1]) && n !== c[1]).map(n => [n, '']), close: '' };
}
const texBox = document.getElementById('tex-ac');
const texAc = { items: [], sel: 0, now: null, seq: 0 };
function texAcHide() { texAc.seq++; if (texAc.now) { texAc.now = null; texBox.style.display = 'none'; } }
const isTexSource = () => viewMode === 'split' && (docKind === 'tex' || textKind() === 'latex') && typeKey(currentFile) !== 'bib';
async function texAcShow() {
  const seq = ++texAc.seq, caret = editor.selectionStart;
  const doclang = isDoclangSource();
  if (!(doclang || isTexSource()) || caret !== editor.selectionEnd) { texAcHide(); return; }
  const found = await (doclang ? doclangChoices : texChoices)(editor.value.slice(0, caret), editor.value);
  if (seq !== texAc.seq || editor.selectionStart !== caret) return;
  const low = found?.part.toLowerCase();
  const items = !found ? [] : [...new Map(found.list).entries()].filter(([n, d]) => found.starts ? n.startsWith(low) : (n + ' ' + d).toLowerCase().includes(low))
    .sort((a, b) => b[0].toLowerCase().startsWith(low) - a[0].toLowerCase().startsWith(low)).slice(0, 12);
  if (!items.length || (items.length === 1 && items[0][0] === found.part && found.close !== '}' && !found.insert)) { texAcHide(); return; }
  Object.assign(texAc, { items, sel: 0, now: found });
  texBox.replaceChildren(...items.map(([name, detail], i) => {
    const row = document.createElement('div');
    row.textContent = name;
    if (detail) { const small = document.createElement('small'); small.textContent = '  ' + detail.slice(0, 60); row.append(small); }
    row.classList.toggle('sel', i === 0);
    row.onmousedown = (e) => { e.preventDefault(); texAc.sel = i; texAcApply(); };
    return row;
  }));
  const at = caretViewportPos();
  texBox.style.display = 'block';
  texBox.style.left = Math.min(at.x ?? at.left, innerWidth - texBox.offsetWidth - 8) + 'px';
  const top = at.y ?? at.top;
  texBox.style.top = (top + 24 + texBox.offsetHeight > innerHeight ? Math.max(4, top - texBox.offsetHeight - 4) : top + 24) + 'px';
}
function texAcApply() {
  const { now, items, sel } = texAc, [name] = items[sel], caret = editor.selectionStart, { value } = editor;
  texAcHide();
  if (now.insert) {
    const { text, at } = now.insert(name);
    // The end of a tag that is there already is not written twice.
    const same = value.slice(caret).startsWith('>') && text.endsWith('>');
    replaceText(editor, now.from, caret + (same ? 1 : 0), text, now.from + at);
    texAcHide();
    return;
  }
  const closed = value[caret] === '}';
  let text = name + (now.close && !closed ? now.close : ''), place = now.from + name.length + (now.close ? 1 : 0);
  let end = caret;
  const rest = value.slice(caret + (closed ? 1 : 0));
  if (now.begin && !/^[^\n]*\S/.test(rest) && !rest.split('\\begin{' + name + '}')[0].includes('\\end{' + name + '}')) {
    const indent = value.slice(value.lastIndexOf('\n', caret - 1) + 1).match(/^[ \t]*/)[0];
    const start = /^(itemize|enumerate)$/.test(name) ? '\\item ' : '';
    if (closed) end++;
    text = `${name}}\n${indent}  ${start}`;
    place = now.from + text.length;
    text += `\n${indent}\\end{${name}}`;
  }
  replaceText(editor, now.from, end, text, place);
  texAcHide();
}
function texAcKeydown(e) {
  if (!texAc.now) return false;
  if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
    texAc.sel = (texAc.sel + (e.key === 'ArrowDown' ? 1 : texAc.items.length - 1)) % texAc.items.length;
    [...texBox.children].forEach((el, i) => el.classList.toggle('sel', i === texAc.sel));
  } else if (e.key === 'Tab' || (e.key === 'Enter' && !e.shiftKey)) texAcApply();
  else if (e.key === 'Escape') texAcHide();
  else { if (['ArrowLeft', 'ArrowRight', 'Home', 'End', 'PageUp', 'PageDown'].includes(e.key)) texAcHide(); return false; }
  e.preventDefault();
  e.stopImmediatePropagation();
  return true;
}
document.getElementById('editor').addEventListener('input', () => { if (isTexSource() || isDoclangSource()) texAcShow(); });
document.getElementById('editor').addEventListener('blur', texAcHide);
document.getElementById('editor').addEventListener('mousedown', texAcHide);

// Pages whose parts know their line in the source.
const hasSourceLines = () => ['tex', 'doclang'].includes(docKind);
// From a place on the page to its line in the source.
document.getElementById('edit-preview').addEventListener('dblclick', (e) => {
  const line = hasSourceLines() && e.target.closest('[data-line]')?.dataset.line;
  if (line) goToLine(+line);
});

let texProblems = [];
async function readTexProblems(path) { texProblems = await invoke('latex_problems', { path }).catch(() => []); }
async function goToTexProblem({ file, line, text }) {
  const path = file || currentFile;
  if (!line) { toast(text, 'error', 9000); return; }
  if (path !== currentFile) { if (await openFile(path) === false) return; } else await openAs('auto');
  if (currentFile !== path) return;
  await setViewMode('split');
  if (viewMode === 'split') { goToLine(line); toast(`Line ${line}: ${text}`, 'error', 9000); }
}
async function texOpen(mode) {
  if (mode === 'pdf') { await openAs('latexpdf'); return; }
  if (docKind === 'latexpdf') await openAs('auto');
  if (mode === 'split' && docEditable) await setViewMode('split');
}
function texCheck() {
  const text = viewMode === 'split' ? editor.value : null;
  if (text === null) return;
  const found = texMistake(text) || texLabelMistake(text);
  if (!found) { toast('No mistakes found in what opens and closes, nor in the labels'); return; }
  goToLine(found.line);
  toast(`Line ${found.line}: ${found.message}`, 'error', 7000);
}
