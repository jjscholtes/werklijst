// Werklijst: hoofdscherm. Gewone JavaScript, geen build-stap nodig.
'use strict';

const invoke = (cmd, args) => window.__TAURI__.core.invoke(cmd, args);

const MONTHS = ['jan', 'feb', 'mrt', 'apr', 'mei', 'jun', 'jul', 'aug', 'sep', 'okt', 'nov', 'dec'];
const DAYS = ['zondag', 'maandag', 'dinsdag', 'woensdag', 'donderdag', 'vrijdag', 'zaterdag'];
const GROUP_COLORS = ['#60A5FA', '#F472B6', '#2DD4BF', '#A78BFA', '#FB923C', '#4ADE80', '#F87171'];
const CHECK = '<svg width="11" height="11" viewBox="0 0 12 12" aria-hidden="true"><path d="M2.5 6.2l2.3 2.3 4.7-5" fill="none" stroke="#0E0F11" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/></svg>';

const state = {
  snap: null,
  view: null,          // 'inbox' | 'gepland' | 'todo' (alles) | 'label:<naam>'
  active: null,        // id van het opengeklapte item
  draft: '',           // nieuwe stap
  noteDraft: '',
  repeatDraft: '',
  newItem: '',
  newLabel: null,      // null = niet aan het typen
  editingTitle: null,  // item-id
  titleDraft: '',
  propEdits: {},       // voorstel-id -> aangepaste tekst
  armedDelete: null,   // item-id waarvoor "verwijderen" één keer is geklikt
  query: '',
  weekOffset: 0,       // 0 = deze week, -1 = vorige
  week: null,          // weekoverzicht van de server
  archiveQuery: '',
};

// ---------- hulpjes ----------

const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
const parseIso = (iso) => { const [y, m, d] = iso.split('-').map(Number); return new Date(y, m - 1, d); };
const short = (iso) => { const d = parseIso(iso); return `${d.getDate()} ${MONTHS[d.getMonth()]}`; };
const dayDiff = (iso) => Math.round((parseIso(iso) - parseIso(state.snap.today)) / 864e5);
function dueLabel(iso) {
  const n = dayDiff(iso);
  if (n === 0) return 'vandaag';
  if (n === 1) return 'morgen';
  if (n > 1 && n < 7) return DAYS[parseIso(iso).getDay()].slice(0, 2) + ' ' + short(iso);
  return short(iso);
}
const OVERVIEW = 'To Do';
const labelColor = (name) => {
  const i = state.snap.labels.findIndex((l) => l.name.toLowerCase() === String(name).toLowerCase());
  return GROUP_COLORS[(i < 0 ? 0 : i) % GROUP_COLORS.length];
};
// Het label van de huidige weergave, of null bij To Do / Inbox / Gepland.
const viewLabel = () => (state.view?.startsWith('label:') ? state.view.slice(6) : null);
const hasLabel = (it, name) => it.labels.some((l) => l.toLowerCase() === name.toLowerCase());
const inView = (it) => { const l = viewLabel(); return !l || hasLabel(it, l); };
const labelChip = (name) => `<span class="lchip" style="--c:${labelColor(name)}">${esc(name)}</span>`;

let toastTimer;
function toast(msg, err) {
  const el = document.getElementById('toast');
  el.className = 'toast' + (err ? ' err' : '');
  el.textContent = msg;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => { el.className = ''; el.textContent = ''; }, 2600);
}

async function call(cmd, args) {
  try {
    const out = await invoke(cmd, args);
    await refresh();
    return out;
  } catch (e) {
    toast(String(e), true);
    throw e;
  }
}

async function refresh() {
  state.snap = await invoke('snapshot');
  if (!state.view) state.view = state.snap.inbox.length ? 'inbox' : 'todo';
  // Label weg (bijv. verwijderd)? Terug naar het overzicht.
  const l = viewLabel();
  if (l && !state.snap.labels.some((x) => x.name.toLowerCase() === l.toLowerCase())) state.view = 'todo';
  if (state.view === 'week') await loadWeek();
  render();
}

async function loadWeek() {
  try { state.week = await invoke('week_summary', { offset: state.weekOffset }); } catch (e) { toast(String(e), true); }
}

// ---------- afgeleide lijsten ----------

// Eerstvolgende datum van een item: een open stap met datum, of de volgende keer van een terugkerend item.
function openDated(item) {
  const dates = item.steps.filter((s) => !s.done && s.due).map((s) => s.due);
  if (item.next_on && !item.done) dates.push(item.next_on);
  return dates.sort()[0];
}
function dateChip(iso) {
  const n = dayDiff(iso);
  return `<span class="chip${n < 0 ? ' late' : ''}">${dueLabel(iso)}</span>`;
}

// Afgevinkte items blijven tot en met de vrijdag na het afvinken in de lijst staan (onderaan),
// daarna staan ze alleen nog in het Archief.
function archived(it) {
  if (!it.done || !it.done_on) return false;
  const d = parseIso(it.done_on);
  const friday = new Date(d); friday.setDate(d.getDate() + ((5 - d.getDay() + 7) % 7));
  return parseIso(state.snap.today) > friday;
}
const matchesQuery = (i, q) => i.title.toLowerCase().includes(q)
  || i.steps.some((s) => s.text.toLowerCase().includes(q))
  || i.notes.some((n) => n.text.toLowerCase().includes(q))
  || i.labels.some((l) => l.toLowerCase().includes(q));

function visibleItems() {
  const { items } = state.snap;
  const q = state.query.trim().toLowerCase();
  if (q) {
    return items.filter((i) => matchesQuery(i, q));
  }
  if (state.view === 'archief') {
    const aq = state.archiveQuery.trim().toLowerCase();
    return items.filter((i) => i.done && (!aq || matchesQuery(i, aq)))
      .sort((a, b) => (b.done_on ?? '').localeCompare(a.done_on ?? '') || b.id - a.id);
  }
  if (state.view === 'gepland') {
    return items.filter((i) => !i.done && openDated(i)).sort((a, b) => openDated(a).localeCompare(openDated(b)));
  }
  // Open items eerst, afgevinkte (van deze werkweek) onderaan; nieuwste afgevinkt bovenaan in dat deel.
  const open = items.filter((i) => inView(i) && !i.done);
  const done = items.filter((i) => inView(i) && i.done && !archived(i))
    .sort((a, b) => (b.done_on ?? '').localeCompare(a.done_on ?? ''));
  return [...open, ...done];
}

// ---------- weergave ----------

function render() {
  if (!state.snap) return;
  // Focus en cursor bewaren over een nieuwe weergave heen.
  const f = document.activeElement;
  const key = f?.dataset?.key;
  const sel = key && 'selectionStart' in f ? [f.selectionStart, f.selectionEnd] : null;

  document.getElementById('side').innerHTML = sidebar();
  document.getElementById('app').innerHTML = header() + ((state.query ? list() : state.view === 'inbox' ? inbox() : state.view === 'week' ? weekView() : list()));

  if (key) {
    const el = document.querySelector(`[data-key="${key}"]`);
    if (el) { el.focus(); if (sel && el.setSelectionRange) el.setSelectionRange(...sel); }
  }
}

function header() {
  const { snap } = state;
  const today = parseIso(snap.today);
  const dated = snap.items.filter((i) => !i.done && openDated(i)).length;
  let title = state.view === 'inbox' ? 'Inbox' : state.view === 'gepland' ? 'Gepland' : state.view === 'week' ? 'Week' : state.view === 'archief' ? 'Archief' : (viewLabel() ?? OVERVIEW);
  let sub;
  if (state.query) { title = 'Zoeken'; sub = `Resultaten voor “${esc(state.query)}”`; }
  else if (state.view === 'inbox') sub = snap.inbox.length ? `${snap.inbox.length} voorstel${snap.inbox.length > 1 ? 'len' : ''} van Claude wachten op jouw akkoord` : 'Niets te keuren';
  else if (state.view === 'archief') sub = 'Alle afgeronde items, nieuwste bovenaan. Vink uit om een item terug te zetten.';
  else if (state.view === 'week') sub = state.week ? `Week ${state.week.week} · ${short(state.week.from)} – ${short(state.week.to)} · wat je hebt afgerond en bijgewerkt` : '';
  else if (state.view === 'gepland') sub = 'Open stappen met een datum en terugkerende items, eerstvolgende bovenaan';
  else {
    const its = snap.items.filter(inView);
    sub = `${viewLabel() ? 'Filter op label · ' : 'Alle items · '}${its.filter((i) => !i.done).length} open · ${its.filter((i) => !i.done && openDated(i)).length} met een datum`;
  }

  return `
  <div class="hero">
    <span class="eyebrow">${DAYS[today.getDay()]} ${today.getDate()} ${MONTHS[today.getMonth()]}</span>
    <h1>${esc(title)}</h1>
    <span class="sub">${sub}</span>
  </div>`;
}

function sidebar() {
  const { snap } = state;
  const dated = snap.items.filter((i) => !i.done && openDated(i)).length;
  const addLabel = state.newLabel === null
    ? '<button class="side-add" data-action="start-label" title="Nieuw label" aria-label="Nieuw label">+</button>'
    : '';
  const labelInput = state.newLabel === null ? ''
    : `<input class="side-input" data-key="new-label" data-bind="newLabel" placeholder="Naam label…" value="${esc(state.newLabel)}" autofocus>`;
  return `
  <div class="brand"><span class="logo">${CHECK.replace('11', '14').replace('11', '14')}</span>Werklijst</div>
  <button class="new-btn" data-action="new-item"><span>+ Nieuw item</span><kbd>⌘N</kbd></button>
  <input class="search" type="search" data-key="search" data-bind="query" placeholder="Zoeken…  ⌘K" value="${esc(state.query)}">
  <nav class="side-nav">
    ${navItem('inbox', 'Inbox', snap.inbox.length, '#F2B544', snap.inbox.length > 0, true)}
    ${navItem('gepland', 'Gepland', dated, '#F2B544', false, true)}
    ${navItem('week', 'Week', snap.done_this_week ?? '', '#4ADE80', false, true)}
    ${navItem('archief', 'Archief', snap.items.filter((i) => i.done).length, '#8B8D94', false, true)}
  </nav>
  <nav class="side-nav">
    ${navItem('todo', OVERVIEW, snap.open_count, '#E8E6E1')}
    <div class="side-head"><span>Labels</span>${addLabel}</div>
    ${snap.labels.map((l) => navItem('label:' + l.name, l.name, l.open_count, labelColor(l.name))).join('')}
    ${labelInput}
    ${!snap.labels.length && state.newLabel === null ? '<span class="side-empty">Nog geen labels</span>' : ''}
  </nav>
  <div class="side-foot">Snel toevoegen <kbd>⌘⇧␣</kbd></div>`;
}

function navItem(view, label, count, color, hot, square) {
  const on = state.view === view && !state.query;
  return `<button class="nav-item${on ? ' on' : ''}" data-action="view" data-view="${esc(view)}">
    <span class="dot" style="background:${color};${square ? 'border-radius:2px' : ''}"></span><span class="nav-label">${esc(label)}</span>
    <span class="count${hot ? ' hot' : ''}">${count}</span></button>`;
}

function list() {
  const items = visibleItems();
  const canAdd = !state.query && state.view !== 'gepland' && state.view !== 'archief';
  let html = '';
  if (state.view === 'archief' && !state.query) {
    html += `<input class="search archive-search" type="search" data-key="archive-search" data-bind="archiveQuery" placeholder="Zoek in afgeronde items, stappen en notities…" value="${esc(state.archiveQuery)}">`;
  }
  html += '<div class="list">';
  if (!items.length && !canAdd) html += `<div class="empty">${state.view === 'archief' && !state.archiveQuery ? 'Nog niets afgerond.' : 'Niets gevonden.'}</div>`;
  const splitDone = state.view !== 'archief' && !state.query;
  const openItems = splitDone ? items.filter((i) => !i.done) : items;
  const doneItems = splitDone ? items.filter((i) => i.done) : [];
  html += openItems.map(itemHtml).join('');
  if (canAdd) {
    html += `<label class="new-item"><span class="plus">+</span>
      <input data-key="new-item" data-bind="newItem" placeholder="${viewLabel() ? `Nieuw item met label ${esc(viewLabel())}…` : 'Nieuw item…'}   eindig met “elke di” voor terugkerend" value="${esc(state.newItem)}"></label>`;
  }
  if (doneItems.length) {
    html += '<div class="done-divider"><span>Afgerond deze week</span><span class="mono">gaat na vrijdag naar het Archief</span></div>';
    html += doneItems.map(itemHtml).join('');
  }
  html += '</div>';
  return state.view === 'archief' ? `<div class="archive">${html}</div>` : html;
}

function itemHtml(it) {
  const act = state.active === it.id;
  const total = it.steps.length;
  const doneN = it.steps.filter((s) => s.done).length;
  const cls = ['item', it.done && 'done', act && 'active'].filter(Boolean).join(' ');
  const title = state.editingTitle === it.id
    ? `<input class="title-input" data-key="title-${it.id}" data-bind="titleDraft" value="${esc(state.titleDraft)}">`
    : `<button class="title editable" data-action="edit-title" data-id="${it.id}" title="Klik om te wijzigen">${esc(it.title)}</button><span class="grow-fill"></span>`;

  let html = `<div class="${cls}">
    <div class="row" data-action="open" data-id="${it.id}">
      <span class="num">#${it.id}</span>
      <button class="check${it.done ? ' on' : ''}" aria-label="Item afvinken" data-action="item-done" data-id="${it.id}" data-done="${it.done}">${CHECK}</button>
      ${title}
      ${it.done && it.done_on ? `<span class="chip quiet">klaar ${short(it.done_on)}</span>` : ''}
      ${it.repeat ? `<span class="rchip" title="Terugkerend">↻ ${esc(it.repeat)}</span>${dateChip(it.next_on)}` : ''}
      ${it.labels.filter((l) => !viewLabel() || l.toLowerCase() !== viewLabel().toLowerCase()).map(labelChip).join('')}
      ${it.notes.length ? '<svg width="14" height="14" viewBox="0 0 16 16" role="img" aria-label="Heeft notities"><path d="M3 2.5h7l3 3v8H3z" fill="none" stroke="#8B8D94" stroke-width="1.3" stroke-linejoin="round"/><path d="M5.5 8h5M5.5 10.5h3.5" stroke="#8B8D94" stroke-width="1.3" stroke-linecap="round"/></svg>' : ''}
      ${total ? `<span class="progress"><span class="bar"><span style="width:${Math.round(doneN / total * 100)}%"></span></span><span class="mono">${doneN}/${total}</span></span>` : ''}
      ${act ? '' : `<button class="icon-btn" aria-label="Openen" data-action="open" data-id="${it.id}">+</button>`}
    </div>`;

  if (!act && it.notes.length) {
    html += `<div class="note-preview"><span class="mono">${short(it.notes[0].written_on)}</span>${esc(it.notes[0].text.split('\n')[0])}</div>`;
  }
  if (total) {
    html += '<div class="steps">' + it.steps.map((s) => stepHtml(s)).join('') + '</div>';
  }
  if (act) html += panelHtml(it);
  return html + '</div>';
}

function stepHtml(s) {
  let chip = '';
  if (s.done && s.done_on) chip = `<span class="chip quiet">${short(s.done_on)}</span>`;
  else if (!s.done && s.due) chip = `<span class="chip${dayDiff(s.due) < 0 ? ' late' : ''}">${dueLabel(s.due)}</span>`;
  return `<div class="step${s.done ? ' done' : ''}">
    <button class="check sq${s.done ? ' on' : ''}" aria-label="Stap afvinken" data-action="step-done" data-id="${s.id}" data-done="${s.done}">${CHECK.replace(/11/g, '9')}</button>
    <span class="step-text">${esc(s.text)}</span>
    ${s.source === 'claude' ? '<span class="tag-claude">Claude</span>' : ''}
    ${chip}
    <button class="x" aria-label="Stap verwijderen" data-action="del-step" data-id="${s.id}">✕</button>
  </div>`;
}

function panelHtml(it) {
  const labels = state.snap.labels.map((l) => {
    const on = hasLabel(it, l.name);
    return `<button class="ltoggle${on ? ' on' : ''}" style="--c:${labelColor(l.name)}" data-action="toggle-label" data-id="${it.id}" data-label="${esc(l.name)}" data-on="${on}">${esc(l.name)}</button>`;
  }).join('');
  return `<div class="panel">
    <div>
      <input class="field" data-key="step-${it.id}" data-bind="draft" placeholder="Nieuwe stap… of “gedaan: …” voor een update" value="${esc(state.draft)}">
      <div class="hints">
        <span><span class="mono">↵</span> volgende stap</span>
        <span><span class="mono">esc</span> klaar</span>
        <span><span class="mono">vr · morgen · 11 dec</span> achteraan = datum</span>
      </div>
    </div>
    <div class="notes">
      <span class="label">Notities</span>
      ${it.notes.map((n) => `<div class="note"><span class="mono">${short(n.written_on)}</span><span class="note-text">${esc(n.text)}</span>
        ${n.source === 'claude' ? '<span class="tag-claude">Claude</span>' : ''}
        <button class="x" aria-label="Notitie verwijderen" data-action="del-note" data-id="${n.id}">✕</button></div>`).join('')}
      <textarea class="field" data-key="note-${it.id}" data-bind="noteDraft" rows="2" placeholder="Nieuwe notitie… (datum van vandaag gaat er automatisch bij)">${esc(state.noteDraft)}</textarea>
      <div class="hints" style="margin-top:0"><span><span class="mono">↵</span> opslaan</span><span><span class="mono">⇧↵</span> nieuwe regel</span></div>
    </div>
    <div class="item-tools">
      <span>Herhaling</span><input class="repeat-input" data-key="repeat-${it.id}" data-bind="repeatDraft" placeholder="bijv. elke di" value="${esc(state.repeatDraft)}" aria-label="Herhaling">
      ${it.last_done ? `<span class="mono">laatst afgerond ${short(it.last_done)}</span>` : ''}
    </div>
    <div class="item-tools">
      <span>Labels</span><span class="ltoggles">${labels || '<span class="mono">nog geen labels, maak er een met + Label</span>'}</span>
      <button class="link-btn danger${state.armedDelete === it.id ? ' armed' : ''}" data-action="del-item" data-id="${it.id}">${state.armedDelete === it.id ? 'Echt verwijderen?' : 'Verwijderen'}</button>
    </div>
  </div>`;
}

function weekView() {
  const w = state.week;
  if (!w) return '<div class="list"><div class="empty">Laden…</div></div>';
  const nav = `<div class="week-nav">
    <button class="btn ghost" data-action="week-prev">← Vorige week</button>
    ${state.weekOffset < 0 ? '<button class="btn ghost" data-action="week-now">Deze week</button><button class="btn ghost" data-action="week-next">Volgende week →</button>' : ''}
    <span class="grow"></span>
    <button class="btn" data-action="week-copy">Kopieer als tekst</button>
  </div>`;
  const row = (e, extra) => `<div class="item week-item">
    <div class="row"><span class="num">#${e.item_id}</span><span class="title static">${esc(e.title)}</span>${extra}${e.labels.map(labelChip).join('')}</div>
    ${e.steps_done.length || e.notes.length ? `<div class="steps">${e.steps_done.map((s) => `<div class="step done"><span class="check sq on">${CHECK.replace(/11/g, '9')}</span><span class="step-text">${esc(s.text)}</span><span class="chip quiet">${short(s.on)}</span></div>`).join('')}
      ${e.notes.map((n) => `<div class="step note-line"><span class="mono">✎</span><span class="step-text">${esc(n.text.split('\n')[0])}</span><span class="chip quiet">${short(n.on)}</span></div>`).join('')}</div>` : ''}
  </div>`;
  const parts = [
    ['Afgerond', w.entries.filter((e) => e.finished_on), (e) => `<span class="chip quiet">${short(e.finished_on)}</span>`],
    ['Terugkerend', w.entries.filter((e) => !e.finished_on && e.recurring_done.length), (e) => `<span class="rchip">↻ ${e.recurring_done.length}×</span>`],
    ['Voortgang', w.entries.filter((e) => !e.finished_on && !e.recurring_done.length && e.steps_done.length), () => ''],
    ['Alleen notities', w.entries.filter((e) => !e.finished_on && !e.recurring_done.length && !e.steps_done.length), () => ''],
  ].filter(([, list]) => list.length);
  let html = '<div class="week">' + nav;
  if (!parts.length) return html + '<div class="list"><div class="empty">Niets afgevinkt in deze week.</div></div></div>';
  for (const [name, list, extra] of parts) {
    html += `<div class="week-head"><span class="label">${name}</span><span class="mono">${list.length}</span></div><div class="list">${list.map((e) => row(e, extra(e))).join('')}</div>`;
  }
  return html + '</div>';
}

async function copyText(text) {
  try { await navigator.clipboard.writeText(text); return true; } catch (_) { /* terugval hieronder */ }
  const ta = document.createElement('textarea');
  ta.value = text; ta.style.position = 'fixed'; ta.style.opacity = '0';
  document.body.appendChild(ta); ta.select();
  const ok = document.execCommand('copy');
  ta.remove();
  return ok;
}

function proposalText(p) {
  if (p.kind === 'item') return p.title;
  if (p.kind === 'done') {
    const it = state.snap.items.find((i) => i.id === p.item_id);
    const st = it?.steps.find((s) => s.id === p.step_id);
    return st ? st.text : (it?.title ?? '');
  }
  return p.text;
}

function proposalWhere(p) {
  if (p.kind === 'item') return p.labels?.length ? `nieuw item · ${p.labels.join(', ')}` : 'nieuw item';
  const it = state.snap.items.find((i) => i.id === p.item_id);
  const name = it ? `#${it.id} ${it.title}` : `#${p.item_id}`;
  if (p.kind === 'step') return `stap bij ${name}`;
  if (p.kind === 'note') return `notitie bij ${name}`;
  return p.step_id ? `stap afvinken bij ${name}` : `item ${name} afvinken`;
}

function inbox() {
  const ps = state.snap.inbox;
  if (!ps.length) return '<div class="inbox"><div class="empty">Inbox leeg. Alles is verwerkt.</div></div>';
  const sources = [...new Set(ps.map((p) => p.source))];
  const kinds = { item: 'Item', step: 'Stap', note: 'Notitie', done: 'Klaar' };
  let html = '<div class="inbox">';
  for (const src of sources) {
    const group = ps.filter((p) => p.source === src);
    html += `<section class="source"><div class="source-head"><span class="tag-claude">Claude</span><b>${esc(src)}</b>
      <span class="mono">${esc(group[0].created_at.slice(11))} · ${group.length} voorstel${group.length > 1 ? 'len' : ''}</span></div>`;
    for (const p of group) {
      const editable = p.kind !== 'done';
      const text = state.propEdits[p.id] ?? proposalText(p);
      html += `<div class="prop"><span class="kind">${kinds[p.kind]}</span>
        <div class="prop-body">
          ${editable ? `<input class="prop-text" data-key="prop-${p.id}" data-prop="${p.id}" value="${esc(text)}" aria-label="Tekst van voorstel">` : `<span class="prop-text">${esc(text)}</span>`}
          <span class="prop-where">→ ${esc(proposalWhere(p))}</span>
        </div>
        <button class="btn square" aria-label="Weggooien" data-action="reject" data-id="${p.id}">✕</button>
        <button class="btn" data-action="approve" data-id="${p.id}">Goedkeuren</button>
      </div>`;
    }
    html += '</section>';
  }
  html += `<div class="inbox-foot"><span>Claude zet voorstellen hier neer, nooit direct in je lijst. Klik op een tekst om hem aan te passen.</span>
    <button class="btn ghost" data-action="approve-all">Alles goedkeuren</button></div></div>`;
  return html;
}

// ---------- invoer ----------

document.addEventListener('input', (e) => {
  const el = e.target;
  if (el.dataset.bind) {
    state[el.dataset.bind] = el.value;
    if (el.dataset.bind === 'query' || el.dataset.bind === 'archiveQuery') render();
  }
  if (el.dataset.prop) state.propEdits[el.dataset.prop] = el.value;
});

document.addEventListener('keydown', async (e) => {
  const el = e.target;
  const bind = el.dataset?.bind;

  if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'n') {
    e.preventDefault();
    startNewItem();
    return;
  }
  if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') {
    e.preventDefault();
    document.querySelector('[data-key="search"]')?.focus();
    return;
  }
  if (e.key === 'Escape') {
    if (bind === 'query') { state.query = ''; el.blur(); render(); return; }
    if (bind === 'archiveQuery') { state.archiveQuery = ''; render(); return; }
    if (bind === 'newLabel') { state.newLabel = null; render(); return; }
    if (bind === 'titleDraft') { state.editingTitle = null; render(); return; }
    state.active = null; state.draft = ''; state.noteDraft = ''; state.armedDelete = null;
    document.activeElement?.blur();
    render();
    return;
  }
  if (e.key !== 'Enter' || e.isComposing) return;

  if (bind === 'draft') {
    e.preventDefault();
    const text = state.draft.trim();
    if (!text) { state.active = null; render(); return; }
    state.draft = '';
    await call('add_step', { itemId: state.active, text });
  } else if (bind === 'noteDraft' && !e.shiftKey) {
    e.preventDefault();
    const text = state.noteDraft.trim();
    if (!text) return;
    state.noteDraft = '';
    await call('add_note', { itemId: state.active, text });
  } else if (bind === 'newItem') {
    const title = state.newItem.trim();
    if (!title) return;
    state.newItem = '';
    const it = await call('add_item', { title, labels: viewLabel() ? [viewLabel()] : [] });
    state.active = it.id; state.draft = ''; state.repeatDraft = it.repeat ?? '';
    if (it.repeat) toast(`Terugkerend: ${it.repeat}, eerste keer ${dueLabel(it.next_on)}`);
    render();
    document.querySelector(`[data-key="step-${it.id}"]`)?.focus();
  } else if (bind === 'newLabel') {
    const name = state.newLabel.trim();
    if (!name) return;
    state.newLabel = null;
    await call('add_label', { name });
    state.view = 'label:' + (state.snap.labels.find((l) => l.name.toLowerCase() === name.toLowerCase())?.name ?? name);
    render();
  } else if (bind === 'repeatDraft') {
    e.preventDefault();
    const it = await call('set_repeat', { id: state.active, repeat: state.repeatDraft.trim() || null });
    state.repeatDraft = it.repeat ?? '';
    toast(it.repeat ? `Terugkerend: ${it.repeat}, volgende keer ${dueLabel(it.next_on)}` : 'Herhaling uit');
    render();
  } else if (bind === 'titleDraft') {
    e.preventDefault();
    await saveTitle();
  } else if (el.dataset.prop) {
    await approve(Number(el.dataset.prop));
  }
});

async function approve(id) {
  const p = state.snap.inbox.find((x) => x.id === id);
  const edited = state.propEdits[id];
  const text = edited !== undefined && edited !== proposalText(p) ? edited : null;
  await call('approve', { id, text });
  delete state.propEdits[id];
}

document.addEventListener('click', async (e) => {
  const el = e.target.closest('[data-action]');
  if (!el || el.tagName === 'SELECT') return;
  const id = Number(el.dataset.id);
  switch (el.dataset.action) {
    case 'view':
      state.view = el.dataset.view; state.query = ''; state.active = null;
      if (state.view === 'week') { state.weekOffset = 0; await loadWeek(); }
      render(); break;
    case 'week-prev': state.weekOffset -= 1; await loadWeek(); render(); break;
    case 'week-next': state.weekOffset = Math.min(0, state.weekOffset + 1); await loadWeek(); render(); break;
    case 'week-now': state.weekOffset = 0; await loadWeek(); render(); break;
    case 'week-copy':
      toast((await copyText(state.week.text)) ? 'Weekoverzicht gekopieerd' : 'Kopiëren lukte niet', false); break;
    case 'open':
      if (el.classList.contains('row') && e.target.closest('input, textarea')) break;
      state.active = state.active === id ? null : id;
      state.draft = ''; state.noteDraft = ''; state.armedDelete = null;
      state.repeatDraft = state.snap.items.find((i) => i.id === id)?.repeat ?? '';
      render();
      if (state.active) document.querySelector(`[data-key="step-${id}"]`)?.focus();
      break;
    case 'item-done': {
      const done = el.dataset.done !== 'true';
      if (done) await strikeThrough(el);
      const it = await call('set_item_done', { id, done });
      if (it.repeat) toast(`Afgerond. Volgende keer: ${dueLabel(it.next_on)}`);
      break;
    }
    case 'step-done':
      await call('set_step_done', { id, done: el.dataset.done !== 'true' }); break;
    case 'del-step':
      await call('delete_step', { id }); break;
    case 'del-note':
      await call('delete_note', { id }); break;
    case 'edit-title':
      if (state.active !== id) { state.active = id; state.draft = ''; state.noteDraft = ''; state.armedDelete = null;
        state.repeatDraft = state.snap.items.find((i) => i.id === id)?.repeat ?? ''; }
      startTitleEdit(id); break;
    case 'del-item':
      if (state.armedDelete === id) { state.armedDelete = null; state.active = null; await call('delete_item', { id }); }
      else { state.armedDelete = id; render(); }
      break;
    case 'new-item':
      startNewItem(); break;
    case 'start-label':
      state.newLabel = ''; render(); document.querySelector('[data-key="new-label"]')?.focus(); break;
    case 'toggle-label':
      await call('set_label', { itemId: id, label: el.dataset.label, on: el.dataset.on !== 'true' }); break;
    case 'approve':
      await approve(id); break;
    case 'reject':
      delete state.propEdits[id]; await call('reject', { id }); break;
    case 'approve-all': {
      const edited = Object.keys(state.propEdits).map(Number);
      for (const pid of edited) await approve(pid);
      const n = await call('approve_all');
      toast(`${n + edited.length} voorstel${n + edited.length === 1 ? '' : 'len'} toegevoegd`);
      break;
    }
  }
});

// Trekt een lijn door de titel (per tekstregel) en wacht tot de animatie klaar is.
function strikeThrough(check) {
  const title = check.closest('.row')?.querySelector('.title');
  check.classList.add('on');
  if (!title || window.matchMedia('(prefers-reduced-motion: reduce)').matches) return Promise.resolve();
  const range = document.createRange();
  range.selectNodeContents(title);
  const box = title.getBoundingClientRect();
  for (const r of range.getClientRects()) {
    const line = document.createElement('span');
    line.className = 'strike-line';
    line.style.left = `${r.left - box.left}px`;
    line.style.top = `${r.top - box.top + r.height / 2}px`;
    line.style.width = `${r.width}px`;
    title.appendChild(line);
  }
  title.classList.add('striking');
  return new Promise((res) => setTimeout(res, 480));
}

// Naar het invoerveld voor een nieuw item; vanuit Inbox, Gepland, Week of Archief eerst naar To Do.
function startNewItem() {
  if (state.query || !(state.view === 'todo' || viewLabel())) { state.view = 'todo'; state.query = ''; }
  state.active = null;
  render();
  const el = document.querySelector('[data-key="new-item"]');
  el?.scrollIntoView({ block: 'center', behavior: 'smooth' });
  el?.focus({ preventScroll: true });
}

async function saveTitle() {
  const id = state.editingTitle;
  if (id === null) return;
  state.editingTitle = null;
  const it = state.snap.items.find((i) => i.id === id);
  const title = state.titleDraft.trim();
  if (!title || title === it?.title) { render(); return; }
  await call('edit_item', { id, title });
}

document.addEventListener('focusout', (e) => {
  if (e.target.dataset?.bind === 'titleDraft' && state.editingTitle !== null) setTimeout(saveTitle);
  if (e.target.dataset?.bind === 'newLabel' && !state.newLabel?.trim()) { state.newLabel = null; setTimeout(render); }
});

function startTitleEdit(id) {
  const it = state.snap.items.find((i) => i.id === id);
  state.editingTitle = id; state.titleDraft = it.title;
  render();
  const el = document.querySelector(`[data-key="title-${id}"]`);
  el?.focus();
  el?.setSelectionRange(el.value.length, el.value.length);
}

// Wijzigingen van de MCP-server (bijv. nieuwe voorstellen) komen binnen via een korte poll.
setInterval(async () => {
  if (document.hidden) return;
  try {
    const snap = await invoke('snapshot');
    if (JSON.stringify(snap) !== JSON.stringify(state.snap)) {
      state.snap = snap;
      if (state.view === 'week') await loadWeek();
      render();
    }
  } catch (_) { /* volgende keer opnieuw */ }
}, 3000);
window.addEventListener('focus', refresh);

refresh();
