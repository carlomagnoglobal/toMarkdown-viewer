// Viewers for messages (.eml, .emlx, .mbox, .msg), calendars (.ics, .vcs) and
// contacts (.vcf): entries at the left when there are several, one at the right.
const loadMail = () => lib('mail', async () => { await loadScript('mail/mail.js'); return MailLib; });
const PIM_ROWS = 300;

// The list at the left. Returns `pick(index)`, which also marks the row.
function pimLayout(items, { label, match, show, wide }) {
  const view = el('div', 'pim'), main = el('div', 'pim-main');
  main.tabIndex = -1;
  const pick = (i) => {
    view.querySelectorAll('.pim-list button.row').forEach(b => { const on = +b.dataset.index === i; b.classList.toggle('active', on); if (on) b.setAttribute('aria-current', 'true'); else b.removeAttribute('aria-current'); });
    main.scrollTop = 0;
    show(i, main);
  };
  if (items.length > 1 || wide) {
    const side = el('nav', 'pim-list'), rows = el('div'), filter = el('input');
    side.setAttribute('aria-label', 'Entries');
    // Not 'search': WebKit on Linux needs over a second to draw the first such box.
    filter.type = 'text';
    filter.placeholder = 'Filter';
    filter.setAttribute('aria-label', 'Filter the entries');
    let limit = PIM_ROWS, chosen = 0;
    const fill = () => {
      const words = filter.value.toLowerCase().split(/\s+/).filter(Boolean), found = [];
      items.forEach((item, i) => { const text = words.length ? match(item).toLowerCase() : ''; if (words.every(w => text.includes(w))) found.push(i); });
      rows.replaceChildren(...found.slice(0, limit).map(i => {
        const b = el('button', 'row'), [title, second, right] = label(items[i]);
        b.dataset.index = i;
        b.append(el('b', '', title), el('small', 'right', right || ''), el('span', '', second || ''));
        b.classList.toggle('active', i === chosen);
        b.onclick = () => { chosen = i; pick(i); };
        return b;
      }));
      if (found.length > limit) { const more = el('button', 'more', `Show more (${(found.length - limit).toLocaleString()} left)`); more.onclick = () => { limit += PIM_ROWS; fill(); }; rows.append(more); }
      if (!found.length) rows.append(el('p', 'pim-note', 'Nothing found.'));
    };
    filter.oninput = () => { limit = PIM_ROWS; fill(); };
    side.onkeydown = (e) => {
      const all = [...rows.children].filter(b => b.dataset.index), at = all.indexOf(document.activeElement), to = { ArrowDown: at + 1, ArrowUp: at - 1 }[e.key];
      if (to === undefined || !all[to]) return;
      e.preventDefault();
      all[to].focus();
      all[to].click();
    };
    if (items.length > 7) side.append(filter);
    side.append(rows);
    view.append(side);
    view.choose = (i) => { chosen = i; if (i >= limit) limit = i + 50; fill(); pick(i); rows.querySelector('.active')?.scrollIntoView({ block: 'nearest' }); };
  } else view.choose = pick;
  view.append(main);
  return view;
}
// Text with its web and mail addresses as links.
function linkedText(text, name = 'pim-text') {
  const box = el('div', name);
  let at = 0;
  for (const m of text.matchAll(/\bhttps?:\/\/[^\s<>"]+[^\s<>"'.,;:!?)\]}]|\b[\w.+-]+@[\w-]+(?:\.[\w-]+)+/gi)) {
    box.append(text.slice(at, m.index), webLink(m[0], /^http/i.test(m[0]) ? m[0] : 'mailto:' + m[0]));
    at = m.index + m[0].length;
  }
  box.append(text.slice(at));
  return box;
}
function webLink(text, url) {
  const a = el('a', '', text);
  a.href = url;
  a.title = url;
  a.onclick = (e) => { e.preventDefault(); e.stopPropagation(); invoke('open_url', { url }).catch(err => showError(String(err))); };
  return a;
}
function pimTable(rows) {
  const table = el('table', 'pim-fields');
  for (const [name, value] of rows) {
    if (value === undefined || value === null || value === '' || (Array.isArray(value) && !value.length)) continue;
    const tr = el('tr'), td = el('td');
    td.append(...(Array.isArray(value) ? value.flatMap((v, i) => i ? [el('br'), v] : [v]) : [value]));
    tr.append(el('th', '', name), td);
    table.append(tr);
  }
  return table;
}
const fullDate = (d) => d && !Number.isNaN(+d) ? d.toLocaleString(undefined, { dateStyle: 'full', timeStyle: 'short' }) : '';
const shortDate = (d) => d && !Number.isNaN(+d) ? d.toLocaleDateString(undefined, { dateStyle: 'medium' }) : '';

// ---- Messages ----
const latin1 = (bytes, from = 0, to = bytes.length) => new TextDecoder('windows-1252').decode(bytes.subarray(from, to));

// Where each message of a mailbox begins and ends.
function splitMailbox(bytes) {
  const starts = [], n = bytes.length;
  for (let i = 0; i >= 0 && i < n; i = bytes.indexOf(10, i) + 1 || n) {
    if (bytes[i] !== 70 || bytes[i + 1] !== 114 || bytes[i + 2] !== 111 || bytes[i + 3] !== 109 || bytes[i + 4] !== 32) continue;
    const end = bytes.indexOf(10, i), line = latin1(bytes, i, end < 0 ? n : Math.min(end, i + 300)), blank = i === 0 || bytes[i - 2] === 10 || (bytes[i - 2] === 13 && bytes[i - 3] === 10);
    // A sentence may also begin with "From".
    if (/\b\d{1,2}:\d{2}(:\d{2})?\b.*\b\d{4}\b/.test(line) || (blank && /^From \S+@\S+\s/.test(line + ' ')) || i === 0) starts.push([i, end < 0 ? n : end + 1]);
  }
  return starts.map(([, body], i) => [body, starts[i + 1]?.[0] ?? n]);
}
// ">From " at the start of a line was written so by the mailbox.
function unquoteFrom(bytes) {
  const cut = [];
  for (let i = 0; i >= 0 && i < bytes.length; i = bytes.indexOf(10, i) + 1 || bytes.length) {
    if (bytes[i] !== 62) continue;
    let j = i;
    while (bytes[j] === 62) j++;
    if (latin1(bytes, j, j + 5) === 'From ') cut.push(i);
  }
  if (!cut.length) return bytes;
  const out = new Uint8Array(bytes.length - cut.length);
  let from = 0, to = 0;
  for (const i of [...cut, bytes.length]) { out.set(bytes.subarray(from, i), to); to += i - from; from = i + 1; }
  return out;
}
// The few headers that the list shows.
function quickHeaders(bytes, from, to, decodeWords) {
  const start = latin1(bytes, from, Math.min(to, from + 65536)), text = start.slice(0, /\r?\n\r?\n/.exec(start)?.index ?? start.length).replace(/\r?\n[ \t]+/g, ' ');
  const get = (name) => { const v = new RegExp(`^${name}:[ \\t]*(.*)$`, 'im').exec(text)?.[1].trim() || ''; try { return decodeWords(/[\x80-\uffff]/.test(v) ? new TextDecoder().decode(Uint8Array.from(v, c => c.charCodeAt(0) & 255)) : v); } catch { return v; } };
  const sender = get('From');
  return { subject: get('Subject'), from: sender.replace(/\s*<[^>]*>\s*$/, '').replace(/^"(.*)"$/, '$1') || sender.replace(/[<>]/g, ''), date: new Date(get('Date').replace(/\([^)]*\)/g, '')) };
}
const EXTENSION_OF = { 'message/rfc822': 'eml', 'text/calendar': 'ics', 'application/ics': 'ics', 'text/vcard': 'vcf', 'text/x-vcard': 'vcf', 'text/plain': 'txt', 'text/html': 'html', 'text/csv': 'csv', 'application/pdf': 'pdf', 'application/zip': 'zip', 'image/jpeg': 'jpg', 'image/png': 'png', 'image/gif': 'gif', 'image/svg+xml': 'svg', 'image/webp': 'webp', 'image/bmp': 'bmp', 'image/tiff': 'tif', 'message/delivery-status': 'txt', 'text/rfc822-headers': 'txt', 'message/feedback-report': 'txt', 'application/pkcs7-signature': 'p7s', 'application/pgp-signature': 'asc' };
const bytesFrom = (content) => typeof content === 'string' ? new TextEncoder().encode(content) : new Uint8Array(content);
const people = (list) => (list || []).flatMap(p => p.group ? [`${p.name}:`, ...people(p.group)] : [p.name && p.address && p.name !== p.address ? `${p.name} <${p.address}>` : p.address || p.name]).filter(Boolean);

async function readMessage(bytes, { PostalMime }) {
  const m = await PostalMime.parse(bytes, { rfc822Attachments: true });
  const header = (name) => m.headers.find(h => h.key === name)?.value || '', kind = header('content-type').toLowerCase();
  if (!m.headers.length) throw new Error('damaged');
  const edge = /boundary\s*=\s*(?:"([^"]+)"|([^\s;]+))/i.exec(header('content-type')), cut = edge && bytes.length < 5e7 && !latin1(bytes).includes(`--${edge[1] || edge[2]}--`);
  return {
    cut, subject: m.subject || '', from: people(m.from ? [m.from] : []), sender: people(m.sender && m.sender.address !== m.from?.address ? [m.sender] : []), to: people(m.to), cc: people(m.cc), bcc: people(m.bcc), reply: people(m.replyTo),
    date: m.date ? new Date(m.date) : null, dateText: header('date'), html: m.html || '', text: m.text || '', headers: m.headers.map(h => [h.originalKey || h.key, h.value]),
    note: /multipart\/encrypted|smime-type="?enveloped-data/.test(kind) ? 'This message is encrypted, so its text cannot be shown.' : /multipart\/signed|smime-type="?signed-data/.test(kind) ? 'This message has a digital signature. It is not checked here.' : '',
    files: m.attachments.map((a, i) => {
      const type = (a.mimeType || '').toLowerCase();
      let data = bytesFrom(a.content);
      // postal-mime changes the line ends of calendars; the format asks for CRLF.
      if (/^(text\/calendar|application\/ics)$/.test(type)) data = new TextEncoder().encode(new TextDecoder().decode(data).replace(/\r?\n/g, '\r\n'));
      let name = a.filename;
      if (!name) name = (type === 'message/rfc822' ? /^subject:[ \t]*(.+)$/im.exec(latin1(data, 0, 8192))?.[1].trim().slice(0, 80) || 'Message' : type.startsWith('image/') ? 'Picture' : { 'text/calendar': 'Invitation', 'message/delivery-status': 'Delivery status' }[type] || `Attachment ${i + 1}`) + '.' + (EXTENSION_OF[type] || 'bin');
      return { name, type, data, id: (a.contentId || '').replace(/^<|>$/g, ''), related: !!a.related };
    }),
  };
}

// Outlook keeps web text inside RTF: \htmltag groups hold the tags, and what
// \htmlrtf hides is only for RTF readers.
function htmlFromRtf(rtf) {
  const codepage = /\\ansicpg(\d+)/.exec(rtf)?.[1] || '1252', decoders = new Map();
  const decoderOf = (page) => { if (!decoders.has(page)) { let d; try { d = new TextDecoder({ 932: 'shift_jis', 936: 'gbk', 949: 'euc-kr', 950: 'big5', 65001: 'utf-8', 874: 'windows-874' }[page] || 'windows-' + page); } catch { d = new TextDecoder('windows-1252'); } decoders.set(page, d); } return decoders.get(page); };
  const CHARSETS = { 128: 932, 129: 949, 134: 936, 136: 950, 161: 1253, 162: 1254, 163: 1258, 177: 1255, 178: 1256, 186: 1257, 204: 1251, 222: 874, 238: 1250 }, fonts = {};
  for (const m of rtf.matchAll(/\{\\f(\d+)\b[^{};]*?\\fcharset(\d+)/g)) fonts[m[1]] = CHARSETS[m[2]];
  let out = '', bytes = [], page = codepage, i = 0;
  const flush = () => { if (bytes.length) { out += decoderOf(page).decode(Uint8Array.from(bytes)); bytes = []; } };
  const put = (s) => { if (!state.skip && !(state.hide && !state.tag)) { flush(); out += s; } };
  let state = { skip: false, hide: false, tag: false, uc: 1, page: codepage }, stack = [], drop = 0;
  const DESTINATIONS = /^(fonttbl|colortbl|stylesheet|info|pict|object|listtable|listoverridetable|rsidtbl|generator|themedata|colorschememapping|datastore|latentstyles|header|footer|mhtmltag)$/;
  while (i < rtf.length) {
    const c = rtf[i];
    if (c === '{') { flush(); stack.push({ ...state }); i++; if (rtf.startsWith('\\*', i) && !/^\\\*\\htmltag/.test(rtf.slice(i, i + 12))) state.skip = true; } else if (c === '}') { flush(); state = stack.pop() || state; page = state.page; i++; drop = 0; } else if (c === '\\') {
      const m = /^\\([a-z]+)(-?\d+)? ?/i.exec(rtf.slice(i, i + 40));
      if (m) {
        i += m[0].length;
        const [, word, n] = m;
        if (word === 'htmltag') { state.tag = true; state.skip = false; } else if (word === 'htmlrtf') { flush(); state.hide = n !== '0'; } else if (DESTINATIONS.test(word)) state.skip = true; else if (word === 'uc') state.uc = +n; else if (word === 'f') { flush(); state.page = page = fonts[n] || codepage; } else if (word === 'u') { put(String.fromCharCode(+n & 0xffff)); drop = state.uc; } else if (word === 'par' || word === 'line') put('\r\n'); else if (word === 'tab') put('\t'); else if (word === 'bin') i += +n || 0;
        else { const s = { lquote: '‘', rquote: '’', ldblquote: '“', rdblquote: '”', bullet: '•', endash: '–', emdash: '—' }[word]; if (s) put(s); }
      } else if (rtf[i + 1] === "'") {
        const b = parseInt(rtf.slice(i + 2, i + 4), 16);
        i += 4;
        if (drop) drop--; else if (!state.skip && !(state.hide && !state.tag) && b >= 0) bytes.push(b);
      } else { const s = rtf[i + 1]; if (/[\\{}]/.test(s)) put(s); else if (s === '~') put('&nbsp;'); else if (s === '_') put('&shy;'); i += 2; }
    } else { i++; if (c === '\r' || c === '\n') continue; if (drop) drop--; else put(c); }
  }
  flush();
  return out;
}
function readOutlook(bytes, { MsgReader, decompressRTF }) {
  const buffer = bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.length);
  let reader = new MsgReader(buffer), m = reader.getFileData();
  if (!m || m.error || m.dataType !== 'msg') throw new Error('damaged');
  const page = m.messageCodepage || m.internetCodepage;
  if (page && ![1252, 20127, 28591, 65001].includes(page)) {
    reader = new MsgReader(buffer);
    reader.parserConfig = { ansiEncoding: 'cp' + page };
    m = reader.getFileData();
  }
  const mail = (x) => /@/.test(x || '') ? x : '', person = (name, address) => people([{ name, address: mail(address) }]), kind = (m.messageClass || '').toUpperCase(), day = (s) => s ? new Date(s) : null;
  let html = m.html?.length ? new TextDecoder((() => { const set = /charset=["']?([\w-]+)/i.exec(latin1(m.html, 0, 2000))?.[1]; try { return new TextDecoder(set || { 65001: 'utf-8' }[m.internetCodepage] || 'windows-1252').encoding; } catch { return 'windows-1252'; } })()).decode(m.html) : m.bodyHtml || '';
  if (!html && m.compressedRtf?.length > 16) {
    try {
      const rtf = latin1(Uint8Array.from(decompressRTF(Array.from(m.compressedRtf))));
      if (/\\fromhtml1/.test(rtf.slice(0, 400))) html = htmlFromRtf(rtf);
    } catch { /* the plain text is enough */ }
  }
  const files = (m.attachments || []).map((a, i) => { try { const f = reader.getAttachment(a), name = a.innerMsgContent ? `${a.name || 'Message'}.msg` : f.fileName || a.name || `Attachment ${i + 1}`; return { name, type: (a.attachMimeTag || '').toLowerCase(), data: new Uint8Array(f.content), id: a.pidContentId || '', related: !!a.attachmentHidden }; } catch { return null; } });
  const to = (type) => (m.recipients || []).filter(r => (r.recipType || 'to') === type).flatMap(r => person(r.name, r.smtpAddress || r.email));
  const extra = [];
  if (m.apptStartWhole) extra.push(['When', `${fullDate(day(m.apptStartWhole))} – ${fullDate(day(m.apptEndWhole))}`], ['Where', m.apptLocation]);
  return {
    subject: m.subject || '', from: person(m.senderName, m.senderSmtpAddress || mail(m.senderEmail) || m.creatorSMTPAddress), to: to('to'), cc: to('cc'), bcc: to('bcc'),
    date: day(m.clientSubmitTime || m.messageDeliveryTime), html, text: m.body || '', extra, files: files.filter(Boolean),
    contact: kind.startsWith('IPM.CONTACT') ? { name: m.name || m.subject, org: [m.title, m.companyName].filter(Boolean).join(', '), fields: [['E-mail', m.email1EmailAddress && webLink(m.email1EmailAddress, 'mailto:' + m.email1EmailAddress)], ['Work phone', m.businessTelephoneNumber], ['Mobile', m.mobileTelephoneNumber], ['Home phone', m.homeTelephoneNumber], ['Fax', m.businessFaxNumber], ['Address', m.workAddress || m.postalAddress], ['Website', m.businessHomePage]] } : null,
    headers: (m.headers || '').replace(/\r?\n[ \t]+/g, ' ').split(/\r?\n/).map(l => /^([^:\s]+):\s*(.*)$/.exec(l)?.slice(1)).filter(Boolean),
    note: files.includes(null) ? 'An attachment of this message is damaged.' : /SMIME/.test(kind) ? 'This message has a digital signature or is encrypted. That is not checked here.' : { 'IPM.TASK': 'Outlook task', 'IPM.STICKYNOTE': 'Outlook note', 'IPM.APPOINTMENT': 'Outlook appointment', 'IPM.POST': 'Outlook post' }[kind] || '',
  };
}

// A message's page: no scripts, forms or frames, and nothing from the internet
// unless asked for, because senders see when their pictures are fetched.
function messageFrame(html, files, me, remote) {
  const doc = new DOMParser().parseFromString(html, 'text/html'), urls = new Map();
  doc.querySelectorAll('script, iframe, frame, object, embed, applet, base, link, meta, noscript, audio, video').forEach(e => e.remove());
  const byId = (id) => { try { id = decodeURIComponent(id); } catch {} const f = files.find(f => f.id && f.id === id) || files.find(f => f.name === id.split('@')[0]); if (!f) return ''; f.shown = true; if (!urls.has(f)) { const u = URL.createObjectURL(new Blob([f.data], { type: /^image\//.test(f.type) ? f.type : 'image/' + ({ jpg: 'jpeg', svg: 'svg+xml' }[typeKey(f.name)] || typeKey(f.name)) })); urls.set(f, u); me.urls.push(u); } return urls.get(f); };
  const inline = (css) => css.replace(/url\(\s*(['"]?)cid:([^'")]+)\1\s*\)/gi, (_, q, id) => `url("${byId(id)}")`);
  let blocked = false;
  const outside = (s) => /^\s*(https?:)?\/\//i.test(s);
  for (const e of doc.querySelectorAll('*')) {
    for (const a of [...e.attributes]) {
      const name = a.name.toLowerCase();
      if (name.startsWith('on') || ['srcdoc', 'action', 'formaction', 'ping', 'autofocus'].includes(name)) e.removeAttribute(a.name);
      else if (['src', 'background', 'poster', 'srcset', 'xlink:href'].includes(name) || (name === 'href' && !/^(a|area)$/i.test(e.localName))) { if (/^\s*cid:/i.test(a.value)) e.setAttribute(a.name, byId(a.value.trim().slice(4))); else if (outside(a.value)) blocked = true; else if (name === 'src' && !/^\s*data:/i.test(a.value)) { const u = byId(a.value.trim()); if (u) e.src = u; else e.removeAttribute('src'); } } else if (name === 'style') { if (/cid:/i.test(a.value)) e.setAttribute('style', inline(a.value)); if (/url\(\s*['"]?(https?:)?\/\//i.test(a.value)) blocked = true; }
    }
    // The page is always light, so its rules for dark screens must not count.
    if (e.localName === 'style') { e.textContent = e.textContent.replace(/\(\s*prefers-color-scheme\s*:\s*dark\s*\)/gi, '(max-width: 0)').replace(/\(\s*prefers-color-scheme\s*:\s*light\s*\)/gi, '(min-width: 0)'); if (/cid:/i.test(e.textContent)) e.textContent = inline(e.textContent); if (/(url\(\s*['"]?|@import\s+['"])(https?:)?\/\//i.test(e.textContent)) blocked = true; }
    if (/^(a|area)$/.test(e.localName) && e.getAttribute('href')) { e.title = e.getAttribute('href'); e.removeAttribute('target'); }
  }
  const frame = el('iframe', 'mail-page');
  frame.title = 'Message';
  // Same origin, so that the app can handle links. WebKit only tells the app of
  // clicks where scripts are allowed; the policy below blocks all of the message's.
  frame.setAttribute('sandbox', 'allow-same-origin allow-scripts');
  frame.srcdoc = `<!doctype html><meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src 'none'; form-action 'none'; base-uri 'none'; style-src 'unsafe-inline'; font-src data:; img-src data: blob:${remote ? ' https: http:' : ''}"><meta name="referrer" content="no-referrer"><style>html{background:#fff;color:#1b1b1b;font:14px/1.5 system-ui,sans-serif;overflow-y:hidden}body{margin:14px;overflow-wrap:break-word}img{max-width:100%}</style>${doc.head.innerHTML}${doc.body.outerHTML}`;
  frame.onload = () => {
    const d = frame.contentDocument;
    if (!d?.body) return;
    const fit = () => { frame.style.height = '0'; frame.style.height = Math.min(30000, Math.max(60, d.documentElement.scrollHeight + 4)) + 'px'; };
    let wide = 0;
    fit();
    d.querySelectorAll('img').forEach(i => { i.addEventListener('load', fit); i.addEventListener('error', fit); });
    const watch = new ResizeObserver(() => { if (frame.clientWidth !== wide) { wide = frame.clientWidth; fit(); } });
    watch.observe(frame);
    me.watches.push(watch);
    d.addEventListener('click', (e) => {
      const a = e.target.closest?.('a[href], area[href]');
      if (!a) return;
      e.preventDefault();
      const url = a.getAttribute('href').trim();
      if (url.startsWith('#')) { let to = null; try { to = d.getElementById(decodeURIComponent(url.slice(1))) || d.getElementsByName(decodeURIComponent(url.slice(1)))[0]; } catch {} to?.scrollIntoView(); } else invoke('open_url', { url }).catch(err => showError(String(err)));
    });
    d.addEventListener('submit', e => e.preventDefault());
  };
  return { frame, blocked };
}

function showMessage(m, box, me) {
  me.release();
  const text = m.contact ? '' : m.text.replace(/\r\n?/g, '\n').trimEnd(), body = el('div'), bar = el('div', 'mail-bar');
  box.replaceChildren();
  if (m.contact) box.append(...contactCard(m.contact)); else {
    box.append(el('h2', '', m.subject || '(No subject)'), pimTable([['From', m.from], ['Sender', m.sender], ['To', m.to], ['Cc', m.cc], ['Bcc', m.bcc], ['Reply to', m.reply?.join() !== m.from.join() && m.reply], ['Date', fullDate(m.date) || m.dateText], ...(m.extra || [])].map(([a, b]) => [a, b || ''])));
  }
  if (m.cut) { const w = el('div', 'incomplete-warning', 'This message is incomplete: its end is missing.'); w.setAttribute('role', 'alert'); box.prepend(w); }
  if (m.note) box.append(el('p', 'pim-note', m.note));
  let asPage = !!m.html, remote = false;
  const draw = () => {
    me.release();
    bar.replaceChildren();
    if (m.html && text) for (const [name, on] of [['Page', true], ['Plain text', false]]) { const b = el('button', asPage === on ? 'active' : '', name); b.setAttribute('aria-pressed', asPage === on); b.onclick = () => { asPage = on; draw(); }; bar.append(b); }
    if (!asPage) { body.replaceChildren(text || m.contact ? linkedText(m.contact ? m.text.trim() : text) : el('p', 'pim-note', m.files.length ? 'This message has no text of its own.' : 'This message is empty.')); return; }
    const { frame, blocked } = messageFrame(m.html, m.files, me, remote);
    if (blocked && !remote) { const b = el('button', '', 'Load pictures'); b.onclick = () => { remote = true; draw(); }; bar.append(el('span', '', 'Pictures from the internet are not loaded, because the sender could see that you opened this message.'), b); }
    body.replaceChildren(frame);
  };
  draw();
  // Pictures that the page shows are not listed again, unless they have a place of their own.
  const files = m.files.filter(f => !(f.shown && f.id));
  if (files.length) {
    const list = el('ul', 'mail-files');
    list.setAttribute('aria-label', 'Attachments');
    for (const f of files) {
      const li = el('li'), open = el('button', '', f.name), save = el('button', 'save', 'Save');
      open.title = `Open a read-only copy${f.type ? ` (${f.type})` : ''}`;
      save.title = 'Save this attachment';
      save.setAttribute('aria-label', `Save ${f.name}`);
      open.onclick = async () => { try { await openInNewTab(await invoke('attachment_view', { name: f.name, data: await base64Of(new Blob([f.data])) })); } catch (e) { showError(String(e)); } };
      save.onclick = async () => { try { const to = await invoke('save_attachment', { name: f.name, data: await base64Of(new Blob([f.data])) }); if (to) toast('Saved to ' + to); } catch (e) { showError(String(e)); } };
      li.append(open, el('small', '', formatFileSize(f.data.length)), save);
      list.append(li);
    }
    box.append(list);
  }
  box.append(bar, body);
  if (m.headers.length) {
    const more = el('details', 'mail-headers');
    more.append(el('summary', '', `All headers (${m.headers.length})`), pimTable(m.headers.map(([k, v]) => [k, v || ' '])));
    box.append(more);
  }
}

async function openMail(path, me, current) {
  if (docSize > 1.2e9) throw new Error('This file is too large to be shown here (over 1.2 GB).');
  const [buffer, tools] = await Promise.all([bytesOf(path), loadMail()]), type = typeKey(path);
  let bytes = new Uint8Array(buffer);
  if (!current()) return;
  Object.assign(me, { urls: [], watches: [], release() { me.urls.splice(0).forEach(u => URL.revokeObjectURL(u)); me.watches.splice(0).forEach(w => w.disconnect()); } });
  me.close = me.release;
  const damaged = new Error(`This ${type.toUpperCase()} file is damaged or incomplete.`), outlook = bytes[0] === 0xd0 && bytes[1] === 0xcf;
  if (!bytes.length) throw new Error('This file is empty.');
  if (outlook || type !== 'mbox' && type !== 'mbx') {
    if (type === 'emlx') { const n = /^\s*(\d+)\s*\n/.exec(latin1(bytes, 0, 40)); if (n) bytes = bytes.subarray(n[0].length, n[0].length + +n[1]); }
    let m;
    try { m = outlook ? readOutlook(bytes, tools) : await readMessage(bytes, tools); } catch { throw damaged; }
    if (!current()) return;
    const view = pimLayout([m], { show: (_, box) => showMessage(m, box, me) });
    viewerWrap.replaceChildren(view);
    view.choose(0);
    // Pictures that are shown in the message are not in its list.
    const count = m.files.filter(f => !(f.shown && f.id)).length;
    me.note = count ? `${count} ${count === 1 ? 'attachment' : 'attachments'}` : '';
    return;
  }
  const parts = splitMailbox(bytes);
  if (!parts.length) throw damaged;
  const items = parts.map(([from, to]) => ({ from, to, head: quickHeaders(bytes, from, to, tools.decodeWords) }));
  let turn = 0;
  // Without a date of its own, what the mailbox says: "From a@b.c Fri Dec 25 16:00:00 2026".
  const arrival = (i) => { const line = latin1(bytes, bytes.lastIndexOf(10, items[i].from - 2) + 1, items[i].from), m = /\b(\w{3}) +(\d{1,2}) (\d{1,2}:\d{2}(?::\d{2})?)\b.*\b(\d{4})\b/.exec(line); return m ? new Date(`${m[1]} ${m[2]}, ${m[4]} ${m[3]}`) : null; };
  items.forEach((item, i) => { if (Number.isNaN(+item.head.date)) item.head.date = arrival(i); });
  const view = pimLayout(items, {
    label: ({ head }) => [head.from || '(Unknown sender)', head.subject || '(No subject)', shortDate(head.date)], match: ({ head }) => `${head.from} ${head.subject} ${shortDate(head.date)}`,
    show: async (i, box) => {
      const mine = ++turn;
      setPosition(path, { item: i });
      try { const m = await readMessage(unquoteFrom(bytes.subarray(items[i].from, items[i].to)), tools); if (!m.date && !m.dateText) m.date = items[i].head.date; if (current() && mine === turn) showMessage(m, box, me); } catch { if (current() && mine === turn) { me.release(); box.replaceChildren(el('p', 'pim-note', 'This message is damaged or empty.')); } }
    },
  });
  viewerWrap.replaceChildren(view);
  me.note = `${items.length.toLocaleString()} ${items.length === 1 ? 'message' : 'messages'}`;
  view.choose(Math.min(items.length - 1, getPosition(path)?.item || 0));
}

// ---- The lines of vCard and iCalendar ----
const unquotePrintable = (s, set) => { const b = []; for (let i = 0; i < s.length; i++) { const hex = s[i] === '=' && /^[0-9a-f]{2}$/i.test(s.slice(i + 1, i + 3)); if (hex) { b.push(parseInt(s.slice(i + 1, i + 3), 16)); i += 2; } else b.push(...new TextEncoder().encode(s[i])); } try { return new TextDecoder(set || 'utf-8').decode(Uint8Array.from(b)); } catch { return new TextDecoder().decode(Uint8Array.from(b)); } };
function contentLines(text) {
  const out = [], raw = text.replace(/^\uFEFF/, '').split(/\r\n|\n|\r/);
  for (let i = 0; i < raw.length; i++) {
    let line = raw[i];
    if (/^[^:]*ENCODING=QUOTED-PRINTABLE/i.test(line) || /^[^:]*;QUOTED-PRINTABLE[;:]/i.test(line)) while (line.endsWith('=') && i + 1 < raw.length) line = line.slice(0, -1) + raw[++i];
    while (i + 1 < raw.length && /^[ \t]/.test(raw[i + 1]) && raw[i + 1].trim()) line += raw[++i].slice(1);
    // The value follows the first ":" that is not in quotes.
    const m = /^((?:[^":;]|"[^"]*")+)((?:;(?:[^":;]|"[^"]*")*)*):([\s\S]*)$/.exec(line);
    if (!m) continue;
    const params = {}, dot = m[1].lastIndexOf('.');
    for (const p of m[2].match(/(?:[^";]|"[^"]*")+/g) || []) {
      const eq = p.indexOf('='), bare = eq < 0 ? p : '';
      const key = eq > 0 ? p.slice(0, eq).toUpperCase() : /^(quoted-printable|base64|b|8bit|7bit)$/i.test(bare) ? 'ENCODING' : 'TYPE';
      (params[key] ||= []).push(...(eq > 0 ? p.slice(eq + 1) : bare).replace(/"/g, '').split(',').filter(Boolean));
    }
    let value = m[3];
    if (/^quoted-printable$/i.test(params.ENCODING?.[0])) value = unquotePrintable(value, params.CHARSET?.[0]);
    out.push({ name: m[1].slice(dot + 1).toUpperCase(), group: dot > 0 ? m[1].slice(0, dot) : '', params, value });
  }
  return out;
}
const unescapeText = (s) => s.replace(/\\([nN\\,;:])/g, (_, c) => /n/i.test(c) ? '\n' : c);
const splitValue = (s, by = ';') => s.match(by === ';' ? /(?:\\[\s\S]|[^\\;])*(?:;|$)/g : /(?:\\[\s\S]|[^\\,])*(?:,|$)/g).slice(0, -1).map(x => unescapeText(x.endsWith(by) ? x.slice(0, -1) : x).trim());

// ---- Contacts ----
const TYPE_NAMES = { CELL: 'mobile', HOME: 'home', WORK: 'work', FAX: 'fax', PAGER: 'pager', MAIN: 'main', IPHONE: 'iPhone', OTHER: 'other', CAR: 'car', VIDEO: 'video', MSG: 'messages', TEXT: 'text', DOM: '', PREF: '', VOICE: '', INTERNET: '', INTL: '', POSTAL: '', PARCEL: '', X400: '' };
function readContacts(text) {
  const cards = [];
  let card = null, depth = 0;
  for (const line of contentLines(text)) {
    if (line.name === 'BEGIN' && /^vcard$/i.test(line.value.trim())) { if (depth++ === 0) cards.push(card = { lines: [], cut: true }); } else if (line.name === 'END' && /^vcard$/i.test(line.value.trim())) { if (--depth <= 0) { if (card) card.cut = false; card = null; depth = 0; } } else if (depth === 1) card?.lines.push(line);
  }
  return cards.map(({ lines, cut }) => {
    const all = (name) => lines.filter(l => l.name === name && l.value.trim()), one = (name) => all(name)[0], plain = (name) => one(name) ? unescapeText(one(name).value).trim() : '';
    const n = one('N') ? splitValue(one('N').value) : [], built = [n[3], n[1], n[2], n[0], n[4]].filter(Boolean).join(' '), org = one('ORG') ? splitValue(one('ORG').value).filter(Boolean).join(', ') : '';
    const kind = (l, or) => { const own = l.group && lines.find(x => x.name === 'X-ABLABEL' && x.group === l.group)?.value.replace(/^_\$!<(.*)>!\$_$/, '$1'), types = (l.params.TYPE || []).map(t => t.toUpperCase()); const names = types.map(t => TYPE_NAMES[t] ?? t.toLowerCase()).filter(Boolean); return own ? `${or} (${own.toLowerCase()})` : names.length ? `${or} (${[...new Set(names)].join(', ')})` : or; };
    const day = (s) => { const m = /^(\d{4})-?(\d\d)-?(\d\d)/.exec(s), y = /^--(\d\d)-?(\d\d)/.exec(s); return m ? new Date(+m[1], m[2] - 1, +m[3]).toLocaleDateString(undefined, { dateStyle: 'long' }) : y ? new Date(2000, y[1] - 1, +y[2]).toLocaleDateString(undefined, { month: 'long', day: 'numeric' }) : s; };
    const fields = [];
    for (const l of all('TEL')) fields.push([kind(l, 'Phone'), unescapeText(l.value).replace(/^tel:/i, '')]);
    for (const l of all('EMAIL')) { const v = unescapeText(l.value).trim(); fields.push([kind(l, 'E-mail'), /@/.test(v) ? webLink(v, 'mailto:' + v) : v]); }
    for (const l of all('ADR')) { const [box, more, street, city, region, code, country] = splitValue(l.value); fields.push([kind(l, 'Address'), [street, more, box, [code, city].filter(Boolean).join(' '), region, country].filter(Boolean).join('\n')]); }
    for (const l of all('URL')) { const v = unescapeText(l.value).trim(); fields.push([kind(l, 'Website'), /^https?:/i.test(v) ? webLink(v, v) : v]); }
    for (const [name, title] of [['IMPP', 'Chat'], ['X-JABBER', 'Jabber'], ['X-SKYPE', 'Skype'], ['X-SKYPE-USERNAME', 'Skype'], ['X-AIM', 'AIM'], ['X-ICQ', 'ICQ'], ['X-SOCIALPROFILE', 'Profile'], ['RELATED', 'Related'], ['X-ABRELATEDNAMES', 'Related'], ['X-SPOUSE', 'Spouse'], ['LANG', 'Language'], ['ROLE', 'Role'], ['TZ', 'Time zone'], ['GEO', 'Position'], ['MEMBER', 'Member']]) for (const l of all(name)) fields.push([kind(l, title), unescapeText(l.value)]);
    for (const [name, title] of [['BDAY', 'Birthday'], ['ANNIVERSARY', 'Anniversary'], ['X-ANNIVERSARY', 'Anniversary'], ['X-ABDATE', 'Date']]) for (const l of all(name)) fields.push([kind(l, title).replace(' (pref)', ''), day(l.value.trim())]);
    if (one('CATEGORIES')) fields.push(['Groups', splitValue(one('CATEGORIES').value, ',').join(', ')]);
    for (const l of all('NOTE')) fields.push(['Note', linkedText(unescapeText(l.value))]);
    let photo = null;
    const p = one('PHOTO') || one('LOGO');
    if (p) {
      const data = /^data:(image\/[\w.+-]+);base64,(.*)$/is.exec(p.value.trim()), type = (p.params.TYPE || p.params.MEDIATYPE || ['jpeg'])[0].toLowerCase().replace('image/', '').replace('jpg', 'jpeg');
      if (data) photo = `data:${data[1]};base64,${data[2].replace(/[^\w+/=]/g, '')}`; else if (/^(b|base64)$/i.test(p.params.ENCODING?.[0])) photo = `data:image/${/^[\w.+-]+$/.test(type) ? type : 'jpeg'};base64,${p.value.replace(/[^\w+/=]/g, '')}`; else if (/^https?:/i.test(p.value)) fields.push(['Photo', webLink(p.value.trim(), p.value.trim())]);
    }
    const name = plain('FN') || built || org || plain('NICKNAME') || (all('EMAIL')[0]?.value ?? '') || all('TEL')[0]?.value || '(No name)', nick = plain('NICKNAME');
    return { name, org: [plain('TITLE'), org !== name && org].filter(Boolean).join(', '), nick: nick !== name ? nick : '', fields, photo, cut, group: /^group$/i.test(plain('KIND') || plain('X-ADDRESSBOOKSERVER-KIND')) };
  });
}
function contactCard(c) {
  const head = el('div', 'contact-head'), names = el('div'), letters = el('div', 'contact-photo', (c.name.match(/[\p{L}\p{N}]+/gu) || ['?']).slice(0, 2).map(w => [...w][0].toUpperCase()).join(''));
  letters.setAttribute('aria-hidden', 'true');
  if (c.photo) { const img = el('img', 'contact-photo'); img.alt = `Photo of ${c.name}`; img.src = c.photo; img.onerror = () => img.replaceWith(letters); head.append(img); } else head.append(letters);
  names.append(el('h2', '', c.name));
  for (const t of [c.org, c.nick && `“${c.nick}”`, c.group && 'Group']) if (t) names.append(el('p', 'pim-note', t));
  head.append(names);
  return [head, pimTable(c.fields), ...(c.cut ? [el('p', 'pim-note', 'This contact is incomplete: its end is missing.')] : [])];
}
// Text files of these kinds: UTF-8, or what older programs wrote.
async function pimText(path) {
  const bytes = new Uint8Array(await bytesOf(path));
  if (bytes[0] === 0xff && bytes[1] === 0xfe) return new TextDecoder('utf-16le').decode(bytes);
  if (bytes[0] === 0xfe && bytes[1] === 0xff) return new TextDecoder('utf-16be').decode(bytes);
  try { return new TextDecoder('utf-8', { fatal: true }).decode(bytes); } catch { return new TextDecoder('windows-1252').decode(bytes); }
}
async function openContacts(path, me, current) {
  const cards = readContacts(await pimText(path));
  if (!current()) return;
  if (!cards.length) throw new Error(`This ${typeKey(path).toUpperCase()} file has no contacts in it.`);
  cards.sort((a, b) => a.name.localeCompare(b.name));
  const view = pimLayout(cards, {
    label: c => [c.name, c.org || c.fields.map(f => f[1]?.textContent ?? f[1])[0]], match: c => [c.name, c.org, c.nick, ...c.fields.map(f => f[1]?.textContent ?? f[1])].join(' '),
    show: (i, box) => { setPosition(path, { item: i }); box.replaceChildren(...contactCard(cards[i])); },
  });
  viewerWrap.replaceChildren(view);
  me.note = `${cards.length.toLocaleString()} ${cards.length === 1 ? 'contact' : 'contacts'}`;
  view.choose(Math.min(cards.length - 1, getPosition(path)?.item || 0));
}

// ---- Calendars ----
// vCalendar 1.0 → lines that the iCalendar reader takes.
function fromOldCalendar(text) {
  return contentLines(text).map(({ name, params, value }) => {
    if (/^(BEGIN|END)$/.test(name)) return `${name}:${value.trim()}`;
    if (/^(SUMMARY|DESCRIPTION|LOCATION|UID|CATEGORIES)$/.test(name)) return `${name}:${unescapeText(value).replace(/\\/g, '\\\\').replace(/\n/g, '\\n').replace(/\r/g, '').replace(/([,;])/g, '\\$1')}`;
    return /^(DTSTART|DTEND|DUE|COMPLETED|STATUS|PRIORITY)$/.test(name) ? `${name}${/^\d{8}$/.test(value.trim()) ? ';VALUE=DATE' : ''}:${value.trim().replace(/^NEEDS ACTION$/i, 'NEEDS-ACTION')}` : name === 'RRULE' ? 'X-OLD-RULE:yes' : '';
  }).filter(Boolean).join('\r\n');
}
// A wall clock time in a named zone → a moment. null: the zone is not known.
function inZone(t, zone) {
  try {
    const f = new Intl.DateTimeFormat('en-US', { timeZone: zone, hourCycle: 'h23', year: 'numeric', month: 'numeric', day: 'numeric', hour: 'numeric', minute: 'numeric', second: 'numeric' }), want = Date.UTC(t.year, t.month - 1, t.day, t.hour, t.minute, t.second);
    let at = want;
    for (let i = 0; i < 2; i++) { const p = Object.fromEntries(f.formatToParts(new Date(at)).map(x => [x.type, +x.value])); at += want - Date.UTC(p.year, p.month - 1, p.day, p.hour, p.minute, p.second); }
    return new Date(at);
  } catch { return null; }
}
const dayStart = (d) => new Date(d.getFullYear(), d.getMonth(), d.getDate()), addDays = (d, n) => new Date(d.getFullYear(), d.getMonth(), d.getDate() + n), dayKey = (d) => d.getFullYear() * 10000 + d.getMonth() * 100 + d.getDate();

// The times of an event that repeats, in order. ical.js can do this too, but it loses
// dates when one of several rules ends, leaves out the first date when there are only
// extra dates, and puts 29 February on 1 March.
function* repeatTimes(e, first, ICAL) {
  const times = (name) => e.getAllProperties(name).flatMap(p => p.getValues()), without = new Set(times('exdate').map(t => t.toUnixTime()));
  const extra = [first, ...times('rdate')].sort((a, b) => a.compare(b));
  const sources = [{ next: () => extra.shift() }, ...times('rrule').map(rule => {
    const leap = rule.freq === 'YEARLY' && first.month === 2 && first.day === 29 && !Object.keys(rule.parts || {}).length;
    return (leap ? new ICAL.Recur({ freq: 'MONTHLY', interval: 12 * (rule.interval || 1), count: rule.count, until: rule.until }) : rule).iterator(first);
  })].map(from => ({ from, at: from.next()?.clone() }));
  for (let last = null; ;) {
    const s = sources.reduce((a, b) => b.at && (!a?.at || b.at.compare(a.at) < 0) ? b : a, null);
    if (!s?.at) return;
    const t = s.at, key = t.toUnixTime();
    s.at = s.from.next()?.clone();
    if (key !== last && !without.has(key)) yield t;
    last = key;
  }
}

function readCalendar(text, { ICAL }) {
  if (/^VERSION:\s*1\.0/im.test(text.slice(0, 2000))) text = fromOldCalendar(text);
  // One bad line should not hide the rest.
  const lines = text.replace(/^\uFEFF/, '').split(/\r\n|\n|\r/).filter((l, i, all) => l.trim() && (/^[ \t]/.test(l) || /^[\w.-]+[;:]/.test(l)));
  let cut = false;
  const open = [];
  for (const l of lines) { const m = /^(BEGIN|END):\s*([\w-]+)/i.exec(l); if (m) { if (m[1].toUpperCase() === 'BEGIN') open.push(m[2]); else open.pop(); } }
  if (open.length) { cut = true; lines.push(...open.reverse().map(n => 'END:' + n)); }
  ICAL.design.strict = false;
  const found = ICAL.parse(lines.join('\r\n')), roots = (Array.isArray(found[0]) ? found : [found]).map(j => new ICAL.Component(j)), entries = [];
  let name = '';
  for (const root of roots) {
    name ||= root.getFirstPropertyValue('x-wr-calname') || '';
    ICAL.TimezoneService.reset();
    for (const z of root.getAllSubcomponents('vtimezone')) try { ICAL.TimezoneService.register(z); } catch {}
    const events = root.getAllSubcomponents('vevent'), changed = events.filter(e => e.hasProperty('recurrence-id')), whole = events.filter(e => !e.hasProperty('recurrence-id'));
    const moment = (t, zone) => !t ? null : t.isDate ? new Date(t.year, t.month - 1, t.day) : zone && t.zone === ICAL.Timezone.localTimezone ? inZone(t, zone) || t.toJSDate() : t.toJSDate();
    // Extra dates may be given as periods, with a length of their own.
    const lengths = new Map();
    for (const e of events) for (const p of e.getAllProperties('rdate')) if (p.getValues().some(v => v instanceof ICAL.Period)) {
      const starts = p.getValues().map(v => v.start || v), plain = new ICAL.Property('rdate');
      for (const v of p.getValues()) if (v instanceof ICAL.Period) lengths.set(`${e.getFirstPropertyValue('uid')} ${v.start.toUnixTime()}`, (v.getEnd().toUnixTime() - v.start.toUnixTime()) * 1000);
      if (p.getParameter('tzid')) plain.setParameter('tzid', p.getParameter('tzid'));
      plain.resetType('date-time');
      plain.setValues(starts);
      e.removeProperty(p);
      e.addProperty(plain);
    }
    for (const e of [...whole, ...changed.filter(c => !whole.some(w => w.getFirstPropertyValue('uid') === c.getFirstPropertyValue('uid')))]) {
      const ev = new ICAL.Event(e, { exceptions: e.hasProperty('recurrence-id') ? [] : changed.filter(c => c.getFirstPropertyValue('uid') === e.getFirstPropertyValue('uid')), strictExceptions: false });
      if (!ev.startDate) { entries.push({ kind: 'Event', c: e, title: String(ev.summary || ''), start: null, times: () => [] }); continue; }
      const zone = e.getFirstProperty('dtstart').getParameter('tzid'), start = moment(ev.startDate, zone), allDay = ev.startDate.isDate, until = (from, to) => { let end = moment(to, zone); if (!end || end < from) end = from; return end; };
      const slot = (x) => { const own = x.item?.component?.getFirstProperty('dtstart')?.getParameter('tzid') ?? zone, from = moment(x.startDate, own), day = x.startDate.isDate; let to = moment(x.endDate, own); if (!to || to < from) to = from; return { from, to, allDay: day, item: x.item?.component || e }; };
      const entry = { kind: 'Event', c: e, title: String(ev.summary || ''), start, end: until(start, ev.endDate), allDay, zone, repeats: ev.isRecurring() };
      // The times that touch a period.
      entry.times = (a, b) => {
        if (!entry.repeats) return start < b && (entry.end > a || +start >= +a) ? [{ from: start, to: entry.end, allDay, item: e }] : [];
        const out = [];
        try {
          let i = 0;
          for (const t of repeatTimes(e, ev.startDate, ICAL)) {
            if (++i > 20000) break;
            const x = slot(ev.getOccurrenceDetails(t)), long = lengths.get(`${e.getFirstPropertyValue('uid')} ${t.toUnixTime()}`);
            if (long && x.item === e) x.to = new Date(+x.from + long);
            if (moment(t, zone) >= b && x.from >= b) break;
            if (x.from < b && (x.to > a || +x.from >= +a)) out.push(x);
          }
        } catch (error) { console.warn('How this event repeats cannot be read:', error); if (!out.length && start < b && entry.end >= a) out.push({ from: start, to: entry.end, allDay, item: e }); }
        return out;
      };
      entries.push(entry);
    }
    for (const [type, kind] of [['vtodo', 'Task'], ['vjournal', 'Journal'], ['vfreebusy', 'Free or busy']]) for (const c of root.getAllSubcomponents(type)) {
      const get = (n) => moment(c.getFirstPropertyValue(n), c.getFirstProperty(n)?.getParameter('tzid')), start = get('due') || get('dtstart'), allDay = !!(c.getFirstPropertyValue('due') || c.getFirstPropertyValue('dtstart'))?.isDate;
      entries.push({ kind, c, title: String(c.getFirstPropertyValue('summary') || kind), start, end: start, allDay, due: type === 'vtodo' && !!get('due'), times: (a, b) => start && start >= a && start < b ? [{ from: start, to: start, allDay, item: c }] : [] });
    }
  }
  entries.sort((a, b) => (a.start || 8e15) - (b.start || 8e15));
  return { name, entries, cut };
}
const DAY_NAMES = { SU: 0, MO: 1, TU: 2, WE: 3, TH: 4, FR: 5, SA: 6 }, dayName = (n, style = 'long') => new Date(2023, 0, 1 + n).toLocaleDateString('en', { weekday: style });
function ruleText(r) {
  const n = r.interval || 1, unit = { YEARLY: 'year', MONTHLY: 'month', WEEKLY: 'week', DAILY: 'day', HOURLY: 'hour', MINUTELY: 'minute', SECONDLY: 'second' }[r.freq] || '', on = r.parts || {}, th = (k) => k < 0 ? (k === -1 ? 'last' : `${th(-k)} to last`) : k + (k % 100 > 10 && k % 100 < 14 ? 'th' : { 1: 'st', 2: 'nd', 3: 'rd' }[k % 10] || 'th');
  let s = n === 1 ? `Every ${unit}` : `Every ${n} ${unit}s`;
  if (on.BYDAY) s += ' on ' + on.BYDAY.map(d => { const m = /^([+-]?\d+)?(\w\w)$/.exec(d); return m ? (m[1] ? `the ${th(+m[1])} ` : '') + dayName(DAY_NAMES[m[2]]) : d; }).join(', ');
  if (on.BYMONTHDAY) s += ` on the ${on.BYMONTHDAY.map(d => th(+d)).join(', ')}`;
  if (on.BYMONTH) s += ` in ${on.BYMONTH.map(m => new Date(2023, m - 1, 1).toLocaleDateString('en', { month: 'long' })).join(', ')}`;
  if (r.count) s += `, ${r.count} times`;
  if (r.until) s += `, until ${new Date(r.until.year, r.until.month - 1, r.until.day).toLocaleDateString(undefined, { dateStyle: 'long' })}`;
  return s;
}
const clock = (d) => d.toLocaleTimeString(undefined, { timeStyle: 'short' }), longDay = (d) => d.toLocaleDateString(undefined, { dateStyle: 'full' });
function periodText({ from, to, allDay }) {
  if (allDay) { const last = to > from ? addDays(to, -1) : from; return dayKey(last) === dayKey(from) ? `${longDay(from)}, all day` : `${longDay(from)} – ${longDay(last)}`; }
  if (+from === +to) return `${longDay(from)}, ${clock(from)}`;
  return dayKey(from) === dayKey(to) ? `${longDay(from)}, ${clock(from)} – ${clock(to)}` : `${longDay(from)}, ${clock(from)} – ${longDay(to)}, ${clock(to)}`;
}
function entryDetails(entry, slot) {
  const c = slot?.item || entry.c, get = (n) => { const v = c.getFirstPropertyValue(n); return v === null || v === undefined ? '' : String(v); }, first = c.getFirstProperty('dtstart');
  const person = (p) => { const address = String(p.getFirstValue()).replace(/^mailto:/i, ''), name = p.getParameter('cn'), state = { ACCEPTED: 'accepted', DECLINED: 'declined', TENTATIVE: 'maybe', 'NEEDS-ACTION': 'no answer yet', DELEGATED: 'delegated' }[String(p.getParameter('partstat')).toUpperCase()]; return (name && name !== address ? `${name} <${address}>` : address) + (state ? ` (${state})` : ''); };
  const zone = first?.getParameter('tzid'), when = slot ? periodText(slot) : entry.start ? periodText({ from: entry.start, to: entry.end || entry.start, allDay: entry.allDay }) : '', t = first?.getFirstValue();
  const alarm = (a) => { const v = a.getFirstPropertyValue('trigger'); if (!v?.toSeconds) return v ? String(v) : ''; const s = v.toSeconds(), n = Math.abs(s), [size, name] = n && n % 86400 === 0 ? [86400, 'day'] : n && n % 3600 === 0 ? [3600, 'hour'] : [60, 'minute']; return !n ? 'At the start' : `${n / size} ${name}${n / size === 1 ? '' : 's'} ${s < 0 ? 'before' : 'after'}`; };
  const rules = c.getAllProperties('rrule').map(p => ruleText(p.getFirstValue())), url = get('url'), dates = entry.kind === 'Free or busy' ? c.getAllProperties('freebusy').flatMap(p => p.getValues()).slice(0, 200).map(v => v?.start ? periodText({ from: v.start.toJSDate(), to: v.getEnd().toJSDate() }) : String(v)) : [];
  const box = [el('h2', '', String(get('summary') || entry.title || '(No title)')), pimTable([
    ['Kind', entry.kind === 'Event' ? '' : entry.kind], [entry.due ? 'Due' : 'When', when], ['Time zone', zone && !entry.allDay && t ? `${String(t.hour).padStart(2, '0')}:${String(t.minute).padStart(2, '0')} in ${zone}${entry.repeats && c === entry.c ? ' (first time)' : ''}` : ''], ['Repeats', rules.length ? rules : get('x-old-rule') ? 'Yes (how often is not shown)' : c.hasProperty('rdate') ? 'On chosen dates' : ''],
    ['Where', get('location')], ['Status', get('status').toLowerCase().replace(/^\w/, x => x.toUpperCase()).replace('Needs-action', 'Not started').replace('In-process', 'In progress')], ['Done', get('percent-complete') && get('percent-complete') + '%'], ['Priority', +get('priority') ? get('priority') : ''],
    ['Organizer', c.getAllProperties('organizer').map(person)], ['People', c.getAllProperties('attendee').map(person)], ['Categories', c.getAllProperties('categories').flatMap(p => p.getValues()).join(', ')], ['Link', /^https?:/i.test(url) ? webLink(url, url) : url], ['Reminder', [...new Set(c.getAllSubcomponents('valarm').map(alarm).filter(Boolean))]],
    ['Attached', c.getAllProperties('attach').map(p => { const v = String(p.getFirstValue()); return /^https?:/i.test(v) ? webLink(p.getParameter('filename') || v, v) : p.getParameter('filename') || p.getParameter('fmttype') || 'File'; })], ['Times', dates],
  ])];
  if (get('description')) box.push(linkedText(/<(br|p|div|a|b|html)\b/i.test(get('description')) ? pageText(get('description')) : get('description')));
  return box;
}
function pageText(html) {
  const doc = new DOMParser().parseFromString(html.replace(/\n/g, '<br>').replace(/<br\s*\/?>/gi, '\n').replace(/<\/(p|div|li|tr|h\d)>/gi, '\n$&'), 'text/html');
  doc.querySelectorAll('script, style').forEach(e => e.remove());
  return doc.body.textContent.replace(/\n{3,}/g, '\n\n').trim();
}
async function openCalendar(path, me, current) {
  const [text, tools] = await Promise.all([pimText(path), loadMail()]), type = typeKey(path).toUpperCase();
  let calendar;
  try { calendar = readCalendar(text, tools); } catch { throw new Error(`This ${type} file is damaged or incomplete.`); }
  if (!current()) return;
  const { entries, name, cut } = calendar;
  if (!entries.length) throw new Error(`This ${type} file has no events in it.`);
  const week = (() => { try { const l = new Intl.Locale(navigator.language), i = l.getWeekInfo?.() || l.weekInfo; return i.firstDay % 7; } catch { return 1; } })(), today = dayStart(new Date());
  let month, selected = 0, slot = null, wanted = null, box;
  const month1 = (d) => new Date(d.getFullYear(), d.getMonth(), 1);
  const draw = () => {
    const first = addDays(month, -((month.getDay() - week + 7) % 7)), rows = Math.ceil((Math.round((month1(new Date(month.getFullYear(), month.getMonth() + 1, 1)) - first) / 864e5)) / 7), last = addDays(first, rows * 7), days = new Map();
    entries.forEach((entry, index) => {
      for (const s of entry.times(first, last)) {
        const end = s.to > s.from ? new Date(+s.to - 1) : s.from;
        for (let d = dayStart(s.from < first ? first : s.from); d <= end && d < last; d = addDays(d, 1)) (days.get(dayKey(d)) || days.set(dayKey(d), []).get(dayKey(d))).push({ s, entry, index, starts: dayKey(d) === dayKey(s.from) });
      }
    });
    const bar = el('div', 'cal-bar'), grid = el('div', 'cal-grid');
    const button = (label, title, run) => { const b = el('button', '', label); b.title = title; b.setAttribute('aria-label', title); b.onclick = run; return b; };
    const go = (n) => { month = new Date(month.getFullYear(), month.getMonth() + n, 1); draw(); };
    const title = el('b', '', month.toLocaleDateString(undefined, { month: 'long', year: 'numeric' }));
    title.setAttribute('aria-live', 'polite');
    bar.append(button('◀', 'Month before', () => go(-1)), button('▶', 'Next month', () => go(1)), button('Today', 'This month', () => { month = month1(today); draw(); }), title);
    for (let i = 0; i < 7; i++) grid.append(el('div', 'cal-name', new Date(2023, 0, 1 + (week + i) % 7).toLocaleDateString(undefined, { weekday: 'short' })));
    for (let i = 0; i < rows * 7; i++) {
      const d = addDays(first, i), cell = el('div', 'cal-day'), list = (days.get(dayKey(d)) || []).sort((a, b) => b.s.allDay - a.s.allDay || a.s.from - b.s.from);
      cell.classList.toggle('other', d.getMonth() !== month.getMonth());
      cell.classList.toggle('today', +d === +today);
      cell.append(el('span', '', d.getDate()));
      for (const { s, entry, index, starts } of list.slice(0, 4)) {
        const title = String(s.item.getFirstPropertyValue('summary') || entry.title || '(No title)'), b = el('button', '', (s.allDay || !starts ? '' : clock(s.from) + ' ') + title);
        b.title = title;
        b.classList.toggle('active', slot && entry === entries[selected] && +s.from === +slot.from);
        b.classList.toggle('off', /cancelled/i.test(String(s.item.getFirstPropertyValue('status'))));
        b.onclick = () => { wanted = s; view.choose(index); };
        cell.append(b);
      }
      if (list.length > 4) { const more = el('small', '', `${list.length - 4} more`); more.title = list.slice(4).map(x => String(x.s.item.getFirstPropertyValue('summary') || '')).join('\n'); cell.append(more); }
      grid.append(cell);
    }
    box.replaceChildren(...(cut ? [el('div', 'incomplete-warning', 'This file is incomplete: its end is missing. Only what is left of it is shown.')] : []), ...entryDetails(entries[selected], slot), bar, grid);
  };
  const view = pimLayout(entries, {
    label: e => [e.title || '(No title)', e.kind === 'Event' ? (e.repeats ? 'Repeats' : e.start && !e.allDay ? clock(e.start) : '') : e.kind, shortDate(e.start)], match: e => [e.title, e.kind, shortDate(e.start), e.c.getFirstPropertyValue('location'), e.c.getFirstPropertyValue('description')].join(' '),
    show: (i, main) => {
      box = main;
      if (wanted) { slot = wanted; wanted = null; } else {
        // Of what repeats, the next time; else the first.
        const e = entries[i], after = (from) => e.times(from, addDays(from, 800))[0];
        slot = !e.start ? null : (e.repeats && after(today) || after(dayStart(e.start))) ?? null;
        month = month1(slot?.from || e.start || today);
      }
      selected = i;
      setPosition(path, { item: i });
      draw();
    },
  });
  viewerWrap.replaceChildren(view);
  me.note = [name, `${entries.length.toLocaleString()} ${entries.length === 1 ? 'entry' : 'entries'}`].filter(Boolean).join(', ');
  // What comes next.
  const next = entries.findIndex(e => e.kind === 'Event' && !e.repeats && e.start >= today);
  view.choose(Math.min(entries.length - 1, getPosition(path)?.item ?? Math.max(0, next)));
}
