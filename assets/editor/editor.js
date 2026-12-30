// CopyThat note editor: a small rich-text editor on a contenteditable
// element. No libraries; everything it needs is here.
//
// The app gives us `window.CT_INIT` (note, translated strings, theme) and
// receives messages through `window.ipc.postMessage(json)`:
//   {t:"ready"} | {t:"save", title, text, html, last} | {t:"image", req, data}
//   {t:"open", url} | {t:"close"} | {t:"painted"}
// and calls back `CT.saved(ok)`, `CT.imageStored(req, url, error)`,
// `CT.flush(last)`, `CT.setLook(vars)` and `CT.setGlass(pane)`.
(() => {
  'use strict';

  const INIT = window.CT_INIT || {
    note: { id: '', title: '', text: '', html: '', isNew: true },
    strings: {}, look: {}, mac: false, maxImageMb: 20,
  };
  const S = (key, ...args) => {
    let s = INIT.strings[key] || key;
    args.forEach((v, i) => { s = s.split('{' + i + '}').join(String(v)); });
    return s;
  };
  const MAC = !!INIT.mac;
  const MOD = MAC ? '⌘' : 'Ctrl+';
  const SHIFT = MAC ? '⇧' : 'Shift+';
  const ALT = MAC ? '⌥' : 'Alt+';
  const post = (msg) => {
    try { window.ipc.postMessage(JSON.stringify(msg)); } catch (e) { console.error(e); }
  };

  const $ = (id) => document.getElementById(id);
  const editor = $('editor');
  const titleEl = $('title');
  const toolbar = $('toolbar');
  const tablebar = $('tablebar');
  const pop = $('popover');
  const toast = $('toast');
  const fileInput = $('file');
  const savedEl = $('saved');
  const wordsEl = $('words');
  const hintEl = $('hint');

  // ------------------------------------------------------------- look

  function setLook(vars) {
    const style = document.documentElement.style;
    for (const [k, v] of Object.entries(vars || {})) {
      if (k === 'color-scheme') style.colorScheme = v;
      else style.setProperty(k, v);
    }
  }

  // What is behind the window, already blurred and tinted: a small picture
  // the browser stretches (and so smooths) over the page. null: solid.
  let glass = null;
  function setGlass(pane) {
    if (!pane) {
      if (glass) glass.remove();
      glass = null;
    } else {
      if (!glass) {
        glass = document.createElement('canvas');
        glass.id = 'glass';
        document.body.prepend(glass);
      }
      if (glass.width !== pane.w || glass.height !== pane.h) {
        glass.width = pane.w;
        glass.height = pane.h;
      }
      const rgb = atob(pane.rgb);
      const ctx = glass.getContext('2d');
      const img = ctx.createImageData(pane.w, pane.h);
      for (let i = 0, o = 0; i < rgb.length; o += 4) {
        img.data[o] = rgb.charCodeAt(i++);
        img.data[o + 1] = rgb.charCodeAt(i++);
        img.data[o + 2] = rgb.charCodeAt(i++);
        img.data[o + 3] = 255;
      }
      ctx.putImageData(img, 0, 0);
    }
    post({ t: 'painted' });
  }

  // -------------------------------------------------------- sanitizing

  // Everything that enters the editor (stored notes, pastes) goes through
  // here: only these tags and attributes survive. No scripts, no styles, no
  // event handlers, no remote images.
  const ALLOWED = {
    P: [], BR: [], DIV: [], SPAN: [], B: [], STRONG: [], I: [], EM: [], U: [],
    S: [], STRIKE: [], DEL: [], SUB: [], SUP: [], CODE: [], PRE: [],
    BLOCKQUOTE: [], H1: [], H2: [], H3: [], UL: ['data-type'], OL: [],
    LI: ['data-checked'], A: ['href'], TABLE: [], THEAD: [], TBODY: [],
    TR: [], TH: ['colspan', 'rowspan'], TD: ['colspan', 'rowspan'], HR: [], IMG: [],
  };
  const DROP = new Set(['SCRIPT', 'STYLE', 'TEMPLATE', 'IFRAME', 'OBJECT', 'EMBED',
    'HEAD', 'TITLE', 'META', 'LINK', 'SVG', 'MATH', 'NOSCRIPT', 'CANVAS', 'VIDEO',
    'AUDIO', 'BUTTON', 'INPUT', 'SELECT', 'TEXTAREA', 'FORM']);
  const AS_DIV = new Set(['SECTION', 'ARTICLE', 'HEADER', 'FOOTER', 'MAIN', 'NAV',
    'ASIDE', 'FIGURE', 'FIGCAPTION', 'CENTER', 'ADDRESS', 'DETAILS', 'SUMMARY', 'DL', 'DT', 'DD']);
  const SAFE_HREF = /^(https?:|mailto:)/i;

  function sanitize(html, uploads) {
    const doc = new DOMParser().parseFromString(String(html || ''), 'text/html');
    const out = document.createDocumentFragment();
    cleanInto(doc.body, out, uploads);
    return out;
  }

  function cleanInto(src, out, uploads) {
    for (const node of Array.from(src.childNodes)) {
      if (node.nodeType === Node.TEXT_NODE) {
        out.appendChild(document.createTextNode(node.nodeValue));
        continue;
      }
      if (node.nodeType !== Node.ELEMENT_NODE) continue;
      let tag = node.tagName.toUpperCase();
      if (DROP.has(tag)) continue;
      if (/^H[4-6]$/.test(tag)) tag = 'H3';
      if (AS_DIV.has(tag)) tag = 'DIV';
      if (tag === 'IMG') {
        const img = cleanImage(node, uploads);
        if (img) out.appendChild(img);
        continue;
      }
      const attrs = ALLOWED[tag];
      if (!attrs) { cleanInto(node, out, uploads); continue; }
      const el = document.createElement(tag);
      for (const a of attrs) {
        const v = node.getAttribute(a);
        if (v == null) continue;
        if (a === 'href' && !SAFE_HREF.test(v.trim())) continue;
        el.setAttribute(a, v);
      }
      cleanInto(node, el, uploads);
      out.appendChild(el);
    }
  }

  function cleanImage(node, uploads) {
    const src = (node.getAttribute('src') || '').trim();
    if (src.startsWith('note-images/') && /^note-images\/[0-9a-f]{64}\.(png|jpg|gif|webp)$/.test(src)) {
      const img = document.createElement('img');
      img.setAttribute('src', src);
      return img;
    }
    // Pasted pictures arrive as data: URLs; they become note image files.
    if (uploads && /^data:image\/(png|jpeg|gif|webp);base64,/i.test(src)) {
      return pendingImage(src);
    }
    return null; // remote or unknown images are never loaded
  }

  // ----------------------------------------------------------- loading

  function loadNote(note) {
    titleEl.value = note.title || '';
    let frag;
    if (note.html && note.html.trim()) {
      frag = sanitize(note.html, false);
    } else {
      frag = document.createDocumentFragment();
      for (const line of String(note.text || '').split(/\r?\n/)) {
        const p = document.createElement('p');
        if (line) p.textContent = line; else p.appendChild(document.createElement('br'));
        frag.appendChild(p);
      }
    }
    editor.replaceChildren(frag);
    ensureBlock();
    lastSent = JSON.stringify(snapshot());
  }

  function ensureBlock() {
    if (!editor.firstChild || (editor.childNodes.length === 1 && editor.firstChild.nodeName === 'BR')) {
      editor.innerHTML = '<p><br></p>';
    }
    // Never end on a table, code block, quote or line: there would be no
    // way to put the caret below it.
    const last = editor.lastElementChild;
    if (last && ['TABLE', 'PRE', 'BLOCKQUOTE', 'HR'].includes(last.tagName)) {
      const p = document.createElement('p');
      p.appendChild(document.createElement('br'));
      editor.appendChild(p);
    }
    const empty = editor.innerText.trim() === '' && !editor.querySelector('img,table,hr,li');
    editor.classList.toggle('empty', empty);
  }

  // ------------------------------------------------------------ saving

  let saveTimer = 0;
  let lastSent = '';

  function snapshot() {
    const clone = editor.cloneNode(true);
    clone.querySelectorAll('img').forEach((img) => {
      const src = img.getAttribute('src') || '';
      if (img.hasAttribute('data-req') || !src.startsWith('note-images/')) img.remove();
      else img.removeAttribute('class');
    });
    clone.querySelectorAll('.cur').forEach((el) => el.classList.remove('cur'));
    clone.querySelectorAll('[class=""]').forEach((el) => el.removeAttribute('class'));
    const text = plainText();
    let html = clone.innerHTML;
    if (!text.trim() && !clone.querySelector('img,table,hr')) html = '';
    return { title: titleEl.value.trim(), text, html };
  }

  // Plain text for search, the popup list and plain-text copies.
  function plainText() {
    const lines = [];
    const walk = (el) => {
      for (const n of el.childNodes) {
        if (n.nodeType === Node.ELEMENT_NODE && n.matches('ul[data-type="checklist"] > li')) {
          const mark = n.getAttribute('data-checked') === 'true' ? '☑ ' : '☐ ';
          lines.push(mark + n.innerText.replace(/\n+/g, ' ').trim());
        } else if (n.nodeType === Node.ELEMENT_NODE && n.matches('ul[data-type="checklist"]')) {
          walk(n);
        } else if (n.nodeType === Node.ELEMENT_NODE && n.tagName === 'TABLE') {
          for (const tr of n.querySelectorAll('tr')) {
            lines.push(Array.from(tr.cells).map((c) => c.innerText.replace(/\s+/g, ' ').trim()).join('\t'));
          }
        } else if (n.nodeType === Node.ELEMENT_NODE) {
          lines.push(n.innerText.replace(/\n$/, ''));
        } else if (n.nodeType === Node.TEXT_NODE && n.nodeValue.trim()) {
          lines.push(n.nodeValue);
        }
      }
    };
    walk(editor);
    return lines.join('\n').replace(/ /g, ' ').replace(/\n{3,}/g, '\n\n').trim();
  }

  function changed() {
    ensureBlock();
    updateWords();
    savedEl.classList.remove('err');
    savedEl.textContent = S('Saving…');
    clearTimeout(saveTimer);
    saveTimer = setTimeout(() => flush(false), 700);
  }

  function flush(last) {
    clearTimeout(saveTimer);
    const snap = snapshot();
    const json = JSON.stringify(snap);
    if (json === lastSent && !last) {
      savedEl.textContent = S('Saved');
      return;
    }
    lastSent = json;
    post({ t: 'save', ...snap, last: !!last });
  }

  function saved(ok) {
    savedEl.classList.toggle('err', !ok);
    savedEl.textContent = ok ? S('Saved') : '⚠';
  }

  function updateWords() {
    const words = plainText().split(/\s+/).filter((w) => /[\p{L}\p{N}]/u.test(w)).length;
    wordsEl.textContent = S('{0} words', words);
  }

  // ---------------------------------------------------------- selection

  let savedRange = null;

  function rememberSelection() {
    const sel = window.getSelection();
    if (sel.rangeCount && editor.contains(sel.anchorNode)) savedRange = sel.getRangeAt(0).cloneRange();
  }

  function restoreSelection() {
    editor.focus({ preventScroll: true });
    if (savedRange) {
      const sel = window.getSelection();
      sel.removeAllRanges();
      sel.addRange(savedRange);
    }
  }

  function caretElement() {
    const sel = window.getSelection();
    if (!sel.rangeCount) return null;
    let n = sel.anchorNode;
    if (!n || !editor.contains(n)) return null;
    return n.nodeType === Node.ELEMENT_NODE ? n : n.parentElement;
  }

  function closest(selector) {
    const el = caretElement();
    const hit = el && el.closest(selector);
    return hit && editor.contains(hit) ? hit : null;
  }

  function exec(cmd, value) {
    editor.focus({ preventScroll: true });
    document.execCommand(cmd, false, value);
    changed();
    refreshState();
  }

  function escapeHtml(s) {
    return String(s).replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
  }

  // ------------------------------------------------------------- blocks

  function setBlock(tag) {
    const current = closest('h1,h2,h3,blockquote,pre');
    if (current && current.tagName.toLowerCase() === tag) tag = 'p';
    exec('formatBlock', '<' + tag + '>');
  }

  function toggleInlineCode() {
    const code = closest('code');
    if (code && !code.closest('pre')) {
      const text = document.createTextNode(code.textContent);
      code.replaceWith(text);
      const r = document.createRange();
      r.selectNodeContents(text);
      const sel = window.getSelection();
      sel.removeAllRanges();
      sel.addRange(r);
      changed();
      refreshState();
      return;
    }
    const sel = window.getSelection();
    const text = sel.toString();
    exec('insertHTML', '<code>' + (text ? escapeHtml(text) : '​') + '</code>​');
  }

  function toggleChecklist() {
    const list = closest('ul[data-type="checklist"]');
    if (list) {
      exec('insertUnorderedList');
      return;
    }
    if (!closest('ul')) exec('insertUnorderedList');
    const ul = closest('ul');
    if (ul) {
      ul.setAttribute('data-type', 'checklist');
      changed();
      refreshState();
    }
  }

  function toggleList(kind) {
    const check = closest('ul[data-type="checklist"]');
    if (check && kind === 'ul') {
      check.removeAttribute('data-type');
      changed();
      refreshState();
      return;
    }
    exec(kind === 'ul' ? 'insertUnorderedList' : 'insertOrderedList');
  }

  // -------------------------------------------------------------- links

  function normaliseUrl(raw) {
    const url = raw.trim();
    if (!url) return '';
    if (SAFE_HREF.test(url)) return url;
    if (/^[^\s@/]+@[^\s@/]+\.[^\s@/]+$/.test(url)) return 'mailto:' + url;
    if (/^[a-z][a-z0-9+.-]*:/i.test(url)) return ''; // javascript:, file:, ...
    return 'https://' + url;
  }

  function linkPopover() {
    rememberSelection();
    const a = closest('a');
    const anchor = a || caretElement() || editor;
    const box = document.createElement('div');
    box.innerHTML =
      '<label for="link-url"></label><input id="link-url" type="text" spellcheck="false">' +
      '<div class="row"></div>';
    box.querySelector('label').textContent = S('Link address');
    const input = box.querySelector('input');
    input.value = a ? a.getAttribute('href') : '';
    input.placeholder = 'https://';
    const row = box.querySelector('.row');
    if (a) row.appendChild(button(S('Remove link'), 'btn danger', () => {
      closePopover();
      restoreSelection();
      const r = document.createRange();
      r.selectNodeContents(a);
      const sel = window.getSelection();
      sel.removeAllRanges();
      sel.addRange(r);
      exec('unlink');
    }));
    row.appendChild(button(S('Cancel'), 'btn', () => { closePopover(); restoreSelection(); }));
    const apply = () => {
      const url = normaliseUrl(input.value);
      closePopover();
      restoreSelection();
      if (!url) return;
      if (a) {
        a.setAttribute('href', url);
        changed();
      } else if (window.getSelection().isCollapsed) {
        exec('insertHTML', '<a href="' + escapeHtml(url) + '">' + escapeHtml(input.value.trim()) + '</a> ');
      } else {
        exec('createLink', url);
      }
    };
    row.appendChild(button(S('Apply'), 'btn primary', apply));
    input.addEventListener('keydown', (e) => {
      if (e.key === 'Enter') { e.preventDefault(); apply(); }
    });
    openPopover(box, anchor);
    input.focus();
    input.select();
  }

  // ------------------------------------------------------------- tables

  function tablePopover(anchor) {
    rememberSelection();
    const box = document.createElement('div');
    const grid = document.createElement('div');
    grid.className = 'grid';
    const label = document.createElement('div');
    label.className = 'grid-label';
    const N = 8;
    let cols = 3, rows = 3;
    const paint = () => {
      Array.from(grid.children).forEach((c, i) => {
        c.classList.toggle('on', i % N < cols && Math.floor(i / N) < rows);
      });
      label.textContent = S('Table {0} × {1}', cols, rows);
    };
    for (let i = 0; i < N * N; i++) {
      const cell = document.createElement('div');
      cell.addEventListener('mouseenter', () => { cols = (i % N) + 1; rows = Math.floor(i / N) + 1; paint(); });
      cell.addEventListener('mousedown', (e) => e.preventDefault());
      cell.addEventListener('click', () => { closePopover(); insertTable(cols, rows); });
      grid.appendChild(cell);
    }
    box.append(grid, label);
    paint();
    openPopover(box, anchor);
  }

  function insertTable(cols, rows) {
    restoreSelection();
    let html = '<table><tbody>';
    for (let r = 0; r < rows; r++) {
      html += '<tr>';
      for (let c = 0; c < cols; c++) html += r === 0 ? '<th><br></th>' : '<td><br></td>';
      html += '</tr>';
    }
    html += '</tbody></table><p><br></p>';
    exec('insertHTML', html);
  }

  function currentCell() { return closest('td,th'); }

  function placeCaret(el, atEnd) {
    const r = document.createRange();
    r.selectNodeContents(el);
    r.collapse(!atEnd);
    const sel = window.getSelection();
    sel.removeAllRanges();
    sel.addRange(r);
  }

  function newCell(like) {
    const c = document.createElement(like && like.tagName === 'TH' ? 'th' : 'td');
    c.appendChild(document.createElement('br'));
    return c;
  }

  const tableOps = {
    rowAbove: (cell) => addRow(cell, false),
    rowBelow: (cell) => addRow(cell, true),
    colLeft: (cell) => addCol(cell, false),
    colRight: (cell) => addCol(cell, true),
    delRow: (cell) => {
      const tr = cell.parentElement;
      const table = tr.closest('table');
      const next = tr.nextElementSibling || tr.previousElementSibling;
      if (table.rows.length <= 1) return delTable(cell);
      const idx = cell.cellIndex;
      tr.remove();
      if (next) placeCaret(next.cells[Math.min(idx, next.cells.length - 1)], false);
    },
    delCol: (cell) => {
      const table = cell.closest('table');
      const idx = cell.cellIndex;
      if (cell.parentElement.cells.length <= 1) return delTable(cell);
      for (const tr of Array.from(table.rows)) if (tr.cells[idx]) tr.cells[idx].remove();
      const tr = cell.parentElement;
      placeCaret(tr.cells[Math.min(idx, tr.cells.length - 1)] || table, false);
    },
    delTable: (cell) => delTable(cell),
  };

  function addRow(cell, below) {
    const tr = cell.parentElement;
    const row = document.createElement('tr');
    for (let i = 0; i < tr.cells.length; i++) row.appendChild(newCell(null));
    tr.parentElement.insertBefore(row, below ? tr.nextSibling : tr);
    placeCaret(row.cells[Math.min(cell.cellIndex, row.cells.length - 1)], false);
    return row;
  }

  function addCol(cell, right) {
    const idx = cell.cellIndex + (right ? 1 : 0);
    const table = cell.closest('table');
    for (const tr of Array.from(table.rows)) {
      const like = tr.cells[Math.min(cell.cellIndex, tr.cells.length - 1)];
      tr.insertBefore(newCell(like), tr.cells[idx] || null);
    }
    placeCaret(cell.parentElement.cells[idx], false);
  }

  function delTable(cell) {
    const table = cell.closest('table');
    const p = document.createElement('p');
    p.appendChild(document.createElement('br'));
    table.replaceWith(p);
    placeCaret(p, false);
  }

  function buildTablebar() {
    const ops = [
      ['rowAbove', 'Add row above'], ['rowBelow', 'Add row below'],
      ['colLeft', 'Add column left'], ['colRight', 'Add column right'],
      ['delRow', 'Delete row'], ['delCol', 'Delete column'], ['delTable', 'Delete table'],
    ];
    for (const [op, key] of ops) {
      const b = button(S(key), 'tb' + (op === 'delTable' ? ' danger' : ''), () => {
        const cell = currentCell();
        if (!cell) return;
        tableOps[op](cell);
        changed();
        refreshState();
      });
      b.addEventListener('mousedown', (e) => e.preventDefault());
      tablebar.appendChild(b);
    }
  }

  // Tab moves between cells; Tab in the last cell adds a row.
  function tabInTable(cell, back) {
    const cells = Array.from(cell.closest('table').querySelectorAll('th,td'));
    const i = cells.indexOf(cell);
    if (back) {
      if (i > 0) placeCaret(cells[i - 1], true);
      return;
    }
    if (i < cells.length - 1) {
      placeCaret(cells[i + 1], true);
    } else {
      const row = addRow(cell, true);
      placeCaret(row.cells[0], false);
      changed();
    }
  }

  // ------------------------------------------------------------- images

  let nextReq = 1;

  function pendingImage(dataUrl) {
    const req = nextReq++;
    const img = document.createElement('img');
    img.setAttribute('src', dataUrl);
    img.setAttribute('data-req', String(req));
    post({ t: 'image', req, data: dataUrl.slice(dataUrl.indexOf(',') + 1) });
    return img;
  }

  function insertImageFiles(files) {
    for (const file of files) {
      if (!/^image\/(png|jpeg|gif|webp)$/.test(file.type)) continue;
      if (file.size > INIT.maxImageMb * 1024 * 1024) {
        showToast(S('Image is too large (max {0} MB).', INIT.maxImageMb));
        continue;
      }
      const reader = new FileReader();
      reader.onload = () => {
        const img = pendingImage(String(reader.result));
        restoreSelection();
        const holder = document.createElement('div');
        holder.appendChild(img);
        document.execCommand('insertHTML', false, holder.innerHTML);
        changed();
      };
      reader.readAsDataURL(file);
    }
  }

  function imageStored(req, url, error) {
    const img = editor.querySelector('img[data-req="' + Number(req) + '"]');
    if (!img) return;
    if (url) {
      img.setAttribute('src', url);
      img.removeAttribute('data-req');
    } else {
      img.remove();
      showToast(error || S('Could not add the image: {0}', '?'));
    }
    changed();
  }

  // --------------------------------------------------------------- paste

  editor.addEventListener('paste', (e) => {
    const dt = e.clipboardData;
    if (!dt) return;
    const files = Array.from(dt.files || []).filter((f) => f.type.startsWith('image/'));
    const html = dt.getData('text/html');
    const text = dt.getData('text/plain');
    e.preventDefault();
    rememberSelection();
    if (closest('pre') && text) {
      document.execCommand('insertText', false, text);
    } else if (html && !closest('pre')) {
      const frag = sanitize(html, true);
      const holder = document.createElement('div');
      holder.appendChild(frag);
      const hasText = holder.innerText.trim() !== '' || holder.querySelector('img,table');
      if (!hasText && files.length) {
        holder.querySelectorAll('img[data-req]').forEach((i) => i.remove());
        insertImageFiles(files);
        return;
      }
      document.execCommand('insertHTML', false, holder.innerHTML);
    } else if (files.length) {
      insertImageFiles(files);
      return;
    } else if (text) {
      document.execCommand('insertText', false, text);
    }
    changed();
  });

  editor.addEventListener('drop', (e) => {
    const files = Array.from((e.dataTransfer && e.dataTransfer.files) || []).filter((f) => f.type.startsWith('image/'));
    if (!files.length) return;
    e.preventDefault();
    const range = document.caretRangeFromPoint ? document.caretRangeFromPoint(e.clientX, e.clientY) : null;
    if (range) savedRange = range;
    insertImageFiles(files);
  });

  // ---------------------------------------------------- markdown shortcuts

  // "# " heading, "- " list, "1. " numbered, "[] " checklist, "> " quote,
  // "``` " code block, typed at the start of a paragraph.
  const SHORTCUTS = [
    [/^#$/, () => setBlock('h1')], [/^##$/, () => setBlock('h2')], [/^###$/, () => setBlock('h3')],
    [/^[-*]$/, () => toggleList('ul')], [/^1[.)]$/, () => toggleList('ol')],
    [/^\[ ?\]$/, () => toggleChecklist()], [/^>$/, () => setBlock('blockquote')],
    [/^```$/, () => setBlock('pre')],
  ];

  function markdownShortcut() {
    const sel = window.getSelection();
    if (!sel.isCollapsed || !sel.rangeCount) return false;
    const block = closest('p,div');
    if (!block || block === editor || closest('li,td,th,pre')) return false;
    const r = document.createRange();
    r.setStart(block, 0);
    r.setEnd(sel.anchorNode, sel.anchorOffset);
    const typed = r.toString();
    const hit = SHORTCUTS.find(([re]) => re.test(typed));
    if (!hit) return false;
    sel.removeAllRanges();
    sel.addRange(r);
    document.execCommand('delete');
    hit[1]();
    return true;
  }

  // ------------------------------------------------------------ toolbar

  const ICONS = {
    undo: '<path d="M9 14 4 9l5-5"/><path d="M4 9h11a5 5 0 0 1 0 10h-3"/>',
    redo: '<path d="m15 14 5-5-5-5"/><path d="M20 9H9a5 5 0 0 0 0 10h3"/>',
    bold: '<path d="M7 5h6a3.5 3.5 0 0 1 0 7H7zM7 12h7a3.5 3.5 0 0 1 0 7H7z"/>',
    italic: '<path d="M19 4h-9M14 20H5M15 4 9 20"/>',
    underline: '<path d="M6 4v6a6 6 0 0 0 12 0V4M4 20h16"/>',
    strike: '<path d="M4 12h16"/><path d="M16.5 7A4 4 0 0 0 13 5h-2a3.5 3.5 0 0 0-2.4 6"/><path d="M8 17a4 4 0 0 0 3.5 2h1.5a3.5 3.5 0 0 0 2.5-6"/>',
    code: '<path d="m16 18 6-6-6-6M8 6l-6 6 6 6"/>',
    ul: '<path d="M9 6h11M9 12h11M9 18h11"/><circle cx="4.5" cy="6" r="1"/><circle cx="4.5" cy="12" r="1"/><circle cx="4.5" cy="18" r="1"/>',
    ol: '<path d="M10 6h10M10 12h10M10 18h10M4 4h1.5v4M3.5 8h3M3.5 14.5a1.5 1.5 0 0 1 3 0c0 1.2-3 2-3 3.5h3"/>',
    check: '<rect x="3" y="4" width="6" height="6" rx="1.5"/><path d="m4.6 7 1.2 1.2 1.8-2.2M13 7h8"/><rect x="3" y="14" width="6" height="6" rx="1.5"/><path d="M13 17h8"/>',
    link: '<path d="M10 13a5 5 0 0 0 7.5.5l3-3a5 5 0 0 0-7-7L12 5"/><path d="M14 11a5 5 0 0 0-7.5-.5l-3 3a5 5 0 0 0 7 7L12 19"/>',
    image: '<rect x="3" y="3" width="18" height="18" rx="2.5"/><circle cx="9" cy="9" r="2"/><path d="m21 15-5-5L5 21"/>',
    table: '<rect x="3" y="3" width="18" height="18" rx="2.5"/><path d="M3 9h18M3 15h18M9 3v18M15 3v18"/>',
    hr: '<path d="M3 12h18M7 6h10M7 18h10" />',
    clear: '<path d="M4 7V5h14v2M9 19h5M11 5 8.5 15"/><path d="m15 14 5 5M20 14l-5 5"/>',
  };

  function svg(name) {
    return '<svg viewBox="0 0 24 24" aria-hidden="true">' + ICONS[name] + '</svg>';
  }

  function button(label, cls, onClick) {
    const b = document.createElement('button');
    b.type = 'button';
    b.className = cls;
    b.textContent = label;
    b.addEventListener('click', onClick);
    return b;
  }

  const stateButtons = [];

  function tool(icon, label, shortcut, action, isOn) {
    const b = document.createElement('button');
    b.type = 'button';
    b.className = 'tb';
    b.innerHTML = svg(icon);
    const tip = shortcut ? label + ' (' + shortcut + ')' : label;
    b.title = tip;
    b.setAttribute('aria-label', label);
    b.addEventListener('mousedown', (e) => e.preventDefault()); // keep the selection
    b.addEventListener('click', () => action(b));
    if (isOn) stateButtons.push([b, isOn]);
    toolbar.appendChild(b);
    return b;
  }

  function sep() {
    const s = document.createElement('span');
    s.className = 'sep';
    toolbar.appendChild(s);
  }

  let blockSelect;

  function buildToolbar() {
    tool('undo', S('Undo'), MOD + 'Z', () => exec('undo'));
    tool('redo', S('Redo'), MAC ? '⇧⌘Z' : 'Ctrl+Y', () => exec('redo'));
    sep();
    blockSelect = document.createElement('select');
    blockSelect.className = 'tb';
    blockSelect.title = S('Text style');
    blockSelect.setAttribute('aria-label', S('Text style'));
    for (const [v, key] of [['p', 'Paragraph'], ['h1', 'Heading 1'], ['h2', 'Heading 2'],
      ['h3', 'Heading 3'], ['blockquote', 'Quote'], ['pre', 'Code block']]) {
      const o = document.createElement('option');
      o.value = v;
      o.textContent = S(key);
      blockSelect.appendChild(o);
    }
    blockSelect.addEventListener('mousedown', rememberSelection);
    blockSelect.addEventListener('change', () => {
      restoreSelection();
      exec('formatBlock', '<' + blockSelect.value + '>');
    });
    toolbar.appendChild(blockSelect);
    sep();
    const state = (cmd) => () => { try { return document.queryCommandState(cmd); } catch (e) { return false; } };
    tool('bold', S('Bold'), MOD + 'B', () => exec('bold'), state('bold'));
    tool('italic', S('Italic'), MOD + 'I', () => exec('italic'), state('italic'));
    tool('underline', S('Underline'), MOD + 'U', () => exec('underline'), state('underline'));
    tool('strike', S('Strikethrough'), MOD + SHIFT + 'X', () => exec('strikeThrough'), state('strikeThrough'));
    tool('code', S('Inline code'), MOD + 'E', toggleInlineCode, () => !!closest('code') && !closest('pre'));
    sep();
    tool('ul', S('Bulleted list'), MOD + SHIFT + '8', () => toggleList('ul'),
      () => !!closest('ul') && !closest('ul[data-type="checklist"]'));
    tool('ol', S('Numbered list'), MOD + SHIFT + '7', () => toggleList('ol'), () => !!closest('ol'));
    tool('check', S('Checklist'), MOD + SHIFT + '9', toggleChecklist, () => !!closest('ul[data-type="checklist"]'));
    sep();
    tool('link', S('Link'), MOD + 'K', linkPopover, () => !!closest('a'));
    tool('image', S('Insert image'), '', () => { rememberSelection(); fileInput.click(); });
    tool('table', S('Insert table'), '', (b) => tablePopover(b), () => !!closest('table'));
    tool('hr', S('Horizontal line'), '', () => exec('insertHorizontalRule'));
    sep();
    tool('clear', S('Clear formatting'), MOD + '\\', () => {
      exec('removeFormat');
      if (closest('h1,h2,h3,blockquote,pre')) exec('formatBlock', '<p>');
    });
  }

  let currentCellEl = null;

  function refreshState() {
    for (const [b, isOn] of stateButtons) b.classList.toggle('on', !!isOn());
    const block = closest('h1,h2,h3,blockquote,pre');
    if (blockSelect) blockSelect.value = block ? block.tagName.toLowerCase() : 'p';
    const cell = currentCell();
    tablebar.hidden = !cell;
    if (currentCellEl && currentCellEl !== cell) currentCellEl.classList.remove('cur');
    if (cell) cell.classList.add('cur');
    currentCellEl = cell;
    const a = closest('a');
    hintEl.textContent = a ? a.getAttribute('href') + ' · ' + S('Ctrl+click to open the link').replace('Ctrl+', MOD) : '';
  }

  // ----------------------------------------------------------- popovers

  function openPopover(content, anchor) {
    pop.replaceChildren(content);
    pop.hidden = false;
    const r = (anchor && anchor.getBoundingClientRect) ? anchor.getBoundingClientRect() : { left: 20, bottom: 60 };
    const w = pop.offsetWidth;
    pop.style.left = Math.max(8, Math.min(r.left, window.innerWidth - w - 8)) + 'px';
    pop.style.top = Math.min(r.bottom + 6, window.innerHeight - pop.offsetHeight - 8) + 'px';
  }

  function closePopover() {
    pop.hidden = true;
    pop.replaceChildren();
  }

  document.addEventListener('mousedown', (e) => {
    if (!pop.hidden && !pop.contains(e.target)) closePopover();
  });

  let toastTimer = 0;
  function showToast(text) {
    toast.textContent = text;
    toast.hidden = false;
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => { toast.hidden = true; }, 4000);
  }

  // ------------------------------------------------------------ events

  editor.addEventListener('input', changed);
  titleEl.addEventListener('input', changed);
  titleEl.addEventListener('keydown', (e) => {
    if (e.key === 'Enter' || e.key === 'ArrowDown') {
      e.preventDefault();
      editor.focus();
      placeCaret(editor.firstElementChild || editor, false);
    }
  });
  fileInput.addEventListener('change', () => {
    insertImageFiles(Array.from(fileInput.files || []));
    fileInput.value = '';
  });
  document.addEventListener('selectionchange', refreshState);

  editor.addEventListener('click', (e) => {
    // Pick an image (Delete then removes it).
    editor.querySelectorAll('img.picked').forEach((i) => i.classList.remove('picked'));
    if (e.target.tagName === 'IMG') {
      e.target.classList.add('picked');
      const r = document.createRange();
      r.selectNode(e.target);
      const sel = window.getSelection();
      sel.removeAllRanges();
      sel.addRange(r);
    }
    // Checklist box.
    const li = e.target.closest && e.target.closest('ul[data-type="checklist"] > li');
    if (li && e.clientX - li.getBoundingClientRect().left < 24) {
      e.preventDefault();
      li.setAttribute('data-checked', li.getAttribute('data-checked') === 'true' ? 'false' : 'true');
      changed();
    }
    // Ctrl/Cmd+click opens a link in the browser.
    const a = e.target.closest && e.target.closest('a');
    if (a && (MAC ? e.metaKey : e.ctrlKey)) {
      e.preventDefault();
      post({ t: 'open', url: a.getAttribute('href') });
    }
  });

  const mod = (e) => (MAC ? e.metaKey : e.ctrlKey);

  window.addEventListener('keydown', (e) => {
    editor.classList.toggle('mod', mod(e));
    const k = e.key.toLowerCase();
    if (mod(e) && k === 's') { e.preventDefault(); flush(false); return; }
    if (mod(e) && k === 'w') { e.preventDefault(); post({ t: 'close' }); return; }
    if (e.key === 'Escape' && !pop.hidden) { e.preventDefault(); closePopover(); restoreSelection(); return; }
    if (e.target !== editor && !editor.contains(e.target)) return;

    if (mod(e) && !e.shiftKey && !e.altKey && k === 'k') { e.preventDefault(); linkPopover(); return; }
    if (mod(e) && !e.shiftKey && !e.altKey && k === 'e') { e.preventDefault(); toggleInlineCode(); return; }
    if (mod(e) && !e.shiftKey && k === '\\') { e.preventDefault(); exec('removeFormat'); return; }
    if (mod(e) && e.shiftKey && k === 'x') { e.preventDefault(); exec('strikeThrough'); return; }
    if (mod(e) && e.shiftKey && (e.code === 'Digit8')) { e.preventDefault(); toggleList('ul'); return; }
    if (mod(e) && e.shiftKey && (e.code === 'Digit7')) { e.preventDefault(); toggleList('ol'); return; }
    if (mod(e) && e.shiftKey && (e.code === 'Digit9')) { e.preventDefault(); toggleChecklist(); return; }
    if (mod(e) && e.altKey && /^Digit[0-3]$/.test(e.code)) {
      e.preventDefault();
      const n = e.code.slice(-1);
      exec('formatBlock', n === '0' ? '<p>' : '<h' + n + '>');
      return;
    }
    if (mod(e) && !e.shiftKey && k === 'y' && !MAC) { e.preventDefault(); exec('redo'); return; }

    if (e.key === 'Tab') {
      const cell = currentCell();
      if (cell) { e.preventDefault(); tabInTable(cell, e.shiftKey); refreshState(); return; }
      if (closest('li')) { e.preventDefault(); exec(e.shiftKey ? 'outdent' : 'indent'); return; }
      if (closest('pre')) { e.preventDefault(); exec('insertText', '    '); return; }
    }
    if (e.key === ' ' && !mod(e) && markdownShortcut()) { e.preventDefault(); return; }
    if ((e.key === 'Delete' || e.key === 'Backspace')) {
      const picked = editor.querySelector('img.picked');
      if (picked) { e.preventDefault(); picked.remove(); changed(); return; }
    }
    if (e.key === 'Enter' && closest('ul[data-type="checklist"] > li')) {
      // A new checklist item starts unchecked.
      setTimeout(() => {
        const li = closest('ul[data-type="checklist"] > li');
        if (li) li.removeAttribute('data-checked');
      }, 0);
    }
  });
  window.addEventListener('keyup', (e) => editor.classList.toggle('mod', mod(e)));
  window.addEventListener('blur', () => { editor.classList.remove('mod'); flush(false); });

  // ------------------------------------------------------------- start

  window.CT = {
    saved,
    imageStored,
    flush,
    setLook,
    setGlass,
  };

  setLook(INIT.look);
  setGlass(INIT.glass);
  document.documentElement.lang = '';
  titleEl.placeholder = S('Title');
  editor.setAttribute('data-placeholder', S('Start writing…'));
  try { document.execCommand('defaultParagraphSeparator', false, 'p'); } catch (e) { /* older engines */ }
  buildToolbar();
  buildTablebar();
  loadNote(INIT.note);
  updateWords();
  savedEl.textContent = INIT.note.isNew ? '' : S('Saved');
  if (INIT.note.isNew) {
    titleEl.focus();
  } else {
    editor.focus();
    placeCaret(editor.lastElementChild || editor, true);
  }
  refreshState();
  requestAnimationFrame(() => requestAnimationFrame(() => post({ t: 'ready' })));
})();
