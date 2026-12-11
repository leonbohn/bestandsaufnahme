// Vanilla JS, no build step. Coordinates in the data are 0..1 relative to the oriented image.
const SURFACES = ['W1', 'W2', 'W3', 'W4', 'D', 'B'];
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

const surf = () => st.room.surfaces[st.surface];
const ovs = () => surf()?.overviews ?? [];
const ovCur = () => ovs().find((o) => o.file === st.file);
const isOv = () => !!ovCur();
const imgs = () => st.images[st.surface] ?? [];
const curImg = () => imgs().find((i) => i.file === st.file);
const ensureSurf = () => (st.room.surfaces[st.surface] ??= { overviews: [], details: {} });
// Numbers continue across a surface's overviews, in overview order.
const detailNo = (sf, file) => {
  const i = (sf?.overviews ?? []).flatMap((o) => o.arrows).findIndex((a) => a.detail === file);
  return i >= 0 ? i + 1 : null;
};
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
addEventListener('beforeunload', (e) => {
  if (st && (st.dirty || st.saving)) e.preventDefault();
});

/* ---------- list page ---------- */
async function showList() {
  st = null;
  const app = $('#app');
  app.replaceChildren(h('div', { class: 'page' }, h('p', {}, 'Lade…')));
  const [rooms, issues] = await Promise.all([
    fetch('/api/rooms').then((r) => r.json()),
    fetch('/api/validate').then((r) => r.json()),
  ]);
  const status = h('p', { class: 'muted' });
  const input = h('input', {
    type: 'file', webkitdirectory: true, multiple: true,
    onchange: async (e) => { await uploadFolder([...e.target.files], status); showList(); },
  });
  app.replaceChildren(h('div', { class: 'page' },
    h('h1', {}, 'Bauwerksdoku'),
    h('p', {}, h('b', {}, 'Raumordner hochladen: '), input,
      h('br'), h('span', { class: 'muted' }, 'Ordner mit Unterordnern W1–W4, D, B wählen. Der Ordnername wird zur Raum-ID (z. B. R01_Flur). Vorhandene Dateien werden übersprungen.')),
    status,
    h('table', {},
      h('tr', {}, h('th', {}, 'Raum'), h('th', {}, 'Flächen mit Übersicht'), h('th', {}, 'Probleme')),
      rooms.map((r) => {
        const iss = issues[r.id] ?? [];
        return h('tr', {},
          h('td', {}, h('a', { href: '#/r/' + enc(r.id) }, r.id), ' ', h('span', { class: 'muted' }, r.name)),
          h('td', {}, `${r.surfaces_with_overview} / 6`),
          h('td', {}, iss.length
            ? h('details', {}, h('summary', { class: 'bad' }, `${iss.length} Probleme`),
              iss.map((i) => h('div', {}, `${i.surface}${i.file ? ' / ' + i.file : ''}: ${i.problem}`)))
            : h('span', { class: 'muted' }, '–')));
      })),
    rooms.length ? null : h('p', { class: 'muted' }, 'Noch keine Räume.')));
}

async function uploadFolder(files, status) {
  const jobs = [];
  let skipped = 0;
  for (const f of files) {
    const p = f.webkitRelativePath.split('/');
    if (p.length !== 3 || !SURFACES.includes(p[1]) || !/\.(jpe?g|png)$/i.test(p[2])) { skipped++; continue; }
    jobs.push({ room: p[0], rel: p[1] + '/' + p[2], f });
  }
  const n = { ok: 0, exists: 0, fail: 0 };
  let next = 0;
  const worker = async () => {
    while (next < jobs.length) {
      const j = jobs[next++];
      const fd = new FormData();
      fd.append(j.rel, j.f, j.f.name);
      try {
        const r = await fetch(`/api/rooms/${enc(j.room)}/upload`, { method: 'POST', body: fd });
        if (r.ok) n.ok++; else if (r.status === 409) n.exists++; else n.fail++;
      } catch { n.fail++; }
      status.textContent = `${n.ok + n.exists + n.fail} / ${jobs.length} …`;
    }
  };
  await Promise.all([worker(), worker(), worker()]);
  status.textContent = `Hochgeladen: ${n.ok}, schon vorhanden: ${n.exists}, Fehler: ${n.fail}, ignoriert (kein Bild/keine Fläche): ${skipped}`;
  alert(status.textContent);
}

/* ---------- room page ---------- */
async function openRoom(id, surface, file) {
  const r = await fetch('/api/rooms/' + enc(id));
  if (!r.ok) { alert('Raum nicht ladbar: ' + (await r.text())); location.hash = ''; return; }
  const d = await r.json();
  st = { id, room: d.room, images: d.images, surface: SURFACES.includes(surface) ? surface : 'W1', file: file || null,
    sel: null, dirty: false, saving: false, conflict: false };
  if (!curImg()) st.file = ovs()[0]?.file ?? imgs()[0]?.file ?? null;
  $('#app').replaceChildren(
    h('div', { id: 'room' },
      h('header', {},
        h('a', { href: '#' }, '← Räume'),
        h('b', {}, id),
        h('input', { value: st.room.name, placeholder: 'Name', oninput: (e) => { st.room.name = e.target.value; touch(); } }),
        h('input', { value: st.room.floor, placeholder: 'Geschoss', size: 6, oninput: (e) => { st.room.floor = e.target.value; touch(); } }),
        h('span', { id: 'status' }, 'gespeichert')),
      h('div', { id: 'tabs' }),
      h('div', { id: 'main' }, h('div', { id: 'thumbs' }),
        h('div', { id: 'stage' }, h('div', { id: 'bar' }), h('div', { id: 'canvas' })),
        h('div', { id: 'side' }))));
  renderStage();
  renderAll();
}

function go(surface, file) {
  st.surface = surface;
  st.file = file ?? ovs()[0]?.file ?? imgs()[0]?.file ?? null;
  st.sel = null;
  history.replaceState(null, '', `#/r/${enc(st.id)}/${surface}` + (st.file ? '/' + enc(st.file) : ''));
  renderStage();
  renderAll();
}

function renderAll() {
  renderTabs(); renderThumbs(); renderBar(); renderSide(); renderSvg();
}

function renderTabs() {
  $('#tabs').replaceChildren(...SURFACES.map((s, i) => h('button', {
    class: (s === st.surface ? 'active ' : '') + (st.room.surfaces[s]?.overviews?.length ? 'has-ov' : ''),
    title: `Taste ${i + 1}`, onclick: () => go(s),
  }, `${s} (${(st.images[s] ?? []).length})`)));
}

function renderThumbs() {
  const sf = surf();
  $('#thumbs').replaceChildren(...imgs().map((im) => {
    const oi = (sf?.overviews ?? []).findIndex((o) => o.file === im.file);
    const isO = oi >= 0;
    const no = detailNo(sf, im.file);
    const cls = ['thumb', isO ? 'ov' : no ? 'det' : '', im.file === st.file ? 'cur' : ''].join(' ');
    return h('div', {
      class: cls, title: im.file,
      onclick: () => (isOv() && st.sel && !isO ? assign(im.file) : go(st.surface, im.file)),
      ondblclick: () => go(st.surface, im.file),
    }, h('img', { src: `/img/thumb/${im.thumb}.jpg`, loading: 'lazy', draggable: 'false' }),
      isO ? h('span', { class: 'badge' }, 'Ü' + (ovs().length > 1 ? oi + 1 : '')) : no ? h('span', { class: 'badge' }, String(no)) : null);
  }));
}

function renderBar() {
  const bar = $('#bar');
  bar.replaceChildren();
  if (!st.file) return;
  bar.append(h('b', {}, st.file));
  if (isOv()) {
    const i = ovs().indexOf(ovCur());
    bar.append(h('span', { class: 'muted' }, 'Übersicht · Pfeil markieren, dann Thumbnail anklicken = Detail zuordnen'),
      h('button', { onclick: () => moveOverview(-1), disabled: i === 0, title: 'früher nummerieren' }, '◀'),
      h('button', { onclick: () => moveOverview(1), disabled: i === ovs().length - 1, title: 'später nummerieren' }, '▶'),
      h('button', { onclick: removeOverview }, 'Übersicht entfernen'));
  } else {
    const back = ovs().find((o) => o.arrows.some((a) => a.detail === st.file)) ?? ovs()[0];
    if (back) bar.append(h('button', { onclick: () => go(st.surface, back.file) }, '← Übersicht'));
    bar.append(h('button', { onclick: addOverview }, 'Als Übersicht setzen'));
    if (!detailNo(surf(), st.file)) bar.append(h('span', { class: 'bad' }, 'keinem Übersichtspfeil zugeordnet'));
  }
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

function assign(file) {
  const a = ovCur()?.arrows.find((x) => x.id === st.sel);
  if (!a) return;
  a.detail = file;
  (ensureSurf().details[file] ??= { arrows: [], note: '' });
  touch();
  renderAll();
}

function renderSide() {
  const side = $('#side');
  side.replaceChildren();
  if (!st.file) return;
  const list = arrows();
  side.append(h('h3', {}, isOv() ? 'Pfeile in der Übersicht' : 'Pfeile im Detailbild'));
  if (!list.length) side.append(h('p', { class: 'muted' }, 'Im Bild mit gedrückter Maustaste ziehen: Beginn = Nummer, Ende = Pfeilspitze.'));
  list.forEach((a, i) => {
    const move = (d) => () => {
      const l = arrowsW();
      [l[i], l[i + d]] = [l[i + d], l[i]];
      touch(); renderAll();
    };
    side.append(h('div', { class: 'arrow' + (a.id === st.sel ? ' sel' : ''), 'data-id': a.id, onclick: () => select(a.id) },
      h('div', { class: 'row' },
        h('span', { class: 'no' }, numberOf(i)),
        h('input', {
          type: 'text', value: a.label ?? '', placeholder: isOv() ? 'Text (falls ohne Detail)' : 'Beschreibung',
          oninput: (e) => { a.label = e.target.value; touch(); },
          onfocus: () => select(a.id),
          onkeydown: (e) => { if (e.key === 'Enter' || e.key === 'Escape') e.target.blur(); },
        }),
        h('button', { title: 'nach oben', disabled: i === 0, onclick: move(-1) }, '↑'),
        h('button', { title: 'nach unten', disabled: i === list.length - 1, onclick: move(1) }, '↓'),
        h('button', { title: 'löschen', onclick: () => { arrowsW().splice(i, 1); st.sel = null; touch(); renderAll(); } }, '✕')),
      isOv() ? h('div', { class: 'detail' }, a.detail
        ? [`→ ${a.detail} `, h('button', { onclick: () => go(st.surface, a.detail) }, 'öffnen'),
          h('button', { onclick: () => { a.detail = null; touch(); renderAll(); } }, 'lösen')]
        : h('em', { class: 'muted' }, 'Kein Detail – Pfeil markiert lassen und Thumbnail anklicken')) : null));
  });
}

function select(id) {
  st.sel = id;
  document.querySelectorAll('#side .arrow').forEach((r) => r.classList.toggle('sel', r.dataset.id === id));
  renderSvg();
}

/* ---------- editor ---------- */
function renderStage() {
  const c = $('#canvas');
  c.replaceChildren();
  svg = null;
  const im = curImg();
  if (!im) { c.append(h('p', { class: 'muted' }, 'Keine Bilder in dieser Fläche. Auf der Raumliste einen Ordner hochladen.')); return; }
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
    const sel = a.id === st.sel;
    const col = sel ? '#06f' : '#e00';
    const [x1, y1] = px(a.from), [x2, y2] = px(a.to);
    const ang = Math.atan2(y2 - y1, x2 - x1), L = 7 * u, W = 3 * u;
    const bx = x2 - L * Math.cos(ang), by = y2 - L * Math.sin(ang);
    const head = `${x2},${y2} ${bx - W * Math.sin(ang)},${by + W * Math.cos(ang)} ${bx + W * Math.sin(ang)},${by - W * Math.cos(ang)}`;
    const g = sv('g', { 'data-id': a.id });
    g.append(
      sv('line', { x1, y1, x2: bx, y2: by, stroke: '#fff', 'stroke-width': 3.6 * u, 'stroke-linecap': 'round' }),
      sv('polygon', { points: head, fill: '#fff', stroke: '#fff', 'stroke-width': 1.6 * u, 'stroke-linejoin': 'round' }),
      sv('line', { x1, y1, x2: bx, y2: by, stroke: col, 'stroke-width': 1.6 * u }),
      sv('polygon', { points: head, fill: col }),
    );
    const tip = sv('circle', { cx: x2, cy: y2, r: 4 * u, fill: 'transparent', 'data-end': 'to' });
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
    const a = isOv() ? { id: rid(), from: p, to: p, detail: null, label: '' } : { id: rid(), from: p, to: p, label: '' };
    arrowsW().push(a);
    st.sel = a.id;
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
  if (d.created) {
    if (!a || Math.hypot(a.to[0] - a.from[0], a.to[1] - a.from[1]) < 0.01) {
      if (a) list.splice(list.indexOf(a), 1);
      st.sel = null;
      renderAll();
      return;
    }
    touch();
    renderAll();
    document.querySelector('#side .arrow.sel input')?.focus();
  } else if (d.moved) touch();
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
  } else if (/^[1-6]$/.test(e.key)) go(SURFACES[+e.key - 1]);
  else if (e.key === 'Escape') { st.sel = null; markDeselect(); }
  else if (e.key === 'Delete' && st.sel) {
    const l = arrowsW();
    l.splice(l.findIndex((a) => a.id === st.sel), 1);
    st.sel = null; touch(); renderAll();
  }
});
function markDeselect() { select(null); }

/* ---------- routing ---------- */
async function route() {
  if (st?.dirty) await save();
  const m = location.hash.match(/^#\/r\/([^/]+)(?:\/([^/]+)(?:\/(.+))?)?$/);
  if (m) openRoom(decodeURIComponent(m[1]), m[2], m[3] && decodeURIComponent(m[3]));
  else showList();
}
addEventListener('hashchange', route);
route();
