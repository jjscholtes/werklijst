// Werklijst: venster voor snel toevoegen (⌘⇧Spatie).
'use strict';

const invoke = (cmd, args) => window.__TAURI__.core.invoke(cmd, args);
const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
const $ = (id) => document.getElementById(id);

let snap = null;
let options = [];
let sel = 0;

function matches() {
  const q = $('find').value.trim().toLowerCase();
  const open = snap.items.filter((i) => !i.done);
  const found = q ? open.filter((i) => i.title.toLowerCase().includes(q) || String(i.id) === q.replace('#', '')) : open.slice(-4).reverse();
  const opts = found.slice(0, 6).map((i) => ({ id: i.id, label: i.title }));
  if (q) {
    opts.push({ id: null, label: `Nieuw item “${$('find').value.trim()}”`, title: $('find').value.trim() });
  }
  return opts;
}

function renderOpts() {
  options = matches();
  if (sel >= options.length) sel = Math.max(0, options.length - 1);
  $('opts').innerHTML = options.map((o, i) => `<button class="q-opt${i === sel ? ' sel' : ''}${o.id ? '' : ' new'}" role="option" data-i="${i}">
    <span class="mono">${o.id ? '#' + o.id : '+'}</span><span>${esc(o.label)}</span></button>`).join('');
  summarize();
}

function summarize() {
  const lines = $('lines').value.split('\n').map((l) => l.trim()).filter(Boolean);
  const o = options[sel];
  if (!lines.length || !o) { $('summary').textContent = '↑↓ kies item · tab naar stappen'; return; }
  const done = lines.filter((l) => /^(gedaan|done|klaar):/i.test(l)).length;
  const parts = [];
  if (done) parts.push(`${done} update${done > 1 ? 's' : ''}`);
  if (lines.length - done) parts.push(`${lines.length - done} stap${lines.length - done > 1 ? 'pen' : ''}`);
  $('summary').textContent = `${parts.join(', ')} → ${o.id ? '#' + o.id : 'nieuw item'}`;
}

async function submit() {
  const o = options[sel];
  const lines = $('lines').value.split('\n');
  if (!o) return;
  try {
    await invoke('quick_add', { itemId: o.id, newTitle: o.id ? null : o.title, lines });
    $('find').value = ''; $('lines').value = '';
    await invoke('hide_quick');
  } catch (e) {
    const t = $('toast'); t.className = 'toast err'; t.textContent = String(e);
    setTimeout(() => { t.className = ''; t.textContent = ''; }, 2600);
  }
}

window.openQuick = async () => {
  snap = await invoke('snapshot');
  sel = 0;
  renderOpts();
  $('find').focus();
  $('find').select();
};

$('find').addEventListener('input', () => { sel = 0; renderOpts(); });
$('lines').addEventListener('input', summarize);
$('opts').addEventListener('click', (e) => {
  const b = e.target.closest('[data-i]');
  if (!b) return;
  sel = Number(b.dataset.i); renderOpts(); $('lines').focus();
});
$('go').addEventListener('click', submit);
document.addEventListener('keydown', (e) => {
  if (e.key === 'Escape') { invoke('hide_quick'); return; }
  if (e.key === 'Enter' && (e.metaKey || e.ctrlKey)) { e.preventDefault(); submit(); return; }
  if (document.activeElement === $('find')) {
    if (e.key === 'ArrowDown') { e.preventDefault(); sel = Math.min(sel + 1, options.length - 1); renderOpts(); }
    if (e.key === 'ArrowUp') { e.preventDefault(); sel = Math.max(sel - 1, 0); renderOpts(); }
    if (e.key === 'Enter') { e.preventDefault(); $('lines').focus(); }
  }
});

window.openQuick();
