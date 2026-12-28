// DocLang (.dclg, .dclx): its tool bar, completion and checks. The page is made
// in src/doclang.rs. Uses the completion list of latex.js.

const DOCLANG_FORMATS = ['bold', 'italic', 'underline', 'strikethrough', 'superscript', 'subscript', 'handwriting', 'rtl'];
const DOCLANG_CELLS = ['fcel', 'ched', 'rhed', 'ecel', 'lcel', 'ucel', 'xcel', 'corn', 'srow', 'nl'];
const DOCLANG_HEAD = ['label', 'thread', 'xref', 'href', 'layer', 'location', 'caption', 'description', 'summary', 'custom'];
const DOCLANG_BLOCKS = ['text', 'heading', 'list', 'table', 'picture', 'code', 'formula', 'footnote', 'page_header', 'page_footer', 'group', 'surface', 'index', 'field_region', 'track'];
const DOCLANG_TIMES = ['hours', 'minutes', 'seconds', 'msecs'];
// Elements that never have content, with the attribute they need.
const DOCLANG_EMPTY = {
  ...Object.fromEntries([...DOCLANG_CELLS, 'page_break', 'ldiv', 'bdiv', 'checkbox'].map(n => [n, ''])),
  ...Object.fromEntries(['location', 'label', 'layer', ...DOCLANG_TIMES].map(n => [n, 'value'])), thread: 'thread_id', xref: 'thread_id', href: 'uri', src: 'uri', default_resolution: 'width',
};
const DOCLANG_ABOUT = {
  fcel: 'cell with text', ched: 'column heading', rhed: 'row heading', ecel: 'empty cell', lcel: 'joined to the left', ucel: 'joined to the one above', xcel: 'joined both ways', corn: 'corner heading', srow: 'section row', nl: 'next row',
  ldiv: 'starts an item', bdiv: 'starts a part with its time', thread: 'a place to refer to', xref: 'link to a thread', href: 'web link', layer: 'body, background or furniture', location: 'place on the page', field_region: 'form',
  hint: 'help for filling in', content: 'keeps its spaces', track: 'transcript', page_break: 'next page', surface: 'sheet or screen', redaction: 'blacked out', src: 'file of a picture', tabular: 'data of a chart',
};
const DOCLANG_VALUES = {
  'list class': ['unordered', 'ordered'], 'checkbox class': ['unselected', 'selected'], 'value class': ['fillable', 'read_only'], 'picture class': ['chart'], 'layer value': ['body', 'background', 'furniture'],
  'heading level': ['1', '2', '3', '4', '5', '6'], 'field_heading level': ['1', '2', '3'],
};
const DOCLANG_INSIDE = { // what is offered first
  doclang: [...DOCLANG_BLOCKS, 'page_break', 'head'], list: ['ldiv', 'text'], table: DOCLANG_CELLS, index: DOCLANG_CELLS, tabular: DOCLANG_CELLS, ldiv: ['marker'],
  field_region: ['field_item', 'field_heading', 'text'], field_item: ['key', 'value', 'hint', 'checkbox'], picture: ['caption', 'description', 'src', 'tabular'],
  track: ['bdiv', ...DOCLANG_TIMES, 'voice', 'chapter', 'frame', 'audio', 'cover'], '': ['doclang'],
};
const DOCLANG_NAMES = [...new Set([...DOCLANG_BLOCKS, ...DOCLANG_FORMATS, ...Object.values(DOCLANG_INSIDE).flat(), ...DOCLANG_CELLS, ...DOCLANG_HEAD, 'content', 'redaction', 'default_resolution', 'marker'])];
const isDoclangSource = () => viewMode === 'split' && docKind === 'doclang';

// The text without comments, CDATA and instructions; places stay the same.
const doclangBare = (text) => text.replace(/<!--[^]*?(?:-->|$)|<!\[CDATA\[[^]*?(?:\]\]>|$)|<\?[^]*?(?:\?>|$)/g, (s) => s.replace(/[^\n]/g, ' '));
const DOCLANG_TAG = /<(\/?)([\w.:-]+)((?:"[^"]*"|'[^']*'|[^"'<>])*?)(\/?)>/g;
// The elements that are open at the end of a text.
function doclangOpen(text) {
  const open = [];
  for (const m of doclangBare(text).matchAll(DOCLANG_TAG)) if (m[1]) open.pop(); else if (!m[4]) open.push(m[2]);
  return open;
}

// What can follow at the cursor, as texChoices.
function doclangChoices(before) {
  const bare = doclangBare(before);
  let m = bare.match(/<\/([\w-]*)$/);
  if (m) {
    const name = doclangOpen(before.slice(0, m.index)).pop();
    return name ? { from: before.length - m[1].length, part: m[1], list: [[name, '']], insert: (n) => ({ text: n + '>', at: n.length + 1 }) } : null;
  }
  if ((m = bare.match(/<([\w-]*)$/))) {
    const first = DOCLANG_INSIDE[doclangOpen(before).pop() || ''] || [...DOCLANG_FORMATS, 'list', 'table', 'formula', 'code'];
    return { from: before.length - m[1].length, part: m[1], list: [...new Set([...first, ...DOCLANG_NAMES])].map(n => [n, DOCLANG_ABOUT[n] || '']), starts: true, insert: doclangInsert };
  }
  if ((m = bare.match(/<([\w-]+)\s(?:"[^"]*"|'[^']*'|[^"'<>])*?([\w-]+)="([^"<>]*)$/))) {
    const values = DOCLANG_VALUES[m[1] + ' ' + m[2]] || (m[2] === 'thread_id' && m[1] === 'xref' ? [...new Set([...editor.value.matchAll(/<thread\s+thread_id="([^"]+)"/g)].map(x => x[1]))] : []);
    return { from: before.length - m[3].length, part: m[3], list: values.map(v => [v, '']), insert: (v) => ({ text: v, at: v.length }) };
  }
  if ((m = bare.match(/<([\w-]+)\s+(?:[\w-]+="[^"]*"\s+)*([\w-]*)$/))) {
    const names = [...Object.keys(DOCLANG_VALUES).filter(k => k.startsWith(m[1] + ' ')).map(k => k.split(' ')[1]), ...(DOCLANG_EMPTY[m[1]] ? [DOCLANG_EMPTY[m[1]]] : [])];
    return { from: before.length - m[2].length, part: m[2], list: [...new Set(names)].filter(n => !m[0].includes(n + '=')).map(n => [n, '']), insert: (n) => ({ text: n + '=""', at: n.length + 2 }) };
  }
  return null;
}
function doclangInsert(name) {
  if (name in DOCLANG_EMPTY) {
    const needs = DOCLANG_EMPTY[name], text = name + (needs ? ` ${needs}=""` : '') + '/>';
    return { text, at: needs ? text.length - 3 : text.length };
  }
  return { text: `${name}></${name}>`, at: name.length + 1 };
}

// ---- Tool bar ----
// The text or heading at the cursor becomes a heading, or a text again.
function doclangStyle(level) {
  const { value, selectionStart: a, selectionEnd: b } = editor, open = [];
  let found = null;
  for (const m of doclangBare(value).matchAll(DOCLANG_TAG)) {
    if (m[4]) continue;
    if (!m[1]) { open.push(m); continue; }
    const start = open.pop();
    if (start?.[2] === m[2] && ['text', 'heading'].includes(m[2]) && start.index <= a && m.index + m[0].length >= b) { found = [start, m]; break; } // the innermost ends first
  }
  if (!found) { mdWrap(level ? `<heading level="${level}">` : '<text>', level ? '</heading>' : '</text>'); return; }
  const [start, end] = found, name = level ? 'heading' : 'text';
  const others = value.slice(start.index, start.index + start[0].length).slice(1 + start[2].length, -1).replace(/\s+level\s*=\s*(?:"[^"]*"|'[^']*')/, '');
  const tag = `<${name}${level ? ` level="${level}"` : ''}${others}>`, from = start.index + start[0].length;
  const cursor = Math.max(from, Math.min(end.index, a)) + tag.length - start[0].length;
  replaceText(editor, start.index, end.index + end[0].length, tag + value.slice(from, end.index) + `</${name}>`, cursor);
}
const doclangList = (kind) => mapLines(editor, lines => {
  const items = lines.filter((l, i) => l.trim() || lines.length === 1);
  return [`<list class="${kind}">`, ...items.map(l => '  <ldiv/>' + l.trim().replace(/^(?:[-*•]|\d+[.)])\s+/, '')), '</list>'];
});
const DOCLANG_PARTS = [
  ['Paragraph', '<text>', '</text>\n'], ['Page break', '<page_break/>\n'],
  ['Picture', '<picture>\n  <caption></caption>\n  <src uri="', '"/>\n</picture>\n'],
  ['Chart with its data', '<picture class="chart">\n  <caption>', '</caption>\n  <tabular>\n    <ched/>Name<ched/>Value<nl/>\n    <fcel/>A<fcel/>1<nl/>\n  </tabular>\n</picture>\n'],
  ['Code block', '<code>\n  <label value="python"/>\n  <content>', '</content>\n</code>\n'], ['Formula', '<formula>', '</formula>'], ['Footnote', '<footnote>', '</footnote>\n'],
  ['Page header', '<page_header>', '</page_header>\n'], ['Page footer', '<page_footer>', '</page_footer>\n'], ['Group', '<group>\n', '\n</group>\n'],
  ['Form', '<field_region>\n  <field_item>\n    <key>', '</key>\n    <value class="fillable"></value>\n  </field_item>\n</field_region>\n'],
  ['Form field', '<field_item>\n  <key>', '</key>\n  <value class="fillable"></value>\n</field_item>\n'], ['Checkbox', '<checkbox class="unselected"/>'], ['Checkbox, selected', '<checkbox class="selected"/>'],
  ['Transcript', '<track>\n  <bdiv/><seconds value="0"/><seconds value="5"/>\n  <voice>', '</voice>\n</track>\n'],
  ['Place to refer to', '<thread thread_id="', '"/>'], ['Link to a place', '<text><xref thread_id="', '"/></text>'], ['Place on the page (box)', '<location value="0"/><location value="0"/><location value="100"/><location value="100"/>'],
  ['Handwriting', '<handwriting>', '</handwriting>'], ['Blacked out text', '<redaction>', '</redaction>'], ['Text that keeps its spaces', '<content>', '</content>'], ['Comment', '<!-- ', ' -->'],
];
const DOCLANG_TABLE = '<table>\n  <caption>Caption</caption>\n  <ched/>Column 1<ched/>Column 2<ched/>Column 3<nl/>\n  <fcel/> <fcel/> <fcel/> <nl/>\n  <fcel/> <fcel/> <fcel/> <nl/>\n</table>\n';
BARS.doclang = () => {
  const wrap = (a, b) => wikiEdit(() => mdWrap(a, b)), format = (name) => wrap(`<${name}>`, `</${name}>`);
  return [[['New', 'New DocLang document', () => newDocument('dclg')], ...textStart(), '|',
    barSelect('Style of the text at the cursor', [['', 'Style'], ['0', 'Normal text'], ...[1, 2, 3, 4, 5, 6].map(n => [String(n), `Heading ${n}`])], (v) => { docBar.querySelector('[data-id=style]').value = ''; if (v) wikiEdit(() => doclangStyle(+v))(); }, 'style'),
    ['<b>B</b>', `Bold (${MOD}+B)`, format('bold')], ['<i>I</i>', `Italic (${MOD}+I)`, format('italic')], ['<u>U</u>', `Underline (${MOD}+U)`, format('underline')], ['<s>S</s>', 'Strikethrough', format('strikethrough')],
    ['x²', 'Superscript', format('superscript')], ['x₂', 'Subscript', format('subscript')], '|',
    ['• List', 'Bulleted list', wikiEdit(() => doclangList('unordered'))], ['1. List', 'Numbered list', wikiEdit(() => doclangList('ordered'))], ['Table', 'Insert a table', wikiEdit(() => mdInsert(DOCLANG_TABLE))],
    barMenu('Insert', 'More parts of a document', () => DOCLANG_PARTS.map(([label, before, after]) => ({ label, run: wikiEdit(() => after === undefined ? mdInsert(before) : mdWrap(before, after)) }))), '|',
    ['Format', 'Indent the whole document', inEditor(doclangFormat)], ['Check', 'Look for mistakes, by the rules of DocLang', doclangCheck], ['Tree', 'See the document as a tree of XML', () => openAs('xml')], '|',
    ...findButtons(), wrapButton()]];
};
DOC_VIEWS.doclang = [['read', 'Page', 'See the finished page'], ['split', 'Source', 'Edit the source, with the page next to it']];

function doclangFormat() {
  if (xmlError(editor.value)) { xmlCheck(); return; }
  // A line break between words in bold and italic would be a space.
  replaceAllText(formatXml(editor.value, '  ', (inside) => inside.some(c => /^<(?:bold|italic|underline|strikethrough|superscript|subscript|handwriting|rtl|content|redaction|marker|hint|checkbox)\b/.test(c.raw))));
}
async function doclangCheck(e) {
  const button = e.currentTarget, file = currentFile;
  const source = await currentDocText();
  if (source === null) return;
  const found = await invoke('doclang_problems', { source });
  if (file !== currentFile) return;
  if (!found.length) { toast('No mistakes found: this follows the rules of DocLang'); return; }
  const go = (p) => inEditor(() => { goToLine(p.line); toast(`Line ${p.line}: ${p.text}`, 'error', 7000); })();
  if (found.length === 1) { go(found[0]); return; }
  const at = button.getBoundingClientRect();
  showCtx(at.left, at.bottom + 2, found.slice(0, 40).map(p => ({ label: `Line ${p.line}: ${p.text}`.slice(0, 120), run: () => go(p) })));
}
// The preview keeps the last page while a tag is half written.
async function doclangPreview(file) {
  try { return await invoke('render_doclang', { source: editor.value, vaultRoot: currentFolder, filePath: file }); }
  catch (e) {
    const note = document.createElement('div');
    note.className = 'xml-error';
    note.textContent = String(e);
    return note;
  }
}
