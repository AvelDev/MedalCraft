// Helpers, state and shared components.
const $ = (s, r = document) => r.querySelector(s), $$ = (s, r = document) => [...r.querySelectorAll(s)];
const esc = s => String(s ?? '').replace(/[&<>"']/g, m => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[m]));
const clamp = (v, a, b) => Math.min(b, Math.max(a, v));
const ic = (n, cls = '') => `<svg class="ic ${cls}" viewBox="0 0 24 24" aria-hidden="true">${ICONS[n] || ''}</svg>`;
const gi = (g, cls = '') => g && GAMES[g] ? `<span class="gi ${cls}" style="--g:${GAMES[g].color}"><svg viewBox="0 0 24 24" aria-hidden="true">${GAMES[g].glyph}</svg></span>` : `<span class="gi ${cls}">${ic('monitor')}</span>`;
const gname = g => GAMES[g]?.name || 'Desktop';
const av = (u, size = '', dot = false) => `<span class="av ${size}"><img src="media/av-${USERS[u].av}.jpg" alt="">${dot ? `<i class="dot ${USERS[u].status}"></i>` : ''}</span>`;
const pl = (n, one, many) => n === 1 ? one : many;
const num = n => n >= 1e6 ? (n / 1e6).toFixed(1) + 'M' : n >= 1e4 ? Math.round(n / 1e3) + 'K' : n.toLocaleString('en-US');
const mbs = m => m >= 1024 ? (m / 1024).toFixed(1) + ' GB' : m.toFixed(1) + ' MB';
const tc = s => { s = Math.max(0, s); return Math.floor(s / 60) + ':' + String(Math.floor(s % 60)).padStart(2, '0'); };
const tcf = s => tc(s) + '.' + Math.floor((s % 1) * 10);
const ago = at => { const m = (Date.now() - at) / 6e4; if (m < 1) return 'just now'; if (m < 60) return Math.floor(m) + ' min ago'; if (m < 1440) return Math.floor(m / 60) + ' h ago'; const d = Math.floor(m / 1440); return d === 1 ? 'yesterday' : d < 7 ? d + ' days ago' : new Date(at).toLocaleDateString('en-US', { day: 'numeric', month: 'short' }); };
const day0 = t => new Date(t).setHours(0, 0, 0, 0);
const dayName = at => { const d = Math.round((day0(Date.now()) - day0(at)) / D); if (d === 0) return 'Today'; if (d === 1) return 'Yesterday'; const s = new Date(at).toLocaleDateString('en-US', d < 7 ? { weekday: 'long' } : { day: 'numeric', month: 'long' }); return s[0].toUpperCase() + s.slice(1); };
const thumb = c => c.poster || `media/thumb-${GAMES[c.game].scene}-${String(c.t).padStart(2, '0')}.jpg`;
const src = c => c.url || `media/scene-${GAMES[c.game].scene}.mp4`;
const title = c => c.title || 'Untitled';

const S = {
  clips: CLIPS, shots: SHOTS, trash: [], albums: ALBUMS, feed: FEED, demo: 'data',
  likes: new Set(), saves: new Set(), follows: new Set(['maya', 'lira', 'badger', 'zephyr']), sel: new Set(), fresh: null,
  lib: { section: 'all', game: '', date: '', status: '', sort: 'new', view: 'grid', q: '' },
  home: { tab: 'for-you', game: '' }, friends: { tab: 'all', q: '', sent: new Set() }, profTab: 'clips',
  set: { ...SETTINGS }, saved: { ...SETTINGS }, setCat: 'recording',
  rec: { on: true, game: 's9', buf: 74, long: 0 }, uploads: {}, panelOpen: null,
};
const allClips = () => [...S.clips, ...S.feed];
const clipBy = id => allClips().find(c => c.id === id);
const likesOf = c => c.likes + (S.likes.has(c.id) ? 1 : 0);
const usedMb = () => S.clips.reduce((a, c) => a + c.mb, 0) + S.shots.reduce((a, c) => a + c.mb, 0) + S.trash.reduce((a, c) => a + c.mb, 0) + 14100;

/* ---- notifications ---- */
function toast(html, { icon = 'check', kind = '', img = '', ms = 5200, actions = [] } = {}) {
  const t = document.createElement('div'); t.className = 'toast ' + kind;
  t.innerHTML = `${img ? `<img src="${img}" alt="">` : ic(icon)}<div class="t-body"><p>${html}</p>${actions.length ? `<div class="t-acts">${actions.map((a, i) => `<button class="btn sm ${i ? '' : 'pri'}" data-i="${i}">${a[0]}</button>`).join('')}</div>` : ''}</div><button class="ib sm" aria-label="Close">${ic('x')}</button>`;
  const kill = () => { t.classList.add('out'); setTimeout(() => t.remove(), 180); };
  t.addEventListener('click', e => { const b = e.target.closest('button'); if (!b) return; if (b.dataset.i) actions[b.dataset.i][1](); kill(); });
  $('#toasts').append(t); const old = $$('#toasts .toast:not(.tray)'); if (old.length > 3) old[0].remove();
  let h = setTimeout(kill, ms); t.onmouseenter = () => clearTimeout(h); t.onmouseleave = () => h = setTimeout(kill, 1800);
}

/* ---- menus and popovers: always in <body>, so nothing cuts them off ---- */
let popEl = null, popFrom = null;
function closePop(focus) { if (!popEl) return; popEl.remove(); popEl = null; popFrom?.setAttribute('aria-expanded', 'false'); if (focus) popFrom?.focus(); popFrom = null; }
function pop(anchor, html, cls = '', align = 'left') {
  const same = popFrom === anchor; closePop(); if (same) return null;
  popEl = document.createElement('div'); popEl.className = 'pop ' + cls; popEl.innerHTML = html; document.body.append(popEl); popFrom = anchor; anchor.setAttribute('aria-expanded', 'true');
  const r = anchor.getBoundingClientRect(), w = popEl.offsetWidth, h = popEl.offsetHeight;
  const x = align === 'side' ? r.right + 10 : align === 'right' ? r.right - w : r.left;
  let y = align === 'side' ? r.top + r.height / 2 - h / 2 : r.bottom + 6; if (align !== 'side' && y + h > innerHeight - 8) y = Math.max(8, r.top - h - 6);
  popEl.style.left = clamp(x, 8, innerWidth - w - 8) + 'px'; popEl.style.top = clamp(y, 8, Math.max(8, innerHeight - h - 8)) + 'px';
  return popEl;
}
function menu(anchor, items, align) {
  const p = pop(anchor, items.map((m, i) => m === '-' ? '<hr>' : `<button role="${m.on === undefined ? 'menuitem' : 'menuitemradio'}" ${m.on === undefined ? '' : `aria-checked="${!!m.on}"`} class="${m.danger ? 'danger' : ''}" data-i="${i}">${m.game !== undefined ? gi(m.game) : m.icon ? ic(m.icon) : ''}<span>${m.label}</span>${m.hint ? `<small>${m.hint}</small>` : ''}${m.on ? ic('check', 'on') : ''}</button>`).join(''), 'menu', align);
  if (!p) return; p.setAttribute('role', 'menu');
  p.addEventListener('click', e => { const b = e.target.closest('[data-i]'); if (!b) return; const m = items[b.dataset.i]; closePop(true); m.act?.(); });
  p.addEventListener('keydown', e => { const bs = $$('button', p), i = bs.indexOf(document.activeElement); if (e.key === 'ArrowDown') { e.preventDefault(); bs[(i + 1) % bs.length].focus(); } if (e.key === 'ArrowUp') { e.preventDefault(); bs[(i - 1 + bs.length) % bs.length].focus(); } });
  (p.querySelector('[aria-checked=true]') || p.querySelector('button')).focus({ preventScroll: true });
}
document.addEventListener('pointerdown', e => { if (popEl && !popEl.contains(e.target) && !popFrom?.contains(e.target)) closePop(); });
addEventListener('resize', () => closePop());

function dialog(head, body, foot, onSubmit) {
  const d = document.createElement('dialog'); d.className = 'dlg';
  d.innerHTML = `<form method="dialog"><header><h2>${head}</h2><button class="ib" value="x" formnovalidate aria-label="Close">${ic('x')}</button></header><div class="dlg-b">${body}</div>${foot ? `<footer>${foot}</footer>` : ''}</form>`;
  document.body.append(d); d.addEventListener('close', () => { if (d.returnValue === 'ok') onSubmit?.(d); d.remove(); });
  d.addEventListener('click', e => { if (e.target === d) d.close(); }); d.showModal(); return d;
}

/* ---- controls ---- */
const sw = (key, val, label) => `<button type="button" role="switch" class="sw" aria-checked="${!!val}" data-a="sw" data-k="${key}" aria-label="${esc(label)}"><i></i></button>`;
const sel = (key, val, opts, label, act = 'set') => `<span class="slc"><select data-c="${act}" data-k="${key}" aria-label="${esc(label)}">${opts.map(([v, l]) => `<option value="${v}" ${String(v) === String(val) ? 'selected' : ''}>${l}</option>`).join('')}</select>${ic('chevron-down')}</span>`;
const seg = (key, val, opts, label, act = 'seg') => `<div class="seg" role="radiogroup" aria-label="${esc(label)}">${opts.map(([v, l]) => `<button type="button" role="radio" aria-checked="${String(v) === String(val)}" data-a="${act}" data-k="${key}" data-v="${v}">${l}</button>`).join('')}</div>`;
const range = (key, val, min, max, label, act = 'rng', step = 1, unit = '') => `<span class="rng"><input type="range" min="${min}" max="${max}" step="${step}" value="${val}" data-n="${act}" data-k="${key}" data-u="${unit}" aria-label="${esc(label)}" style="--p:${(val - min) / (max - min) * 100}%"></span>`;
const empty = (icon, h, p, act = '') => `<div class="empty">${ic(icon)}<h2>${h}</h2><p>${p}</p>${act ? `<div class="row">${act}</div>` : ''}</div>`;
const failed = (h, p) => `<div class="empty err" role="alert">${ic('triangle-alert')}<h2>${h}</h2><p>${p}</p><div class="row"><button class="btn pri" data-a="demo" data-v="data">${ic('refresh-cw')}Try again</button></div></div>`;
const skel = (n = 8) => `<div class="grid" aria-busy="true" aria-label="Loading">${`<div class="sk-card"><div class="sk sk-t"></div><div class="sk sk-l"></div><div class="sk sk-s"></div></div>`.repeat(n)}</div>`;

/* ---- shared clip actions ---- */
const AUD = { public: 'The clip is also visible on your profile.', link: 'Only people with the link can see it.', friends: 'Only friends can see it.' };
const copyLabel = c => c.up ? 'Copy link' : 'Upload and copy link';
/* The edit is stored next to the clip (c.edit). cut() gives the version others see, and c stays the original from the disk. */
const cut = c => c.edit ? { ...c, from: c.from + c.edit.in, dur: +(c.edit.out - c.edit.in).toFixed(2), mb: c.edit.mb, px: c.edit.px } : c;
const jobs = {};
function upload(c, then, stopped) {
  if (c.up) return then?.();
  if (jobs[c.id]) return;
  const job = jobs[c.id] = { c, stopped }; S.uploads[c.id] = 0; paintUpload(c);
  const step = () => {
    if (jobs[c.id] !== job) return;
    S.uploads[c.id] = Math.min(100, S.uploads[c.id] + 6 + Math.random() * 12);
    if (S.failUp && S.uploads[c.id] > 55) { endUpload(c); return toast(`“${esc(title(c))}” could not be uploaded. The clip is safe on the disk.`, { icon: 'triangle-alert', kind: 'bad', ms: 12000, actions: [['Try again', () => { S.failUp = false; upload(c, then, stopped); }]] }); }
    paintUpload(c); if (S.uploads[c.id] < 100) return setTimeout(step, 130);
    delete jobs[c.id]; delete S.uploads[c.id]; c.up = true; c.draft = false; paintUpload(c, true); then ? then() : toast(`Uploaded “${esc(title(c))}”.`, { icon: 'cloud-check' });
    if (route[0] === 'clip' && route[1] === c.id && $('.note')) render();
  };
  setTimeout(step, 200);
}
function endUpload(c) { const j = jobs[c.id]; delete jobs[c.id]; delete S.uploads[c.id]; j?.stopped?.(); paintUpload(c); }
function tray() {
  const l = Object.values(jobs); let t = $('.tray'); if (!l.length) return t?.remove();
  if (!t) { t = document.createElement('div'); t.className = 'toast tray'; t.innerHTML = `${ic('cloud-upload')}<div class="t-body"><p></p><i class="tbar"></i></div><button class="btn sm">Cancel</button>`; $('button', t).onclick = () => { const a = Object.values(jobs); a.forEach(j => endUpload(j.c)); toast('Upload cancelled. The clip stays on the disk.', { icon: 'x' }); }; $('#toasts').prepend(t); }
  const p = l.reduce((a, j) => a + (S.uploads[j.c.id] || 0), 0) / l.length;
  $('p', t).textContent = (l.length === 1 ? `Uploading “${title(l[0].c)}”` : `Uploading ${l.length} ${pl(l.length, 'clip', 'clips')}`) + `, ${Math.round(p)}%`; $('.tbar', t).style.setProperty('--p', p + '%');
}
function paintUpload(c, done) {
  const p = S.uploads[c.id];
  $$(`[data-clip="${c.id}"]`).forEach(card => {
    const bar = $('.up-bar', card), lab = $('.copy-l', card), cp = $('button[data-a=copy]', card);
    if (bar) { bar.style.setProperty('--p', (p ?? 0) + '%'); bar.hidden = p === undefined; }
    if (lab) lab.textContent = p === undefined ? copyLabel(c) : `Uploading ${Math.round(p)}%`; else if (cp) cp.title = copyLabel(c);
    if (done) { const st = $('.where', card); if (st) st.outerHTML = where(c); const u = $('[data-a=up]', card); if (u) { u.innerHTML = ic('check'); u.disabled = true; u.title = 'The clip is already uploaded'; } }
  });
  tray(); dispatchEvent(new CustomEvent('upload', { detail: { c, p, done } }));
}
const linkOf = c => `https://medalcraft.example/k/${c.id}`;
function copyLink(c) {
  upload(c, async () => {
    let ok = true; try { await navigator.clipboard.writeText(linkOf(c)); } catch { ok = false; }
    toast(ok ? `The link to “${esc(title(c))}” is on the clipboard. ${c.local ? AUD[c.vis || S.saved.vis] : ''}` : `The link could not be copied. Select it by hand: <code>${linkOf(c)}</code>`, { icon: ok ? 'link' : 'triangle-alert', kind: ok ? '' : 'bad' });
  });
}
const where = c => c.draft ? `<span class="where">${ic('file-pen')}Draft</span>` : c.up ? `<span class="where up">${ic('globe')}Uploaded</span>` : `<span class="where">${ic('monitor')}On the disk</span>`;
function trashClips(ids) {
  const gone = S.clips.filter(c => ids.includes(c.id)); if (!gone.length) return;
  S.clips = S.clips.filter(c => !ids.includes(c.id)); S.trash.unshift(...gone); S.sel.clear(); render();
  toast(gone.length === 1 ? `“${esc(title(gone[0]))}” is in the trash.` : `${gone.length} ${pl(gone.length, 'clip', 'clips')} in the trash.`, { icon: 'trash-2', actions: [['Undo', () => { S.trash = S.trash.filter(c => !ids.includes(c.id)); S.clips = [...S.clips, ...gone]; render(); }]] });
}
function moveTo(ids, album) { S.clips.forEach(c => { if (ids.includes(c.id)) c.album = album; }); S.sel.clear(); render(); toast(album ? `Moved to the album “${esc(S.albums.find(a => a.id === album).name)}”.` : 'Removed from the album.', { icon: 'folder' }); }
function albumMenu(anchor, ids) {
  menu(anchor, [...S.albums.map(a => ({ label: esc(a.name), icon: 'folder', act: () => moveTo(ids, a.id) })), '-', { label: 'New album…', icon: 'folder-plus', act: () => newAlbum(id => moveTo(ids, id)) }, { label: 'No album', icon: 'x', act: () => moveTo(ids, null) }]);
}
function newAlbum(then) {
  const d = dialog('New album', `<label class="fld"><span>Album name</span><input class="in" name="n" required maxlength="40" autofocus placeholder="e.g. Best of December"></label>`, `<button class="btn" value="x" formnovalidate>Cancel</button><button class="btn pri" value="ok">Create album</button>`, d => { const a = { id: 'a' + Date.now(), name: d.querySelector('input').value.trim() }; S.albums.push(a); then ? then(a.id) : (S.lib.section = a.id, location.hash = '#/library', render()); });
  $('input', d).focus();
}
