// DCS Tablet Kneeboard: the tablet side. Plain JS, no build step.
'use strict';

const $ = s => document.querySelector(s);
const h = s => String(s ?? '').replace(/[&<>"]/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[c]));
const store = {
  get: (k, d) => { try { const v = localStorage.getItem(k); return v === null ? d : JSON.parse(v); } catch { return d; } },
  set: (k, v) => { try { localStorage.setItem(k, JSON.stringify(v)); } catch { toast('Tablet storage is full: clear some drawings.'); } },
};

const S = {
  state: null, gen: 0, sections: [], sec: 0, page: 0, missionKey: undefined,
  miz: store.get('miz', ''), unit: store.get('unit', 0), map: store.get('map', 'auto'),
  theme: store.get('theme', 'day'), fs: store.get('fs', 18), fit: store.get('fit', false),
  pen: false, color: store.get('color', '#c0182a'), penSeen: false,
};

// ------------------------------------------------------------------ data

async function load(fromEvent) {
  let st;
  try {
    const q = new URLSearchParams({ miz: S.miz, unit: S.unit, map: S.map });
    st = await (await fetch('/api/state?' + q)).json();
  } catch {
    toast('The PC is not reachable. Is dcs-tablet-kneeboard running?');
    return;
  }
  if (st.error && S.miz && !st.mission) { S.miz = ''; store.set('miz', ''); return load(fromEvent); }
  S.state = st;
  S.gen = st.generation;
  const notes = { id: 'notes', title: 'Notes', pages: [1, 2, 3, 4].map(n => ({ title: 'Notes ' + n, kind: 'notes', key: 'notes:' + n })) };
  S.sections = [...st.sections, notes];

  const key = st.mission ? st.mission.key : null;
  const newMission = S.missionKey !== undefined && key !== S.missionKey;
  S.missionKey = key;
  if (newMission && key) {
    S.sec = 0; S.page = 0;
    if (fromEvent && !st.preview) toast('New mission: ' + st.mission.title);
  } else {
    restorePosition();
  }
  drawer();
  render();
}

function restorePosition() {
  const pos = store.get('pos', null);
  if (!pos) return;
  const s = S.sections.findIndex(x => x.id === pos.sec);
  if (s < 0) return;
  S.sec = s;
  const p = S.sections[s].pages.findIndex(x => x.key === pos.key);
  S.page = p < 0 ? Math.min(S.page, S.sections[s].pages.length - 1) : p;
}

async function follow() {
  // Long poll: the PC answers when a mission loads or kneeboard files change.
  for (;;) {
    try {
      const r = await fetch('/api/wait?gen=' + S.gen);
      const j = await r.json();
      if (j.generation !== S.gen) await load(true);
    } catch {
      await new Promise(r => setTimeout(r, 5000));
    }
  }
}

// ------------------------------------------------------------------ pages

const sect = (title, body) => body ? `<section><h2>${h(title)}</h2>${body}</section>` : '';
const doc = (title, sub, body) => `<div class="doc"><header><h1>${h(title)}</h1><p>${h(sub)}</p></header>${body}</div>`;
const table = (cols, rows, cls = () => '') => rows.length ? `<table><tr>${cols.map(c => `<th>${h(c[0])}</th>`).join('')}</tr>${rows.map((r, i) => `<tr class="${cls(i)}">${cols.map((c, j) => `<td class="${c[1] || ''}">${h(r[j])}</td>`).join('')}</tr>`).join('')}</table>` : '';
const prose = t => t ? `<p class="prose">${h(t)}</p>` : '';

function briefing(m) {
  let you = '';
  if (m.callsign || m.flight) {
    you = `<p class="big">${h([m.callsign, m.flight, m.aircraft].filter(Boolean).join('   '))}</p>`;
    if (m.group_freq) you += `<p>Flight frequency <b>${h(m.group_freq)}</b></p>`;
    if (m.members.length > 1) you += table([['#', 'n'], ['CALLSIGN'], ['PILOT']], m.members.map((w, i) => [i + 1, w.callsign, w.name]), i => m.members[i].you ? 'you' : '');
    you += m.loadout.map(l => `<p>${h(l)}</p>`).join('');
  }
  return doc(m.title, [m.theatre, m.when].filter(Boolean).join('  •  '),
    sect('Your flight', you) + sect('Weather', m.weather.map(l => `<p>${h(l)}</p>`).join('')) +
    sect('Situation', prose(m.situation)) + sect('Task', prose(m.task)));
}

function plan(m) {
  const rows = m.waypoints.map(w => [w.num, w.name || w.kind, w.alt || w.kind, w.speed, w.hdg, w.dist, w.eta, w.bull]);
  return doc('Flight plan', `${m.callsign || m.flight}  •  total ${m.total}  •  headings °True  •  * = time locked`,
    `<section>${table([['WP', 'n'], ['NAME'], ['ALT ft', 'n'], ['KT', 'n'], ['HDG', 'n'], ['NM', 'n'], ['TIME'], ['BULL']], rows)}</section>`);
}

function radios(m) {
  const presets = m.presets.map(p => sect(p.name + ' presets', table([['CH', 'n'], ['MHz', 'n'], ['USE']], p.channels.map(c => [c.ch, c.freq, c.use])))).join('');
  return doc('Radios', [m.callsign || m.flight, m.aircraft].filter(Boolean).join('  •  '),
    `<div class="grid">${presets}</div>` +
    sect('Support', table([['ROLE'], ['NAME'], ['MHz', 'n'], ['NAV']], m.assets.map(a => [a.role, a.name, a.freq, a.nav]))) +
    sect('Departure and arrival', table([['ROLE'], ['NAME'], ['TOWER'], ['NAV']], m.places.map(a => [a.role, a.name, a.tower, a.nav]))) +
    (m.presets.length || m.assets.length ? '' : '<section><p class="muted">No radio data in this mission.</p></section>'));
}

function airfields(m) {
  return doc('Airfields', m.theatre + '  •  tower UHF / VHF  •  runway headings °True',
    `<section>${table([['NAME'], ['TOWER'], ['NAV']], m.airfields.map(a => [a.name, a.tower.join(' / '), a.nav.join(', ')]))}</section>`);
}

function current() {
  const s = S.sections[S.sec];
  return s && s.pages[S.page];
}

function render() {
  const tabs = $('#tabs');
  tabs.innerHTML = S.sections.map((s, i) => `<button class="${i === S.sec ? 'on' : ''}" data-i="${i}">${h(s.title)}</button>`).join('');
  tabs.querySelector('.on')?.scrollIntoView({ inline: 'nearest', block: 'nearest' });
  const s = S.sections[S.sec];
  const p = current();
  $('#pos').textContent = s ? `${S.page + 1}/${s.pages.length}` : '';
  const page = $('#page');
  const m = S.state && S.state.mission;
  document.body.classList.toggle('fit', !!(S.fit && p && p.kind === 'image'));
  if (!p) {
    page.innerHTML = `<div class="empty">${S.state && S.state.error ? h(S.state.error) : 'No mission yet. Start one in DCS: its briefing, flight plan and radios appear here.<br><br>Or open ☰ to pre-brief a campaign mission.'}</div>`;
  } else if (p.kind === 'image') {
    page.innerHTML = `<img alt="${h(p.title)}" src="${h(p.src)}">`;
    page.querySelector('img').addEventListener('load', sizeInk);
  } else if (p.kind === 'notes') {
    page.innerHTML = '<div class="notes"><p>Tap ✎ to write.</p></div>';
  } else if (m) {
    page.innerHTML = ({ briefing, plan, radios, airfields })[p.kind](m);
  }
  if (p) store.set('pos', { sec: s.id, key: p.key });
  $('#view').scrollTo(0, 0);
  banner();
  sizeInk();
}

function go(sec, page) {
  S.sec = sec; S.page = page;
  render();
}

function step(d) {
  const s = S.sections[S.sec];
  if (!s) return;
  let { sec, page } = S;
  page += d;
  if (page >= s.pages.length) {
    if (sec + 1 >= S.sections.length) return;
    sec++; page = 0;
  } else if (page < 0) {
    if (sec === 0) return;
    sec--; page = S.sections[sec].pages.length - 1;
  }
  go(sec, page);
}

function banner() {
  const b = $('#banner');
  const st = S.state;
  if (st && st.preview && st.mission) {
    b.hidden = false;
    b.innerHTML = `<span>Pre-brief: ${h(st.mission.title)}</span><button id="bannerlive">Back to the live mission</button>`;
    $('#bannerlive').onclick = goLive;
  } else b.hidden = true;
}

function goLive() {
  S.miz = ''; store.set('miz', '');
  S.missionKey = undefined;
  load().then(() => go(0, 0));
}

// ------------------------------------------------------------------ ink

const ink = $('#ink');
const ctx = ink.getContext('2d');
let strokes = [], drawing = null, inkKey = null;

function sizeInk() {
  const p = current();
  inkKey = p ? 'ink:' + p.key : null;
  strokes = inkKey ? store.get(inkKey, []) : [];
  const sheet = $('#sheet');
  const notes = sheet.querySelector('.notes');
  if (notes) {
    const w = sheet.offsetWidth;
    const lowest = strokes.reduce((m, s) => Math.max(m, ...s.p.map(q => q[1])), 0) * w;
    notes.style.height = Math.max($('#view').clientHeight * 1.5, lowest + 400) + 'px';
  }
  const w = sheet.offsetWidth, ht = sheet.offsetHeight, dpr = devicePixelRatio || 1;
  ink.style.width = w + 'px'; ink.style.height = ht + 'px';
  ink.width = Math.round(w * dpr); ink.height = Math.round(ht * dpr);
  redraw();
}

function redraw() {
  const w = ink.width;
  ctx.setTransform(1, 0, 0, 1, 0, 0);
  ctx.clearRect(0, 0, ink.width, ink.height);
  ctx.setTransform(w, 0, 0, w, 0, 0); // stored points are fractions of the page width
  for (const s of strokes) line(s, 0);
}

function line(s, from) {
  ctx.lineCap = 'round'; ctx.lineJoin = 'round'; ctx.strokeStyle = s.c;
  for (let i = Math.max(1, from); i < s.p.length; i++) {
    const a = s.p[i - 1], b = s.p[i];
    ctx.lineWidth = s.w * (0.5 + (b[2] ?? 0.5));
    ctx.beginPath(); ctx.moveTo(a[0], a[1]); ctx.lineTo(b[0], b[1]); ctx.stroke();
  }
  if (s.p.length === 1) { const a = s.p[0]; ctx.fillStyle = s.c; ctx.beginPath(); ctx.arc(a[0], a[1], s.w / 2, 0, 7); ctx.fill(); }
}

function point(e) {
  const r = ink.getBoundingClientRect();
  const pr = e.pointerType === 'pen' && e.pressure > 0 ? e.pressure : 0.5;
  return [+((e.clientX - r.left) / r.width).toFixed(5), +((e.clientY - r.top) / r.width).toFixed(5), +pr.toFixed(2)];
}

ink.addEventListener('pointerdown', e => {
  if (!S.pen || !inkKey) return;
  if (e.pointerType === 'pen') S.penSeen = true;
  else if (S.penSeen && e.pointerType === 'touch') return; // palm rejection once a stylus was used
  ink.setPointerCapture(e.pointerId);
  drawing = { id: e.pointerId, s: { c: S.color, w: 3 / ink.getBoundingClientRect().width, p: [point(e)] } };
  line(drawing.s, 0);
});
ink.addEventListener('pointermove', e => {
  if (!drawing || e.pointerId !== drawing.id) return;
  const n = drawing.s.p.length;
  for (const c of (e.getCoalescedEvents ? e.getCoalescedEvents() : [e])) drawing.s.p.push(point(c));
  line(drawing.s, n);
});
const endStroke = e => {
  if (!drawing || e.pointerId !== drawing.id) return;
  strokes.push(drawing.s); drawing = null;
  store.set(inkKey, strokes);
};
ink.addEventListener('pointerup', endStroke);
ink.addEventListener('pointercancel', endStroke);

function setPen(on) {
  S.pen = on;
  document.body.classList.toggle('pen', on);
  $('#penbtn').classList.toggle('on', on);
  $('#pentools').hidden = !on;
  document.querySelectorAll('#pentools .sw').forEach(b => b.classList.toggle('on', b.dataset.color === S.color));
}

// ------------------------------------------------------------------ drawer

function drawer() {
  const st = S.state, m = st && st.mission;
  const box = $('#slotbox'), sel = $('#slot');
  if (m && m.slots.length > 1) {
    box.hidden = false;
    sel.innerHTML = m.slots.map(s => `<option value="${s.unit}" ${s.unit === m.unit ? 'selected' : ''}>${h(s.label)}</option>`).join('');
  } else box.hidden = true;
  $('#liveinfo').textContent = !st ? '' : st.preview ? 'Pre-briefing a mission file (not the one in DCS).'
    : m ? `In DCS: ${m.title}` : 'No mission loaded in DCS yet.';
  $('#golive').hidden = !(st && st.preview);

  // Charts follow the mission's map; the tablet can pick another one.
  const maps = (st && st.maps) || [];
  const theatre = m && m.theatre;
  $('#mapbox').hidden = !maps.length;
  const auto = theatre ? `Auto: mission map (${theatre}${st.map_missing ? ', not installed' : ''})` : 'Auto: mission map';
  $('#map').innerHTML = `<option value="auto">${h(auto)}</option>` +
    maps.map(x => `<option value="${h(x.id)}" ${x.id === S.map ? 'selected' : ''}>${h(x.name)}</option>`).join('');
}

// ------------------------------------------------------------------ finder

function finder() {
  const words = $('#q').value.toLowerCase().split(/\s+/).filter(Boolean);
  const esc = w => w.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  const re = words.length ? new RegExp('(' + words.map(esc).join('|') + ')', 'ig') : null;
  const mark = t => re ? t.split(re).map((x, i) => i % 2 ? `<mark>${h(x)}</mark>` : h(x)).join('') : h(t);
  let html = '';
  S.sections.forEach((s, si) => {
    const hits = s.pages.map((p, pi) => ({ p, pi })).filter(({ p }) => {
      const hay = (s.title + ' ' + p.title).toLowerCase();
      return words.every(w => hay.includes(w));
    });
    if (!hits.length) return;
    html += `<h4>${h(s.title)}</h4>` + hits.map(({ p, pi }) =>
      `<button class="m ${si === S.sec && pi === S.page ? 'on' : ''}" data-s="${si}" data-p="${pi}">${mark(p.title)}</button>`).join('');
  });
  $('#results').innerHTML = html || '<p class="hint">No page matches.</p>';
}

function openFinder() {
  $('#drawer').hidden = true;
  $('#finder').hidden = false;
  $('#q').value = '';
  finder();
  $('#finder').scrollTo(0, 0);
}

async function missions() {
  const box = $('#missions');
  try {
    const j = await (await fetch('/api/missions')).json();
    if (!j.groups.length) { box.innerHTML = '<p class="hint">No campaign found.</p>'; return; }
    box.innerHTML = j.groups.map(g => `<details><summary>${h(g.name)} <span class="hint">(${g.missions.length})</span></summary>${g.missions.map(x => `<button class="m" data-path="${h(x.path)}">${h(x.title)}</button>`).join('')}</details>`).join('');
  } catch { box.textContent = 'The PC is not reachable.'; }
}

// ------------------------------------------------------------------ controls

const THEMES = { day: '☀', night: '☾', red: '●' };
function setTheme(t) {
  S.theme = t; store.set('theme', t);
  document.body.classList.remove('day', 'night', 'red');
  document.body.classList.add(t);
  $('#themebtn').textContent = THEMES[t];
}
function setFs(v) {
  S.fs = Math.max(12, Math.min(32, v)); store.set('fs', S.fs);
  document.documentElement.style.setProperty('--fs', S.fs + 'px');
  sizeInk();
}
function setFit(v) {
  S.fit = v; store.set('fit', v);
  $('#fitbtn').textContent = v ? 'Fit: page' : 'Fit: width';
  render();
}

let toastTimer;
function toast(msg) {
  const t = $('#toast');
  t.textContent = msg; t.hidden = false;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => { t.hidden = true; }, 4000);
}

let wake = null;
async function keepAwake() {
  if (!('wakeLock' in navigator)) { $('#wakehint').hidden = false; return; }
  try { if (!wake || wake.released) wake = await navigator.wakeLock.request('screen'); } catch { $('#wakehint').hidden = false; }
}

$('#tabs').addEventListener('click', e => { const b = e.target.closest('button'); if (b) go(+b.dataset.i, 0); });
$('#prev').onclick = () => step(-1);
$('#next').onclick = () => step(1);
$('#penbtn').onclick = () => setPen(!S.pen);
$('#findbtn').onclick = () => ($('#finder').hidden ? openFinder() : ($('#finder').hidden = true));
$('#closefinder').onclick = () => { $('#finder').hidden = true; };
$('#q').addEventListener('input', finder);
$('#q').addEventListener('keydown', e => { if (e.key === 'Enter') $('#results .m')?.click(); });
$('#results').addEventListener('click', e => {
  const b = e.target.closest('.m');
  if (!b) return;
  $('#finder').hidden = true;
  go(+b.dataset.s, +b.dataset.p);
});
$('#map').onchange = e => { S.map = e.target.value; store.set('map', S.map); load(); };
$('#pendone').onclick = () => setPen(false);
$('#themebtn').onclick = () => setTheme({ day: 'night', night: 'red', red: 'day' }[S.theme]);
$('#menubtn').onclick = () => { $('#finder').hidden = true; $('#drawer').hidden = false; missions(); };
$('#closedrawer').onclick = () => { $('#drawer').hidden = true; };
$('#fullscreen').onclick = () => { document.fullscreenElement ? document.exitFullscreen() : document.documentElement.requestFullscreen?.().catch(() => {}); };
$('#smaller').onclick = () => setFs(S.fs - 2);
$('#bigger').onclick = () => setFs(S.fs + 2);
$('#fitbtn').onclick = () => setFit(!S.fit);
$('#golive').onclick = () => { $('#drawer').hidden = true; goLive(); };
$('#slot').onchange = e => { S.unit = +e.target.value; store.set('unit', S.unit); load(); };
$('#missions').addEventListener('click', e => {
  const b = e.target.closest('.m');
  if (!b) return;
  S.miz = b.dataset.path; store.set('miz', S.miz);
  $('#drawer').hidden = true;
  S.missionKey = undefined;
  load().then(() => go(0, 0));
});
$('#undo').onclick = () => { strokes.pop(); store.set(inkKey, strokes); redraw(); };
$('#clear').onclick = () => { if (strokes.length && confirm('Clear the drawing on this page?')) { strokes = []; localStorage.removeItem(inkKey); redraw(); } };
document.querySelectorAll('#pentools .sw').forEach(b => b.onclick = () => { S.color = b.dataset.color; store.set('color', S.color); setPen(true); });
$('#page').addEventListener('dblclick', e => { if (e.target.tagName === 'IMG' && !S.pen) setFit(!S.fit); });

// Swipe left/right to turn pages (not while drawing or zoomed in).
let touch = null;
$('#view').addEventListener('touchstart', e => {
  touch = (!S.pen && e.touches.length === 1) ? { x: e.touches[0].clientX, y: e.touches[0].clientY, t: Date.now() } : null;
}, { passive: true });
$('#view').addEventListener('touchend', e => {
  if (!touch || e.changedTouches.length !== 1) return;
  const dx = e.changedTouches[0].clientX - touch.x, dy = e.changedTouches[0].clientY - touch.y;
  const v = $('#view');
  const zoomed = (window.visualViewport && visualViewport.scale > 1.05) || v.scrollWidth > v.clientWidth + 2;
  if (!zoomed && Math.abs(dx) > 70 && Math.abs(dy) < Math.abs(dx) * 0.6 && Date.now() - touch.t < 700) step(dx < 0 ? 1 : -1);
  touch = null;
});
document.addEventListener('keydown', e => {
  if (e.target.tagName === 'INPUT') return;
  if (e.key === 'ArrowRight' || e.key === 'PageDown') step(1);
  if (e.key === 'ArrowLeft' || e.key === 'PageUp') step(-1);
});
document.addEventListener('visibilitychange', () => { if (!document.hidden) { load(); keepAwake(); } });
document.addEventListener('click', keepAwake, { once: true });
addEventListener('resize', () => sizeInk());

setTheme(S.theme);
setFs(S.fs);
$('#fitbtn').textContent = S.fit ? 'Fit: page' : 'Fit: width';
load().then(follow);
