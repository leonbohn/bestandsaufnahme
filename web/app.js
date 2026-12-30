// Vanilla JS, no build step. Coordinates in the data are 0..1 relative to the oriented image.
const SURFACES = ['W1', 'W2', 'W3', 'W4', 'D', 'B'];
const PHOTOS = 'F'; // the one unsorted folder of the cellar (`photos_only`)
const tabName = (s) => (s === PHOTOS ? 'Fotos' : s);
const NS = 'http://www.w3.org/2000/svg';
const $ = (s) => document.querySelector(s);
const enc = encodeURIComponent;
const rid = () => Math.random().toString(36).slice(2, 8);

function h(tag, props = {}, ...kids) {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(props)) {
    if (k.startsWith('on')) e.addEventListener(k.slice(2), v);
    else if (k === 'class') e.className = v;
    else if (v !== false && v != null) e.setAttribute(k, v === true ? '' : v);
  }
  e.append(...kids.flat().filter((x) => x != null && x !== false));
  return e;
}
function sv(tag, attrs = {}) {
  const e = document.createElementNS(NS, tag);
  for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, v);
  return e;
}

/* ---------- state ---------- */
let st = null; // open room, null on the list page
let svg = null;
let dim = { w: 1, h: 1 };
let drag = null;
let tool = 'arrow'; // 'arrow' = single crack, 'area' = cracked region (rectangle)

const surf = () => st.room.surfaces[st.surface];
// The room's folders, plus any other that still holds photos so they can be moved away.
const tabs = () => [...SURFACES, PHOTOS].filter((s) => (s === PHOTOS) === !!st.room.photos_only || st.images[s]?.length);
// Keep in sync with `default_missing_text` in src/domain.rs.
const defaultMissing = (key) => ({ D: 'Keine Decke vorhanden', B: 'Kein Boden vorhanden' }[key] ?? 'Keine Wand vorhanden (offene Raumzone)');
const isPoor = (f) => !!surf()?.poor?.includes(f);
const ovs = () => surf()?.overviews ?? [];
const ovCur = () => ovs().find((o) => o.file === st.file);
const isOv = () => !!ovCur();
// Display order of the photos: overviews first (in numbering order), then the rest as wished
// (`order`), then by name. The server uses the same rule to number free details.
const orderRank = (sf, f) => { const i = (sf?.order ?? []).indexOf(f); return i < 0 ? Infinity : i; };
const byOrder = (sf) => (a, b) => (orderRank(sf, a) === orderRank(sf, b) ? (a < b ? -1 : 1) : orderRank(sf, a) < orderRank(sf, b) ? -1 : 1);
const imgs = () => {
  const list = st.images[st.surface] ?? [];
  const sf = surf();
  const ovFiles = (sf?.overviews ?? []).map((o) => o.file);
  const first = ovFiles.map((f) => list.find((i) => i.file === f)).filter(Boolean);
  const rest = list.filter((i) => !ovFiles.includes(i.file)).sort((a, b) => byOrder(sf)(a.file, b.file));
  return [...first, ...rest];
};
const isOvFile = (f) => ovs().some((o) => o.file === f);
const curImg = () => imgs().find((i) => i.file === st.file);
const ensureSurf = () => (st.room.surfaces[st.surface] ??= { overviews: [], details: {}, missing: false, disabled: false, missing_text: '', no_overview: false, poor: [], note: '' });
// Numbers continue across a surface's overviews, in overview order; several photos of one arrow
// get letters (3a, 3b). Same rule as `Surface::detail_label` on the server.
const allArrows = (sf) => (sf?.overviews ?? []).flatMap((o) => o.arrows);
const detailNo = (sf, file) => {
  if (st.surface === PHOTOS) return String(imgs().findIndex((i) => i.file === file) + 1); // every photo counts
  const arrows = allArrows(sf);
  const pointedAt = (f, upto = arrows.length) => arrows.slice(0, upto).some((a) => a.details.includes(f));
  const i = arrows.findIndex((a) => a.details.includes(file));
  if (i >= 0) {
    const own = arrows[i].details.filter((f) => !pointedAt(f, i));
    const k = own.indexOf(file);
    return `${i + 1}${own.length < 2 ? '' : k < 26 ? String.fromCharCode(97 + k) : 'z' + k}`;
  }
  if (sf?.no_overview && sf.details?.[file]) {
    const free = Object.keys(sf.details).filter((f) => !pointedAt(f)).sort(byOrder(sf));
    return String(arrows.length + free.indexOf(file) + 1);
  }
  return null;
};
// A photo nobody links any more and that carries nothing is just an unused photo again.
function pruneDetail(file) {
  const sf = surf(), d = sf.details[file];
  if (d && !sf.no_overview && !d.arrows.length && !d.note && !allArrows(sf).some((a) => a.details.includes(file))) delete sf.details[file];
}
function toggleLink(a, file) {
  const i = a.details.indexOf(file);
  if (i < 0) {
    a.details.push(file);
    ensureSurf().details[file] ??= { arrows: [], note: '' };
  } else {
    a.details.splice(i, 1);
    pruneDetail(file);
  }
  touch();
  renderAll();
}
const linkArrow = () => ovCur()?.arrows.find((a) => a.id === st.link);
function setLink(id) {
  st.link = st.link === id ? null : id;
  if (st.link) st.sel = id;
  renderAll();
}
function removeArrow(id) {
  const l = arrowsW(), i = l.findIndex((a) => a.id === id);
  if (i < 0) return;
  const [a] = l.splice(i, 1);
  a.details?.forEach(pruneDetail);
  st.sel = null;
  touch();
  renderAll();
}
const ovOffset = () => {
  let n = 0;
  for (const o of ovs()) { if (o.file === st.file) break; n += o.arrows.length; }
  return n;
};
const arrows = () => ovCur()?.arrows ?? surf()?.details[st.file]?.arrows ?? [];
function arrowsW() {
  const sf = ensureSurf();
  const o = sf.overviews.find((x) => x.file === st.file);
  if (o) return o.arrows;
  return (sf.details[st.file] ??= { arrows: [], note: '' }).arrows;
}
const numberOf = (i) => (isOv() ? String(ovOffset() + i + 1) : `${detailNo(surf(), st.file) ?? '?'}.${i + 1}`);

/* ---------- saving ---------- */
function setStatus(t, err = false) {
  const el = $('#status');
  if (el) { el.textContent = t; el.className = err ? 'err' : ''; }
}
function touch() {
  if (st.conflict) return;
  st.dirty = true;
  setStatus('ungespeichert');
  clearTimeout(st.timer);
  st.timer = setTimeout(save, 1000);
}
async function save() {
  clearTimeout(st.timer);
  if (st.saving) { st.again = true; return; }
  st.saving = true;
  st.dirty = false;
  setStatus('speichert…');
  try {
    const r = await fetch('/api/rooms/' + enc(st.id), {
      method: 'PUT',
      headers: { 'content-type': 'application/json', 'if-match': String(st.room.revision) },
      body: JSON.stringify(st.room),
    });
    if (r.status === 409) {
      st.conflict = true;
      setStatus('Konflikt – bitte neu laden', true);
      alert('Der Raum wurde zwischenzeitlich anderswo geändert. Es wurde nichts überschrieben. Bitte Seite neu laden.');
      return;
    }
    if (!r.ok) throw new Error(await r.text());
    st.room.revision = (await r.json()).revision;
    setStatus(st.dirty ? 'ungespeichert' : 'gespeichert');
  } catch (e) {
    st.dirty = true;
    setStatus('Fehler: ' + e.message + ' (nächste Änderung versucht es erneut)', true);
  } finally {
    st.saving = false;
    if (st.again && !st.conflict) { st.again = false; save(); }
  }
}
// Wait until all edits are on the server.
async function flush() {
  for (let i = 0; i < 100; i++) {
    if (st.conflict) return false;
    if (!st.dirty && !st.saving && !st.again) return true;
    if (st.saving) await new Promise((r) => setTimeout(r, 100)); else await save();
  }
  return false;
}

// Changes that touch files and annotations happen on the server; afterwards adopt its room.
async function serverChange(url, opts) {
  if (!(await flush())) { alert('Die letzten Änderungen konnten nicht gespeichert werden, deshalb wurde nichts verändert.'); return false; }
  const r = await fetch(url, { ...opts, headers: { ...opts.headers, 'if-match': String(st.room.revision) } });
  if (!r.ok) {
    const t = await r.text();
    if (r.status === 409 && t.startsWith('revision')) {
      st.conflict = true;
      setStatus('Konflikt – bitte neu laden', true);
      alert('Der Raum wurde zwischenzeitlich anderswo geändert. Bitte Seite neu laden.');
    } else alert(r.status === 409 ? 'Dort gibt es schon eine Datei mit diesem Namen.' : 'Fehlgeschlagen: ' + t);
    return false;
  }
  st.room = await r.json();
  st.images = (await (await fetch('/api/rooms/' + enc(st.id))).json()).images;
  return true;
}

addEventListener('beforeunload', (e) => {
  if (st && (st.dirty || st.saving)) e.preventDefault();
});

/* ---------- upload helpers ---------- */
const isImage = (n) => /\.(jpe?g|png)$/i.test(n);

// Flatten a dropped file/folder into [{ f, path }]; path is relative to the drop ("R01/W1/x.jpg").
async function walk(entry, prefix) {
  if (entry.isFile) {
    return [{ f: await new Promise((ok, err) => entry.file(ok, err)), path: prefix + entry.name }];
  }
  const reader = entry.createReader(), out = [];
  for (;;) { // readEntries returns batches until it returns []
    const batch = await new Promise((ok, err) => reader.readEntries(ok, err));
    if (!batch.length) break;
    for (const e of batch) out.push(...(await walk(e, prefix + entry.name + '/')));
  }
  return out;
}
function droppedFiles(dt) {
  // entries must be taken synchronously, the DataTransfer is emptied after the first await
  const entries = [...dt.items].map((i) => i.webkitGetAsEntry?.()).filter(Boolean);
  return Promise.all(entries.map((e) => walk(e, ''))).then((x) => x.flat());
}
function acceptFiles(el, onFiles) {
  el.addEventListener('dragover', (e) => {
    if (e.dataTransfer.types.includes('Files')) { e.preventDefault(); e.stopPropagation(); el.classList.add('drop'); }
  });
  el.addEventListener('dragleave', () => el.classList.remove('drop'));
  el.addEventListener('drop', async (e) => {
    if (!e.dataTransfer.types.includes('Files')) return;
    e.preventDefault(); e.stopPropagation();
    el.classList.remove('drop');
    onFiles(await droppedFiles(e.dataTransfer));
  });
}

// One file -> 'ok' | 'exists' | 'fail'
async function uploadOne(room, rel, file) {
  const fd = new FormData();
  fd.append(rel, file, file.name);
  try {
    const r = await fetch(`/api/rooms/${enc(room)}/upload`, { method: 'POST', body: fd });
    return r.ok ? 'ok' : r.status === 409 ? 'exists' : 'fail';
  } catch { return 'fail'; }
}

async function runUploads(jobs, status, skipped = 0) {
  const n = { ok: 0, exists: 0, fail: 0 };
  let next = 0;
  const worker = async () => {
    while (next < jobs.length) {
      const j = jobs[next++];
      n[await uploadOne(j.room, j.rel, j.f)]++;
      status.textContent = `${n.ok + n.exists + n.fail} / ${jobs.length} …`;
    }
  };
  await Promise.all([worker(), worker(), worker()]);
  status.textContent = `Hochgeladen: ${n.ok}, schon vorhanden: ${n.exists}, Fehler: ${n.fail}` + (skipped ? `, ignoriert: ${skipped}` : '');
}

/* ---------- list page ---------- */
async function showList(msg = '') {
  st = null;
  const app = $('#app');
  app.replaceChildren(h('div', { class: 'page' }, h('p', {}, 'Lade…')));
  const [rooms, issues, exports, config] = await Promise.all([
    fetch('/api/rooms').then((r) => r.json()),
    fetch('/api/validate').then((r) => r.json()),
    fetch('/api/export').then((r) => r.json()),
    fetch('/api/config').then((r) => r.json()),
  ]);
  const status = h('p', { class: 'muted' }, msg);
  const page = h('div', { class: 'page' },
    h('h1', {}, 'Bauwerksdoku'),
    h('p', {}, h('button', { onclick: () => newRoom(rooms) }, '+ Neuer Raum'), ' ',
      h('button', { onclick: () => exportPdf([], status) }, 'Alle Räume als PDF'),
      ' ', h('span', { class: 'muted' }, 'Danach fügst du die Fotos pro Fläche per Drag & Drop hinzu.')),
    axesConfig(config),
    h('p', {}, h('b', {}, 'Einleitung im PDF: '), h('a', { href: '#/intro' }, 'Text und PDF bearbeiten'), ' ', h('span', { class: 'muted' }, 'steht hinter der Titelseite')),
    status,
    todoSection(rooms, issues),
    h('h2', {}, 'Räume'),
    h('table', {},
      h('tr', {}, h('th', {}, 'Raum'), h('th', {}, 'Flächen dokumentiert'), h('th', {}, 'Offen'), h('th', {})),
      rooms.map((r) => {
        const iss = issues[r.id] ?? [];
        return h('tr', {},
          h('td', {}, h('a', { href: '#/r/' + enc(r.id) }, r.id), ' ', h('span', { class: 'muted' }, [r.name, r.floor, r.axes].filter(Boolean).join(' · '))),
          h('td', {}, r.photos != null ? `${r.photos} Fotos` : `${r.surfaces_done} / ${6 - r.surfaces_missing - r.surfaces_disabled}`,
            r.photos == null && (r.surfaces_missing || r.surfaces_disabled) ? h('span', { class: 'muted' }, ` (${[r.surfaces_missing && r.surfaces_missing + ' fehlend', r.surfaces_disabled && r.surfaces_disabled + ' aus'].filter(Boolean).join(', ')})`) : null),
          h('td', {}, iss.length ? h('span', { class: 'bad' }, `${iss.length} offen`) : h('span', { class: 'ok' }, '✓ fertig')),
          h('td', {}, h('button', { onclick: () => exportPdf([r.id], status) }, 'PDF'), ' ', h('button', { onclick: () => renameRoom(r.id) }, 'Umbenennen'), ' ', h('button', { class: 'danger', onclick: () => deleteRoom(r.id) }, 'Löschen')));
      })),
    rooms.length ? null : h('p', { class: 'muted' }, 'Noch keine Räume.'),
    h('h2', {}, 'Bisherige PDF-Exporte'),
    exports.length ? h('table', {},
      h('tr', {}, h('th', {}, 'Erstellt'), h('th', {}, 'Räume'), h('th', {}, 'Größe'), h('th', {})),
      exports.map((x) => h('tr', {},
        h('td', {}, new Date(x.created * 1000).toLocaleString('de-DE')),
        h('td', { title: x.rooms.join(', ') }, x.rooms.length <= 3 ? x.rooms.join(', ') : `${x.rooms.length} Räume`),
        h('td', {}, `${(x.size / 1048576).toFixed(1)} MB`),
        h('td', {}, h('a', { href: `/api/export/${x.id}/file` }, 'Herunterladen'))))) : h('p', { class: 'muted' }, 'Noch keine Exporte.'));
  app.replaceChildren(page);
}

// Text and/or uploaded PDF that open the report; text left, preview right.
async function showIntro() {
  st = null;
  const app = $('#app');
  const intro = await fetch('/api/intro').then((r) => r.json());
  const msg = h('span', { class: 'muted' });
  const paper = h('div', { class: 'paper' });
  const pdfBox = h('div');
  const drawPdf = () => pdfBox.replaceChildren(intro.pages
    ? h('div', {}, h('p', {}, `Hochgeladenes PDF: ${intro.pages} ${intro.pages === 1 ? 'Seite' : 'Seiten'} (nach dem Text) `,
      h('button', { class: 'danger', onclick: async () => { intro.pages = (await (await fetch('/api/intro/pdf', { method: 'DELETE' })).json()).pages; drawPdf(); } }, 'PDF entfernen')),
      h('iframe', { class: 'pdf-prev', src: '/api/intro/pdf?' + Date.now() }))
    : h('p', { class: 'muted' }, 'Kein PDF hochgeladen.'));
  const ta = h('textarea', {
    rows: 24, placeholder: 'Text für die Einleitungsseite (Zeilenumbrüche bleiben erhalten). Leer = keine Textseite.',
    oninput: () => {
      paper.textContent = ta.value;
      msg.textContent = 'ungespeichert';
      clearTimeout(ta.t);
      ta.t = setTimeout(async () => {
        const r = await fetch('/api/intro', { method: 'PUT', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ text: ta.value }) });
        msg.textContent = r.ok ? 'gespeichert' : 'Fehler beim Speichern';
      }, 800);
    },
  }, intro.text);
  paper.textContent = intro.text;
  const pick = h('input', { type: 'file', accept: 'application/pdf', onchange: async () => {
    const f = pick.files[0];
    if (!f) return;
    msg.textContent = 'lädt hoch…';
    const r = await fetch('/api/intro/pdf', { method: 'PUT', body: f });
    pick.value = '';
    if (!r.ok) { msg.textContent = 'Keine lesbare PDF-Datei'; return; }
    intro.pages = (await r.json()).pages;
    msg.textContent = 'gespeichert';
    drawPdf();
  } });
  drawPdf();
  app.replaceChildren(h('div', { class: 'page' },
    h('p', {}, h('a', { href: '#' }, '← Übersicht')),
    h('h1', {}, 'Einleitung im PDF'),
    h('p', { class: 'muted' }, 'Kommt direkt hinter die Titelseite: erst eine Seite mit dem Text, dann die Seiten des hochgeladenen PDFs.'),
    h('div', { class: 'intro-grid' }, h('div', {}, ta, h('p', {}, 'PDF hochladen: ', pick, ' ', msg)), h('div', {}, paper, pdfBox))));
}

// Building-wide: how many axes the plan has. Numbers always start at 1, letters at A.
function axesConfig(cfg) {
  const msg = h('span', { class: 'muted' });
  const nums = h('input', { type: 'number', min: 1, max: 99, value: cfg.numbers, style: 'width: 4.5em', onchange: save });
  const lets = h('select', { onchange: save },
    Array.from({ length: 26 }, (_, i) => h('option', { value: i + 1, selected: i + 1 === cfg.letters }, String.fromCharCode(65 + i))));
  async function save() {
    const r = await fetch('/api/config', { method: 'PUT', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ numbers: +nums.value, letters: +lets.value }) });
    msg.textContent = r.ok ? 'gespeichert' : 'ungültig (1–99 Zahlen, A–Z)';
  }
  return h('p', {}, h('b', {}, 'Gebäudeachsen: '), 'senkrecht 1 bis ', nums, ' · waagerecht A bis ', lets, ' ', msg,
    h('br'), h('span', { class: 'muted' }, 'Aus diesen Achsen wählst du pro Raum die begrenzenden (z. B. 1-2 x A-C).'));
}

// What is still open, per room and surface; every entry links to the place that needs work.
function todoSection(rooms, issues) {
  const open = rooms.filter((r) => issues[r.id]?.length);
  const total = open.reduce((n, r) => n + issues[r.id].length, 0);
  const link = (id, i) => '#/r/' + enc(id) + '/' + enc(i.surface) + (i.file ? '/' + enc(i.file) : '');
  const box = h('details', { class: 'todo', open: localStorage.getItem('bea.todo') !== 'closed' },
    h('summary', {}, h('h2', {}, total ? `Offene Punkte (${total} in ${open.length} ${open.length === 1 ? 'Raum' : 'Räumen'})` : 'Offene Punkte')),
    total ? open.map((r) => {
      const bySurface = {};
      for (const i of issues[r.id]) (bySurface[i.surface] ??= []).push(i);
      return h('details', {},
        h('summary', {}, h('b', {}, r.id), ' ', h('span', { class: 'muted' }, r.name), h('span', { class: 'bad' }, `  ${issues[r.id].length} offen`)),
        Object.entries(bySurface).map(([s, list]) => h('div', { class: 'todo-surface' }, h('b', {}, s),
          h('ul', {}, list.map((i) => h('li', {}, h('a', { href: link(r.id, i) }, i.problem), i.file ? h('span', { class: 'muted' }, ` – ${i.file}`) : null))))));
    }) : h('p', { class: 'ok' }, rooms.length ? 'Alles erledigt.' : 'Noch keine Räume.'));
  box.addEventListener('toggle', () => localStorage.setItem('bea.todo', box.open ? 'open' : 'closed'));
  return box;
}

async function newRoom(rooms) {
  const num = Math.max(0, ...rooms.map((r) => +(/^R(\d+)_/.exec(r.id)?.[1] ?? 0))) + 1;
  const id = prompt('Raum-ID (die Nummer vorne bestimmt die Reihenfolge), z. B. R03_Küche', `R${String(num).padStart(2, '0')}_`)?.trim();
  if (!id) return;
  const r = await fetch('/api/rooms', { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ id }) });
  if (r.ok) location.hash = '#/r/' + enc(id);
  else alert(r.status === 409 ? 'Diesen Raum gibt es schon.' : 'Ungültiger Name: ' + (await r.text()));
}

async function exportPdf(rooms, out) {
  out.textContent = 'PDF wird erstellt …';
  try {
    const r = await fetch('/api/export', { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ rooms }) });
    if (!r.ok) { out.textContent = 'Export fehlgeschlagen: ' + (await r.text()); return; }
    const { job } = await r.json();
    for (;;) {
      await new Promise((ok) => setTimeout(ok, 1500));
      const j = await (await fetch('/api/export/' + job)).json();
      if (j.state === 'done') { out.textContent = 'PDF fertig.'; location.href = `/api/export/${job}/file`; return; }
      if (j.state === 'failed') { out.textContent = 'Export fehlgeschlagen: ' + j.error; return; }
    }
  } catch (e) { out.textContent = 'Export fehlgeschlagen: ' + e.message; }
}

async function renameRoom(id) {
  const to = prompt(`Raum „${id}“ umbenennen (Nummer und Ordnername auf dem Server):`, id)?.trim();
  if (!to || to === id) return;
  const r = await fetch('/api/rooms/' + enc(id) + '/rename', { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ id: to }) });
  showList(r.ok ? `Raum ${id} heißt jetzt ${to}.` : r.status === 409 ? 'Umbenennen fehlgeschlagen: Diesen Raum gibt es schon.' : 'Umbenennen fehlgeschlagen: ' + (await r.text()));
}

async function deleteRoom(id) {
  const t = prompt(`Raum „${id}“ mit allen Fotos löschen?\nEr wird auf dem Server in den Papierkorb (trash/) verschoben.\nZur Bestätigung die Raum-ID eintippen:`);
  if (t == null) return;
  if (t.trim() !== id) { alert('Nicht gelöscht: Die ID stimmte nicht überein.'); return; }
  const r = await fetch('/api/rooms/' + enc(id), { method: 'DELETE' });
  showList(r.ok ? `Raum ${id} gelöscht (liegt im Papierkorb auf dem Server).` : 'Löschen fehlgeschlagen: ' + (await r.text()));
}

/* ---------- room page ---------- */
async function openRoom(id, surface, file) {
  const [r, cfg, lab, all] = await Promise.all([fetch('/api/rooms/' + enc(id)), fetch('/api/config'), fetch('/api/labels'), fetch('/api/rooms')]);
  if (!r.ok) { alert('Raum nicht ladbar: ' + (await r.text())); location.hash = ''; return; }
  const d = await r.json();
  st = { id, room: d.room, images: d.images, surface, file: file || null,
    config: await cfg.json(), labels: lab.ok ? await lab.json() : {}, sel: null, link: null, open: {}, dirty: false, saving: false, conflict: false };
  if (!tabs().includes(st.surface)) st.surface = tabs()[0];
  if (!curImg()) st.file = ovs()[0]?.file ?? imgs()[0]?.file ?? null;
  const ids = all.ok ? (await all.json()).map((x) => x.id) : [];
  const pos = ids.indexOf(id);
  const step = (d, label) => {
    const to = pos < 0 ? undefined : ids[pos + d];
    return h('button', { disabled: !to, title: to ?? 'Kein weiterer Raum', 'aria-label': label, onclick: () => { location.hash = '#/r/' + enc(to); } }, d < 0 ? '◀' : '▶');
  };
  $('#app').replaceChildren(
    h('div', { id: 'room' },
      h('header', {},
        h('a', { href: '#' }, '← Räume'),
        h('span', { class: 'room-nav' }, step(-1, 'Vorheriger Raum'), h('b', {}, id), step(1, 'Nächster Raum')),
        h('input', { value: st.room.name, placeholder: 'Name', oninput: (e) => { st.room.name = e.target.value; touch(); } }),
        h('input', { value: st.room.floor, placeholder: 'Geschoss', size: 6, oninput: (e) => { st.room.floor = e.target.value; touch(); } }),
        h('span', { id: 'axes' }),
        h('button', { onclick: async () => { if (await flush()) exportPdf([st.id], $('#upmsg')); } }, 'PDF'),
        h('span', { id: 'upmsg', class: 'muted' }),
        h('span', { id: 'status' }, 'gespeichert')),
      h('div', { id: 'tabs' }),
      h('div', { id: 'main' }, h('div', { id: 'thumbs' }),
        h('div', { id: 'stage' }, h('div', { id: 'bar' }), h('div', { id: 'hint' }), h('div', { id: 'canvas' })),
        h('div', { id: 'side' })),
      h('div', { id: 'notes' }),
      h('button', { id: 'fab', class: 'primary', title: 'Kamera', onclick: openCamera }, '📷')));
  renderAxes();
  acceptFiles($('#stage'), (items) => uploadTo(st.surface, items));
  acceptFiles($('#thumbs'), (items) => uploadTo(st.surface, items));
  renderStage();
  renderAll();
}

// Axes of the building plan that bound the room, e.g. "1-2 x A-C". The choices come from the
// building-wide setting on the start page (numbers from 1, letters from A).
function renderAxes() {
  const box = $('#axes');
  const ax = st.room.axes ?? {};
  const nums = Array.from({ length: st.config.numbers }, (_, i) => i + 1);
  const letters = Array.from({ length: st.config.letters }, (_, i) => String.fromCharCode(65 + i));
  const pick = (key, idx, list, title) => {
    const cur = ax[key]?.[idx];
    const items = cur != null && !list.includes(cur) ? [...list, cur] : list; // keep a value outside the current range visible
    return h('select', { title, onchange: (e) => setAxis(key, idx, e.target.value) },
      h('option', { value: '' }, '–'), items.map((v) => h('option', { value: v, selected: v === cur }, v)));
  };
  box.replaceChildren('Achsen ', pick('num', 0, nums, 'Senkrechte Achse von'), '–', pick('num', 1, nums, 'Senkrechte Achse bis'),
    ' x ', pick('letter', 0, letters, 'Waagerechte Achse von'), '–', pick('letter', 1, letters, 'Waagerechte Achse bis'));
}

function setAxis(key, idx, raw) {
  const ax = (st.room.axes ??= {});
  if (raw === '') delete ax[key]; // clearing one end clears the range
  else {
    const v = key === 'num' ? +raw : raw;
    const cur = ax[key] ?? [v, v];
    cur[idx] = v;
    if (cur[0] > cur[1]) cur[1 - idx] = v; // from <= to
    ax[key] = cur;
  }
  if (!ax.num && !ax.letter) st.room.axes = null;
  touch();
  renderAxes();
}

async function uploadTo(surface, items) {
  const id = st.id, msg = $('#upmsg');
  const jobs = items.filter((i) => isImage(i.f.name)).map((i) => ({ room: id, rel: surface + '/' + i.f.name, f: i.f }));
  if (!jobs.length) { msg.textContent = 'Keine Bilder (jpg/png) erkannt.'; return; }
  await runUploads(jobs, msg, items.length - jobs.length);
  if (!st || st.id !== id) return; // left the room meanwhile
  const r = await fetch('/api/rooms/' + enc(id));
  if (r.ok) st.images = (await r.json()).images; // keep st.room: it has unsaved edits and the revision
  if (surface !== st.surface || !st.file) go(surface);
  else renderAll();
}

function go(surface, file) {
  st.surface = surface;
  st.file = file ?? ovs()[0]?.file ?? imgs()[0]?.file ?? null;
  st.sel = null;
  st.link = null;
  history.replaceState(null, '', `#/r/${enc(st.id)}/${surface}` + (st.file ? '/' + enc(st.file) : ''));
  renderStage();
  renderAll();
}

function renderAll() {
  if (st.link && (st.link !== st.sel || !linkArrow())) st.link = null;
  renderTabs(); renderThumbs(); renderBar(); renderHint(); renderSide(); renderSvg(); renderNotes();
}

// Comment boxes at the bottom (room and current surface). The checkbox opens a box; unticking a
// box that has text asks first and then deletes the text, so "ticked" always means "has a comment".
function renderNotes() {
  const box = $('#notes');
  const file = st.file;
  box.replaceChildren(...[
    noteBox('Raumkommentar', 'room', () => st.room.note ?? '', (v) => { st.room.note = v; }),
    noteBox(`Kommentar zu ${tabName(st.surface)}`, st.surface, () => surf()?.note ?? '', (v) => { ensureSurf().note = v; }),
    file && !isOv() ? noteBox(`Kommentar zu ${file}`, `d:${st.surface}/${file}`,
      () => surf()?.details[file]?.note ?? '',
      (v) => { (ensureSurf().details[file] ??= { arrows: [], note: '' }).note = v; }) : null,
  ].filter(Boolean));
  box.querySelectorAll('textarea').forEach(autosize);
}

function noteBox(title, key, get, set) {
  const open = st.open[key] ?? !!get();
  const cb = h('input', {
    type: 'checkbox', checked: open,
    onchange: (e) => {
      if (e.target.checked) st.open[key] = true;
      else {
        if (get() && !confirm(`„${title}“ löschen? Der Text geht verloren.`)) { e.target.checked = true; return; }
        if (get()) { set(''); touch(); }
        st.open[key] = false;
      }
      renderNotes();
      if (st.open[key]) [...document.querySelectorAll('#notes .note')].find((n) => n.dataset.note === key)?.querySelector('textarea')?.focus();
    },
  });
  return h('div', { class: 'note', 'data-note': key },
    h('label', {}, cb, ` ${title}`, h('span', { class: 'muted' }, ' (landet im PDF)')),
    open ? h('textarea', {
      rows: 2, placeholder: 'Enter = neue Zeile, Esc = fertig',
      oninput: (e) => { set(e.target.value); autosize(e.target); touch(); },
      onkeydown: (e) => { if (e.key === 'Escape') e.target.blur(); },
    }, get()) : null);
}

function renderTabs() {
  $('#tabs').replaceChildren(...tabs().map((s, i) => h('button', {
    class: (s === st.surface ? 'active ' : '') + (st.room.surfaces[s]?.overviews?.length ? 'has-ov ' : '') + (st.room.surfaces[s]?.missing ? 'missing ' : '') + (st.room.surfaces[s]?.disabled ? 'disabled' : ''),
    title: `Taste ${i + 1}`, onclick: () => go(s),
  }, st.room.surfaces[s]?.disabled ? `${s} ⊘` : st.room.surfaces[s]?.missing ? `${s} ✕` : `${tabName(s)} (${(st.images[s] ?? []).length})`)));
  document.querySelectorAll('#tabs button').forEach((b, i) => {
    acceptFiles(b, (items) => uploadTo(tabs()[i], items));
    b.addEventListener('dragover', (e) => {
      if (e.dataTransfer.types.includes('text/x-bea-photo')) { e.preventDefault(); b.classList.add('drop'); }
    });
    b.addEventListener('dragleave', () => b.classList.remove('drop'));
    b.addEventListener('drop', (e) => {
      const f = e.dataTransfer.getData('text/x-bea-photo');
      if (!f) return;
      e.preventDefault();
      b.classList.remove('drop');
      movePhoto(f, tabs()[i]);
    });
  });
}

let dragPhoto = null; // file being dragged inside the thumbnail list
const clearDropMarks = () => document.querySelectorAll('.thumb.drop-before, .thumb.drop-after').forEach((t) => t.classList.remove('drop-before', 'drop-after'));
// In the vertical list the upper half means "before", in the horizontal strip (phone) the left half.
const dropBefore = (e) => {
  const r = e.currentTarget.getBoundingClientRect();
  return getComputedStyle($('#thumbs')).display === 'flex' ? e.clientX < r.left + r.width / 2 : e.clientY < r.top + r.height / 2;
};

function reorderPhoto(file, target, before) {
  const list = imgs().map((i) => i.file).filter((f) => !isOvFile(f) && f !== file);
  let k = list.indexOf(target);
  if (k < 0) return;
  if (!before) k++;
  list.splice(k, 0, file);
  ensureSurf().order = list;
  touch();
  renderAll();
}

function shiftPhoto(d) {
  const list = imgs().map((i) => i.file).filter((f) => !isOvFile(f));
  const i = list.indexOf(st.file), k = i + d;
  if (i < 0 || k < 0 || k >= list.length) return;
  [list[i], list[k]] = [list[k], list[i]];
  ensureSurf().order = list;
  touch();
  renderAll();
}

function renderThumbs() {
  const sf = surf();
  $('#thumbs').replaceChildren(...imgs().map((im) => {
    const oi = (sf?.overviews ?? []).findIndex((o) => o.file === im.file);
    const isO = oi >= 0;
    const no = detailNo(sf, im.file);
    const link = linkArrow();
    const linked = link?.details.includes(im.file);
    const cls = ['thumb', isO ? 'ov' : no ? 'det' : '', im.file === st.file ? 'cur' : '', isPoor(im.file) ? 'poor' : '', linked ? 'linked' : link ? 'linkable' : ''].join(' ');
    return h('div', {
      class: cls, title: im.file, draggable: 'true',
      ondragstart: (e) => { dragPhoto = im.file; e.dataTransfer.setData('text/x-bea-photo', im.file); },
      ondragend: () => { dragPhoto = null; clearDropMarks(); },
      ondragover: (e) => {
        if (!dragPhoto || isO || isOvFile(dragPhoto) || dragPhoto === im.file) return; // overviews stay on top
        e.preventDefault(); e.stopPropagation();
        clearDropMarks();
        e.currentTarget.classList.add(dropBefore(e) ? 'drop-before' : 'drop-after');
      },
      ondragleave: (e) => e.currentTarget.classList.remove('drop-before', 'drop-after'),
      ondrop: (e) => {
        if (!dragPhoto || isO || isOvFile(dragPhoto) || dragPhoto === im.file) return;
        e.preventDefault(); e.stopPropagation();
        const before = dropBefore(e), f = dragPhoto;
        dragPhoto = null; clearDropMarks();
        reorderPhoto(f, im.file, before);
      },
      onclick: () => { if (!linkArrow()) go(st.surface, im.file); else if (!isO) toggleLink(linkArrow(), im.file); },
    }, h('img', { src: `/img/thumb/${im.thumb}.jpg`, loading: 'lazy', draggable: 'false' }),
      isO ? h('span', { class: 'badge ov-badge' }, '🗺 Übersicht' + (ovs().length > 1 ? ' ' + (oi + 1) : '')) : no ? h('span', { class: 'badge' }, String(no)) : null,
      linked ? h('span', { class: 'badge link-badge' }, '⚓') : null,
      isPoor(im.file) ? h('span', { class: 'badge warn', title: 'minderwertig' }, '⚠') : null);
  }));
}

// After a photo was replaced its arrows must be placed again, one after the other.
function renderHint() {
  const hint = $('#hint');
  hint.replaceChildren();
  const link = linkArrow();
  if (link) {
    hint.append(h('div', { class: 'link-hint' },
      h('b', {}, `⚓ Verknüpfen mit Pfeil ${numberOf(arrows().indexOf(link))}: `),
      'Detailfotos in der Fotoliste anklicken (nochmal = lösen). ',
      h('button', { class: 'primary', onclick: () => setLink(link.id) }, 'Fertig (Esc)')));
  }
  if (st.file && !isOv() && !surf()?.no_overview && !detailNo(surf(), st.file)) { // never true for PHOTOS
    hint.append(h('div', { class: 'replace-hint' },
      h('b', {}, '⚠ Keine Übersicht für dieses Foto – Nummern erscheinen als „?“.'),
      ' Entweder ein Übersichtsbild setzen und den Pfeil diesem Foto zuordnen, oder „Übersicht nicht nötig“ ankreuzen.'));
  }
  const list = arrows();
  const stale = list.filter((a) => a.stale);
  if (!stale.length) return;
  const next = stale[0], text = (next.label ?? '').split('\n')[0];
  hint.append(h('div', { class: 'replace-hint' },
    h('b', {}, `⚠ Foto ersetzt – noch ${stale.length === 1 ? '1 Pfeil' : stale.length + ' Pfeile'} neu setzen.`),
    ` Als Nächstes: Pfeil ${numberOf(list.indexOf(next))}${text ? ` „${text}“` : ''}. Im Bild ziehen: Beginn = Nummer, Ende = Spitze. Neue Pfeile gehen erst danach.`));
}

function renderBar() {
  const bar = $('#bar');
  bar.replaceChildren();
  const pick = h('input', {
    type: 'file', multiple: true, accept: 'image/jpeg,image/png', hidden: true,
    onchange: (e) => uploadTo(st.surface, [...e.target.files].map((f) => ({ f, path: f.name }))),
  });
  const name = { D: 'Decke', B: 'Boden' }[st.surface] ?? 'Wand';
  bar.append(pick, h('button', { class: 'primary', onclick: openCamera }, '📷 Kamera'),
    h('button', { onclick: () => pick.click() }, 'Fotos hinzufügen'));
  if (st.surface !== PHOTOS) bar.append(
    h('label', { class: 'missing-toggle', title: 'Es gibt hier keine Trennwand (offene Raumzone)' },
      h('input', { type: 'checkbox', checked: !!surf()?.missing, onchange: (e) => { ensureSurf().missing = e.target.checked; touch(); renderAll(); } }),
      ` ${name} fehlt`),
    h('label', { class: 'missing-toggle', title: 'Fläche ist nicht relevant: nicht im PDF, nicht in der Prüfung und nicht in der Zählung' },
      h('input', { type: 'checkbox', checked: !!surf()?.disabled, onchange: (e) => { ensureSurf().disabled = e.target.checked; touch(); renderAll(); } }),
      ' nicht im PDF'),
    h('label', { class: 'missing-toggle', title: 'Z. B. ein Unterzug an der Grenze zu einem anderen Raum: Detailfotos genügen, die Details werden in der Reihenfolge der Fotos links nummeriert' },
      h('input', { type: 'checkbox', checked: !!surf()?.no_overview, onchange: (e) => { ensureSurf().no_overview = e.target.checked; touch(); renderAll(); } }),
      ' Übersicht nicht nötig'));
  if (surf()?.disabled) bar.append(h('span', { class: 'muted' }, 'Diese Fläche wird ausgelassen'));
  if (surf()?.missing && !surf()?.disabled) {
    // text for the PDF; empty or unchanged default is stored as '' so the server's default applies
    const ta = h('textarea', {
      class: 'missing-text', rows: 1, title: 'Steht im PDF bei dieser Fläche',
      oninput: (e) => { const v = e.target.value.trim(); ensureSurf().missing_text = v === defaultMissing(st.surface) ? '' : v; autosize(e.target); touch(); },
      onkeydown: (e) => { if (e.key === 'Escape') e.target.blur(); },
    }, surf().missing_text || defaultMissing(st.surface));
    bar.append(h('div', { class: 'missing-box' }, h('span', { class: 'muted' }, 'Text im PDF: '), ta));
    autosize(ta); // no-op until attached, so also after the bar is in the DOM
    requestAnimationFrame(() => autosize(ta));
  }
  if (!st.file) return;
  bar.append(h('span', { class: 'tools', title: 'Werkzeug zum Zeichnen im Bild' },
    h('button', { class: tool === 'arrow' ? 'primary' : '', onclick: () => { tool = 'arrow'; renderBar(); } }, '↗ Riss (Pfeil)'),
    h('button', { class: tool === 'area' ? 'primary' : '', onclick: () => { tool = 'area'; renderBar(); } }, '▭ Rissbereich')));
  bar.append(h('b', {}, st.file));
  bar.append(h('label', { class: 'poor-toggle', title: 'Foto ist zu schlecht: erscheint in den offenen Punkten, bis es ersetzt ist' },
    h('input', { type: 'checkbox', checked: isPoor(st.file), onchange: (e) => setPoor(st.file, e.target.checked) }), ' minderwertig'));
  if (isPoor(st.file)) bar.append(replaceZone(st.file));
  const targets = tabs().concat(st.room.photos_only ? [] : SURFACES).filter((x, i, l) => x !== st.surface && l.indexOf(x) === i);
  bar.append(h('span', { class: 'photo-actions' },
    targets.length > 0 && h('select', {
      title: 'Foto in eine andere Fläche verschieben (oder Thumbnail auf einen Tab ziehen)',
      onchange: (e) => { const to = e.target.value; e.target.value = ''; if (to) movePhoto(st.file, to); },
    }, h('option', { value: '' }, 'Verschieben nach…'), targets.map((x) => h('option', { value: x }, tabName(x)))),
    h('button', { class: 'danger', onclick: () => deletePhoto(st.file) }, 'Foto löschen')));
  if (isOv()) {
    const i = ovs().indexOf(ovCur());
    bar.append(h('span', { class: 'muted' }, 'Übersicht · ⚓ am Pfeil = Detailfotos verknüpfen'),
      h('button', { onclick: () => moveOverview(-1), disabled: i === 0, title: 'früher nummerieren' }, '◀'),
      h('button', { onclick: () => moveOverview(1), disabled: i === ovs().length - 1, title: 'später nummerieren' }, '▶'),
      h('button', { onclick: removeOverview }, 'Übersicht entfernen'));
  } else {
    const back = ovs().find((o) => o.arrows.some((a) => a.details.includes(st.file))) ?? ovs()[0];
    if (back) bar.append(h('button', { onclick: () => go(st.surface, back.file) }, '← Übersicht'));
    const rest = imgs().filter((i) => !isOvFile(i.file)), pos = rest.findIndex((i) => i.file === st.file);
    bar.append(h('button', { title: 'Foto in der Liste nach vorn (oder Thumbnails ziehen)', disabled: pos <= 0, onclick: () => shiftPhoto(-1) }, '◀'),
      h('button', { title: 'Foto in der Liste nach hinten', disabled: pos < 0 || pos >= rest.length - 1, onclick: () => shiftPhoto(1) }, '▶'));
    if (st.surface !== PHOTOS) bar.append(h('button', { onclick: addOverview }, 'Als Übersicht setzen'));
    if (!detailNo(surf(), st.file)) {
      if (surf()?.no_overview) {
        bar.append(h('button', { onclick: () => { ensureSurf().details[st.file] ??= { arrows: [], note: '' }; touch(); renderAll(); } }, 'Als Detail aufnehmen'));
      } else bar.append(h('span', { class: 'bad' }, 'keinem Übersichtspfeil zugeordnet'));
    }
  }
}

function setPoor(file, on) {
  const sf = ensureSurf();
  sf.poor ??= [];
  const i = sf.poor.indexOf(file);
  if (on && i < 0) sf.poor.push(file);
  if (!on && i >= 0) sf.poor.splice(i, 1);
  touch();
  renderAll();
}

// Drop area to replace the selected (poor) photo; also a button for the phone.
function replaceZone(file) {
  const pick = h('input', { type: 'file', accept: 'image/jpeg,image/png', hidden: true,
    onchange: (e) => { const f = e.target.files[0]; e.target.value = ''; if (f) replacePhoto(file, f); } });
  const zone = h('div', { class: 'replace-zone' }, pick,
    h('span', {}, `Neues Foto hierher ziehen, ersetzt ${file}  `),
    h('button', { onclick: () => pick.click() }, 'Datei wählen / aufnehmen'));
  acceptFiles(zone, (items) => {
    const imgs = items.filter((i) => isImage(i.f.name));
    if (imgs.length !== 1) { alert('Bitte genau ein Foto (jpg/png) auf diese Fläche ziehen.'); return; }
    replacePhoto(file, imgs[0].f);
  });
  return zone;
}

async function replacePhoto(file, newFile) {
  if (!isImage(newFile.name)) { alert('Nur jpg- oder png-Fotos.'); return; }
  if (!confirm(`„${file}“ durch „${newFile.name}“ ersetzen?\nDas alte Foto kommt in den Papierkorb (trash/). Pfeile und Texte bleiben erhalten, die Pfeile müssen aber neu gesetzt werden. Die Markierung „minderwertig“ entfällt.`)) return;
  const fd = new FormData();
  fd.append('file', newFile, newFile.name);
  const ok = await serverChange(`/api/rooms/${enc(st.id)}/photos/${enc(st.surface)}/${enc(file)}/replace`, { method: 'POST', headers: {}, body: fd });
  if (!ok) return;
  go(st.surface, newFile.name);
  const n = arrows().length;
  if (n) alert(`Foto ersetzt.\n\nDie ${n === 1 ? 'Position des Pfeils' : 'Positionen der ' + n + ' Pfeile'} ${n === 1 ? 'passt' : 'passen'} höchstwahrscheinlich nicht mehr zum neuen Foto. ${n === 1 ? 'Der Pfeil' : 'Die Pfeile'} (Nummer und Text bleiben) müssen jetzt ${n === 1 ? '' : 'der Reihe nach '}neu gesetzt werden: im Bild ziehen, Beginn = Nummer, Ende = Spitze. Neue Pfeile sind erst danach möglich.`);
}

async function movePhoto(file, to) {
  if (to === st.surface) return;
  const o = ovs().find((x) => x.file === file);
  const warn = o?.arrows.length ? '\nAchtung: Das ist eine Übersicht, ihre Pfeile gehen verloren.'
    : st.surface !== PHOTOS && detailNo(surf(), file) ? '\nDie Zuordnung zum Übersichtspfeil wird gelöst.' : '';
  if (!confirm(`„${file}“ nach ${to} verschieben?${warn}`)) return;
  const ok = await serverChange(`/api/rooms/${enc(st.id)}/move`, {
    method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ file, from: st.surface, to }),
  });
  if (ok) go(st.surface, file === st.file ? null : st.file);
}

async function deletePhoto(file) {
  if (!confirm(`„${file}“ löschen?\nDas Foto wird auf dem Server in den Papierkorb (trash/) verschoben. Seine Pfeile und Texte gehen aus dem Raum verloren.`)) return;
  if (await serverChange(`/api/rooms/${enc(st.id)}/photos/${enc(st.surface)}/${enc(file)}`, { method: 'DELETE', headers: {} })) go(st.surface);
}

function addOverview() {
  ensureSurf().overviews.push({ file: st.file, arrows: [] });
  touch();
  st.sel = null;
  renderAll();
}

function removeOverview() {
  const o = ovCur();
  if (o.arrows.length && !confirm('Übersicht entfernen? Ihre Pfeile gehen verloren, zugeordnete Details bleiben ohne Übersichtspfeil.')) return;
  surf().overviews.splice(ovs().indexOf(o), 1);
  o.arrows.flatMap((a) => a.details).forEach(pruneDetail);
  touch();
  st.sel = null;
  renderAll();
}

// Order of overviews decides the numbering, so it can be changed.
function moveOverview(d) {
  const l = surf().overviews, i = l.indexOf(ovCur());
  [l[i], l[i + d]] = [l[i + d], l[i]];
  touch();
  renderAll();
}

function renderSide() {
  const side = $('#side');
  side.replaceChildren();
  if (!st.file) return;
  const list = arrows();
  const nextStale = list.find((a) => a.stale);
  side.append(h('h3', {}, isOv() ? 'Pfeile in der Übersicht' : 'Pfeile im Detailbild'));
  if (!list.length) side.append(h('p', { class: 'muted' }, 'Im Bild mit gedrückter Maustaste ziehen: Beginn = Nummer, Ende = Pfeilspitze.'));
  list.forEach((a, i) => {
    const move = (d) => () => {
      const l = arrowsW();
      [l[i], l[i + d]] = [l[i + d], l[i]];
      touch(); renderAll();
    };
    side.append(h('div', { class: 'arrow' + (a.id === st.sel ? ' sel' : '') + (a.stale ? ' stale' : '') + (a === nextStale ? ' next' : ''), 'data-id': a.id, onclick: () => select(a.id) },
      h('div', { class: 'row' },
        h('span', { class: 'no' }, numberOf(i), a.stale ? h('span', { class: 'stale-mark', title: 'Position neu setzen' }, ' ↻') : null),
        h('div', { class: 'ta-wrap' }, h('textarea', {
          rows: 1, placeholder: (isOv() ? 'Beschreibung' : 'Beschreibung (optional)') + (coarse ? '' : ' · Umschalt+Enter = neue Zeile'),
          oninput: (e) => { a.label = e.target.value; autosize(e.target); touch(); },
          onfocus: () => select(a.id),
          onkeydown: (e) => {
            if (e.key === 'Escape' || (e.key === 'Enter' && !e.shiftKey && !coarse)) { e.preventDefault(); e.target.blur(); }
          },
        }, a.label ?? ''), h('div', { class: 'suggest', hidden: true })),
        isOv() ? h('button', {
          class: 'anchor' + (a.id === st.link ? ' on' : ''), title: 'Detailfotos verknüpfen', 'aria-label': 'Detailfotos verknüpfen', 'aria-pressed': String(a.id === st.link),
          onclick: (e) => { e.stopPropagation(); setLink(a.id); },
        }, '⚓') : null,
        h('button', { title: 'nach oben', disabled: i === 0, onclick: move(-1) }, '↑'),
        h('button', { title: 'nach unten', disabled: i === list.length - 1, onclick: move(1) }, '↓'),
        h('button', { title: 'löschen', onclick: (e) => { e.stopPropagation(); removeArrow(a.id); } }, '✕')),
      a.details?.length ? h('div', { class: 'children' }, a.details.map((f) => {
        const im = imgs().find((x) => x.file === f);
        return h('div', { class: 'child' },
          h('a', { href: '#', title: f, onclick: (e) => { e.preventDefault(); e.stopPropagation(); go(st.surface, f); } },
            im ? h('img', { src: `/img/thumb/${im.thumb}.jpg`, alt: f }) : f,
            h('span', {}, `Detail ${detailNo(surf(), f)}`)),
          h('button', { title: 'Verknüpfung lösen', 'aria-label': `${f} lösen`, onclick: (e) => { e.stopPropagation(); toggleLink(a, f); } }, '✕'));
      })) : null));
  });
  side.querySelectorAll('.ta-wrap').forEach((w, i) => attachSuggest(w.querySelector('textarea'), w.querySelector('.suggest'), list[i]));
  side.querySelectorAll('textarea').forEach(autosize); // needs the elements in the DOM
}

const coarse = matchMedia('(pointer: coarse)').matches; // touch device: no Shift+Enter
/* ---------- autocomplete for arrow texts ---------- */
// Sentences from all arrow texts written so far (other rooms from the server, this room live).
const sentences = (text) => (text ?? '').split('\n')
  .flatMap((l) => l.split(/(?<![Cc]a)\.\s+(?=[A-ZÄÖÜ])/))
  .map((s) => s.trim().replace(/[.;,]+$/, '').trim())
  .filter((s) => s.length >= 3);

function corpus(exceptArrowId) {
  const map = new Map(); // lowercased sentence -> { n, forms }
  const add = (label) => {
    for (const s of sentences(label)) {
      const e = map.get(s.toLowerCase()) ?? { n: 0, forms: new Map() };
      e.n++;
      e.forms.set(s, (e.forms.get(s) ?? 0) + 1);
      map.set(s.toLowerCase(), e);
    }
  };
  for (const [room, list] of Object.entries(st.labels ?? {})) if (room !== st.id) list.forEach(add);
  for (const sf of Object.values(st.room.surfaces)) {
    for (const a of sf.overviews.flatMap((o) => o.arrows)) if (a.id !== exceptArrowId) add(a.label);
    for (const a of Object.values(sf.details).flatMap((d) => d.arrows)) if (a.id !== exceptArrowId) add(a.label);
  }
  return [...map.values()].map((e) => ({ n: e.n, text: [...e.forms.entries()].sort((x, y) => y[1] - x[1])[0][0] }));
}

// Start of the sentence the caret is in (after the last line break or ". ").
const segmentStart = (pre) => Math.max(pre.lastIndexOf('\n') + 1, pre.lastIndexOf('. ') >= 0 ? pre.lastIndexOf('. ') + 2 : 0);

function suggestions(typed, arrowId) {
  const q = typed.trim().toLowerCase();
  if (q.length < 2) return [];
  const words = (t) => t.toLowerCase().split(/[\s,;()]+/);
  return corpus(arrowId)
    .map((c) => ({ ...c, rank: c.text.toLowerCase() === q ? -1 : c.text.toLowerCase().startsWith(q) ? 0 : q.length >= 3 && words(c.text).some((w) => w.startsWith(q)) ? 1 : -1 }))
    .filter((c) => c.rank >= 0)
    .sort((a, b) => a.rank - b.rank || b.n - a.n || a.text.localeCompare(b.text))
    .slice(0, 6);
}

// Dropdown under a textarea. Tab accepts the first (or the chosen) entry, ↑/↓ choose, Esc closes.
// Enter only accepts when an entry was chosen with ↑/↓, otherwise it works as before.
function attachSuggest(ta, box, arrow) {
  let items = [], idx = -1;
  const hide = () => { items = []; idx = -1; box.hidden = true; box.replaceChildren(); };
  const draw = () => {
    box.hidden = !items.length;
    box.replaceChildren(...items.map((c, i) => h('div', {
      class: 'sug' + (i === idx ? ' on' : ''),
      onmousedown: (e) => { e.preventDefault(); accept(c); }, // keep the focus in the textarea
    }, c.text, c.n > 1 ? h('span', { class: 'muted' }, `  ×${c.n}`) : null)));
  };
  const update = () => {
    const pre = ta.value.slice(0, ta.selectionStart);
    items = suggestions(pre.slice(segmentStart(pre)), arrow.id);
    idx = -1;
    draw();
  };
  function accept(c) {
    const pos = ta.selectionStart, pre = ta.value.slice(0, pos), start = segmentStart(pre);
    const head = ta.value.slice(0, start) + c.text;
    ta.value = head + ta.value.slice(pos);
    ta.setSelectionRange(head.length, head.length);
    arrow.label = ta.value;
    autosize(ta);
    touch();
    hide();
  }
  ta.addEventListener('input', update);
  ta.addEventListener('blur', hide);
  ta.addEventListener('keydown', (e) => {
    if (!items.length) return;
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      idx = (idx + (e.key === 'ArrowDown' ? 1 : -1) + items.length) % items.length;
      draw(); e.preventDefault(); e.stopImmediatePropagation();
    } else if (e.key === 'Tab' || (e.key === 'Enter' && idx >= 0)) {
      accept(items[Math.max(idx, 0)]); e.preventDefault(); e.stopImmediatePropagation();
    } else if (e.key === 'Escape') { hide(); e.preventDefault(); e.stopImmediatePropagation(); }
  }, true); // capture: runs before the textarea's own Enter/Escape handling
}

const autosize = (el) => { el.style.height = 'auto'; el.style.height = el.scrollHeight + 'px'; };

function select(id) {
  st.sel = id;
  if (st.link && st.link !== id) { // picking another arrow ends link mode; keep the side panel (focus)
    st.link = null;
    document.querySelectorAll('#side .anchor').forEach((b) => { b.classList.remove('on'); b.setAttribute('aria-pressed', 'false'); });
    renderThumbs(); renderHint();
  }
  document.querySelectorAll('#side .arrow').forEach((r) => r.classList.toggle('sel', r.dataset.id === id));
  renderSvg();
}

/* ---------- editor ---------- */
function renderStage() {
  const c = $('#canvas');
  c.replaceChildren();
  svg = null;
  const im = curImg();
  if (!im) { c.append(h('p', { class: 'muted' }, `Keine Bilder in ${tabName(st.surface)}. Fotos hierher ziehen (oder auf einen Tab) oder „Fotos hinzufügen“ wählen.`)); return; }
  dim = { w: im.width, h: im.height };
  svg = sv('svg', { viewBox: `0 0 ${dim.w} ${dim.h}` });
  svg.addEventListener('pointerdown', onDown);
  svg.addEventListener('pointermove', onMove);
  svg.addEventListener('pointerup', onUp);
  c.append(h('div', { class: 'wrap' }, h('img', { src: `/img/preview/${im.preview}.jpg`, draggable: 'false' }), svg));
}

function pt(e) {
  const r = svg.getBoundingClientRect();
  const c = (v) => Math.min(1, Math.max(0, v));
  return [c((e.clientX - r.left) / r.width), c((e.clientY - r.top) / r.height)];
}

function renderSvg() {
  if (!svg) return;
  svg.replaceChildren();
  const u = Math.max(dim.w, dim.h) / 300; // ~1 display px at 900 px wide
  const px = ([x, y]) => [x * dim.w, y * dim.h];
  arrows().forEach((a, i) => {
    if (a.stale && a.id !== drag?.id) return; // position belongs to the old photo
    const sel = a.id === st.sel;
    const col = sel ? '#06f' : a.area ? '#f80' : '#e00';
    const [x1, y1] = px(a.from), [x2, y2] = px(a.to);
    const ang = Math.atan2(y2 - y1, x2 - x1), L = 7 * u, W = 3 * u;
    const bx = x2 - L * Math.cos(ang), by = y2 - L * Math.sin(ang);
    const head = `${x2},${y2} ${bx - W * Math.sin(ang)},${by + W * Math.cos(ang)} ${bx + W * Math.sin(ang)},${by - W * Math.cos(ang)}`;
    const g = sv('g', { 'data-id': a.id });
    if (a.area) {
      const r = { x: Math.min(x1, x2), y: Math.min(y1, y2), width: Math.abs(x2 - x1), height: Math.abs(y2 - y1), fill: col, 'fill-opacity': 0.12 };
      g.append(
        sv('rect', { ...r, fill: 'none', stroke: '#fff', 'stroke-width': 3.6 * u }),
        sv('rect', { ...r, stroke: col, 'stroke-width': 1.6 * u, 'stroke-dasharray': `${5 * u} ${3 * u}` }),
      );
    } else g.append(
      sv('line', { x1, y1, x2: bx, y2: by, stroke: '#fff', 'stroke-width': 3.6 * u, 'stroke-linecap': 'round' }),
      sv('polygon', { points: head, fill: '#fff', stroke: '#fff', 'stroke-width': 1.6 * u, 'stroke-linejoin': 'round' }),
      sv('line', { x1, y1, x2: bx, y2: by, stroke: col, 'stroke-width': 1.6 * u }),
      sv('polygon', { points: head, fill: col }),
    );
    const tip = sv('circle', { cx: x2, cy: y2, r: (a.area ? 3.5 : 4) * u, fill: a.area ? col : 'transparent', 'data-end': 'to' });
    const badge = sv('g', { 'data-end': 'from' });
    badge.append(sv('circle', { cx: x1, cy: y1, r: 5 * u, fill: '#fff', stroke: col, 'stroke-width': 1.2 * u, 'data-end': 'from' }));
    const t = sv('text', { x: x1, y: y1, 'text-anchor': 'middle', 'dominant-baseline': 'central', 'font-size': 5 * u, 'font-weight': 700, fill: '#000', 'data-end': 'from' });
    t.textContent = numberOf(i);
    badge.append(t);
    g.append(tip, badge);
    svg.append(g);
  });
}

function onDown(e) {
  if (e.button !== 0 || !svg.getBoundingClientRect().width) return; // image not loaded yet
  const g = e.target.closest('[data-id]');
  const p = pt(e);
  if (g) {
    select(g.dataset.id);
    const end = e.target.dataset.end;
    drag = end ? { id: g.dataset.id, end, moved: false } : null;
  } else {
    const next = arrows().find((x) => x.stale);
    if (next) { // after a replaced photo the arrows have to be set again, one after the other
      next.from = p; next.to = p;
      st.sel = next.id;
      drag = { id: next.id, end: 'to', placing: true, moved: false };
      renderSvg();
      svg.setPointerCapture(e.pointerId);
      return;
    }
    if (!isOv() && !surf()?.no_overview && !detailNo(surf(), st.file)) {
      if (!confirm('Dieses Foto gehört zu keinem Übersichtspfeil.\n\nOhne Übersichtsbild nur mit Detailfotos arbeiten? (OK setzt „Übersicht nicht nötig“ für diese Fläche; Abbrechen zeichnet nichts.)')) return;
      ensureSurf().no_overview = true;
      touch();
      renderBar();
    }
    const a = isOv() ? { id: rid(), from: p, to: p, details: [], label: '' } : { id: rid(), from: p, to: p, label: '' };
    if (tool === 'area') a.area = true;
    arrowsW().push(a);
    st.sel = a.id;
    if (st.link) { st.link = null; renderThumbs(); renderHint(); }
    drag = { id: a.id, end: 'to', created: true, moved: false };
    renderSvg();
  }
  if (drag) svg.setPointerCapture(e.pointerId);
}

function onMove(e) {
  if (!drag) return;
  const a = arrows().find((x) => x.id === drag.id);
  if (!a) return;
  a[drag.end] = pt(e);
  drag.moved = true;
  renderSvg();
}

function onUp() {
  if (!drag) return;
  const d = drag;
  drag = null;
  const list = arrowsW();
  const a = list.find((x) => x.id === d.id);
  if (d.placing) {
    if (a && Math.hypot(a.to[0] - a.from[0], a.to[1] - a.from[1]) >= 0.01) { delete a.stale; touch(); } // too short: still open
    renderAll();
    return;
  }
  if (d.created) {
    if (!a || Math.hypot(a.to[0] - a.from[0], a.to[1] - a.from[1]) < 0.01) {
      if (a) list.splice(list.indexOf(a), 1);
      st.sel = null;
      renderAll();
      return;
    }
    touch();
    renderAll();
    if (!coarse) document.querySelector('#side .arrow.sel textarea')?.focus(); // no keyboard popping up while drawing on a phone
  } else if (d.moved) touch();
}

/* ---------- camera ---------- */
const pad = (n, w = 2) => String(n).padStart(w, '0');
const camName = (ext) => {
  const d = new Date();
  return `CAM_${d.getFullYear()}${pad(d.getMonth() + 1)}${pad(d.getDate())}_${pad(d.getHours())}${pad(d.getMinutes())}${pad(d.getSeconds())}_${pad(d.getMilliseconds(), 3)}.${ext}`;
};
const frameOf = (video) => new Promise((ok) => {
  const c = document.createElement('canvas');
  c.width = video.videoWidth; c.height = video.videoHeight;
  c.getContext('2d').drawImage(video, 0, 0);
  c.toBlob(ok, 'image/jpeg', 0.92);
});

// Live camera: take as many photos as needed, each is uploaded right away to the chosen surface.
async function openCamera() {
  const room = st.id;
  let stream;
  try {
    stream = await navigator.mediaDevices.getUserMedia({
      video: { facingMode: { ideal: 'environment' }, width: { ideal: 4096 }, height: { ideal: 3072 } }, audio: false,
    });
  } catch (e) {
    alert('Kamera nicht verfügbar (' + (e.message || e.name) + ').\nDie Seite braucht HTTPS und die Erlaubnis für die Kamera. „Fotos hinzufügen“ öffnet stattdessen die Kamera-App oder Galerie.');
    return;
  }
  const track = stream.getVideoTracks()[0];
  const ic = window.ImageCapture ? new ImageCapture(track) : null; // full sensor resolution where supported
  let target = st.surface, taken = 0, busy = 0, fail = 0, dup = 0;
  const info = h('div', { class: 'cam-info' }, 'Bereit');
  const video = h('video', { autoplay: true, playsinline: true, muted: true });
  video.srcObject = stream;
  const chips = tabs().map((s) => h('button', {
    class: 'chip' + (s === target ? ' on' : ''),
    onclick: () => { target = s; chips.forEach((c) => c.classList.toggle('on', c.textContent === tabName(s))); },
  }, tabName(s)));
  const show = () => { info.textContent = `${target}: ${taken} hochgeladen` + (busy ? `, ${busy} laufen` : '') + (fail ? `, ${fail} FEHLER` : '') + (dup ? `, ${dup} doppelt` : ''); };
  let shooting = false;
  const shutter = h('button', {
    class: 'shutter', title: 'Foto aufnehmen',
    onclick: async () => {
      if (shooting) return;
      shooting = true;
      shutter.classList.add('flash');
      let blob = null;
      try { blob = ic ? await ic.takePhoto() : null; } catch { blob = null; }
      blob ??= await frameOf(video);
      shooting = false;
      shutter.classList.remove('flash');
      const surface = target;
      busy++; show();
      const name = camName(blob.type === 'image/png' ? 'png' : 'jpg'); // takePhoto() gives whatever the camera encodes
      const r = await uploadOne(room, `${surface}/${name}`, new File([blob], name, { type: blob.type || 'image/jpeg' }));
      busy--;
      if (r === 'ok') taken++; else if (r === 'exists') dup++; else fail++;
      show();
    },
  });
  const overlay = h('div', { id: 'camera' },
    h('div', { class: 'cam-top' }, chips),
    video,
    h('div', { class: 'cam-bottom' }, info, shutter, h('button', { class: 'done', onclick: close }, 'Fertig')));
  async function close() {
    if (busy && !confirm('Es laufen noch Uploads. Trotzdem schließen?')) return;
    stream.getTracks().forEach((t) => t.stop());
    overlay.remove();
    if (!st || st.id !== room) return;
    const r = await fetch('/api/rooms/' + enc(room));
    if (r.ok) st.images = (await r.json()).images;
    go(target);
  }
  document.body.append(overlay);
}

/* ---------- keyboard ---------- */
addEventListener('keydown', (e) => {
  if (!st || e.ctrlKey || e.metaKey || e.altKey) return;
  if (e.target.matches('input, textarea')) { return; }
  const i = imgs().findIndex((x) => x.file === st.file);
  if (e.key === 'ArrowRight' || e.key === 'ArrowLeft') {
    const n = imgs()[i + (e.key === 'ArrowRight' ? 1 : -1)];
    if (n) go(st.surface, n.file);
    e.preventDefault();
  } else if (/^[1-6]$/.test(e.key)) { const s = tabs()[+e.key - 1]; if (s) go(s); }
  else if (e.key === 'Escape') { if (st.link) setLink(st.link); else select(null); }
  else if (e.key === 'Delete' && st.sel) {
    removeArrow(st.sel);
  }
});

/* ---------- routing ---------- */
async function route() {
  if (st && !(await flush()) && !st.conflict) {
    alert('Die letzten Änderungen konnten nicht gespeichert werden.');
    history.replaceState(null, '', '#/r/' + enc(st.id));
    return;
  }
  if (location.hash === '#/intro') return showIntro();
  const m = location.hash.match(/^#\/r\/([^/]+)(?:\/([^/]+)(?:\/(.+))?)?$/);
  if (m) openRoom(decodeURIComponent(m[1]), m[2], m[3] && decodeURIComponent(m[3]));
  else showList();
}
addEventListener('hashchange', route);
route();
