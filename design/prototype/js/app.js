// Shell, router and actions.
const ROUTES = { home: ['home', 'Home'], library: ['library', 'Library'], editor: ['editor', 'Editor'], clip: ['watch', 'Clip'], profile: ['profile', 'Profile'], friends: ['friends', 'Friends'], settings: ['settings', 'Settings'] };
let route = ['', ''], lastHash = '';
const LONGN = () => S.saved.clip >= 60 ? S.saved.clip / 60 + ' min' : S.saved.clip + ' s';

function rail() {
  const r = route[0], inv = Object.values(USERS).filter(u => u.invite === 'in').length;
  const it = (h, i, l, act, badge) => `<a href="#/${h}" class="ri" aria-label="${l}${badge ? `, new: ${badge}` : ''}" data-tip="${l}" ${act ? 'aria-current="page"' : ''}>${ic(i)}${badge ? `<i class="bdg">${badge}</i>` : ''}</a>`;
  $('#rail').innerHTML = `<div class="r-n">${it('home', 'house', 'Home', r === 'home')}${it('library', 'clapperboard', 'Library', r === 'library')}${it('editor', 'scissors', 'Editor', r === 'editor')}${it('friends', 'users', 'Friends', r === 'friends', inv)}</div>
    <div class="r-b">${it('settings', 'settings', 'Settings', r === 'settings')}<button data-a="me" aria-haspopup="menu" aria-label="Your profile: ${USERS[ME].nick}" data-tip="${USERS[ME].nick}" class="${r === 'profile' && route[1] === ME ? 'cur' : ''}">${av(ME, 'me', true)}</button></div>`;
}
function topbar() {
  const R = S.rec, un = NOTIFS.filter(n => n.unread).length;
  $('#topbar').innerHTML = `<a class="logo" href="#/home" aria-label="MedalCraft, home"><img src="assets/logo.svg" alt="" width="30" height="30"></a>
    <button class="ib nav" data-a="back" aria-label="Back">${ic('arrow-left')}</button><button class="ib nav" data-a="fwd" aria-label="Forward">${ic('arrow-right')}</button>
    <button class="rec ${R.on ? 'on' : ''}" data-a="rec" aria-haspopup="menu" aria-expanded="false"><i></i><span>${R.on ? `<b>Recording</b> ${gname(R.game)}` : '<b>Waiting for a game</b>'}</span>${ic('chevron-down', 'ch')}</button>
    <button class="f8" data-a="clip" ${R.on ? '' : 'disabled'} title="${R.on ? 'Save the last ' + LONGN() : 'The buffer is empty. Start recording.'}"><kbd>${S.saved.hkClip || '–'}</kbd><span>Save ${LONGN()}</span><i class="buf"></i></button>
    <button class="lng ${R.long ? 'on' : ''}" data-a="long" title="${R.long ? 'Stop the long recording' : 'Long recording'}, ${S.saved.hkRec || 'no shortcut'}" aria-label="${R.long ? 'Stop the long recording' : 'Long recording'}" aria-pressed="${!!R.long}">${ic(R.long ? 'square' : 'video')}<span id="lng">${R.long ? tc((Date.now() - R.long) / 1e3) : 'Long recording'}</span></button><span class="sp"></span>
    <label class="srch top">${ic('search')}<input id="gq" type="search" placeholder="Search clips, games and people" data-n="g-q" autocomplete="off" aria-label="Search everywhere"></label>
    <button class="demo" data-a="demo-menu" aria-haspopup="menu" aria-expanded="false" title="The prototype uses sample data">${ic('flask-conical')}<span class="d-l">Sample data</span><span class="d-s">Demo</span></button>
    <button class="ib" data-a="bell" aria-haspopup="dialog" aria-expanded="false" aria-label="Notifications${un ? ', unread: ' + un : ''}">${ic('bell')}${un ? `<i class="bdg">${un}</i>` : ''}</button>`;
  buf();
}
const buf = () => { const b = $('.buf'); if (b) b.style.transform = `scaleX(${S.rec.on ? Math.min(1, S.rec.buf / S.saved.buffer) : 0})`; };
setInterval(() => { if (S.rec.on && S.rec.buf < S.saved.buffer) { S.rec.buf++; buf(); } if (S.rec.long && $('#lng')) $('#lng').textContent = tc((Date.now() - S.rec.long) / 1e3); }, 1000);

function render() {
  const m = $('#main'), y = m.scrollTop, same = lastHash === location.hash; hv.remove(); if (route[0] === 'editor' && $('#vid')) Ed.pause();
  const [k] = ROUTES[route[0]] || ROUTES.home, v = V[k](route[1]), py = $('.pscroll')?.scrollTop || 0;
  rail(); topbar(); $('#panel').innerHTML = v.panel || ''; m.innerHTML = v.main; if ($('.pscroll')) $('.pscroll').scrollTop = same ? py : 0;
  const open = S.panelOpen ?? innerWidth > 1100; document.body.className = `v-${k} ${v.panel && open ? 'has-panel' : ''}`; if (v.panel && !open) $('.bar, .tabs, h1', m)?.insertAdjacentHTML('beforebegin', `<button class="ib p-open" data-a="panel" aria-label="Show the panel" title="Show the panel">${ic('panel-left')}</button>`);
  document.title = (k === 'watch' && clipBy(route[1]) ? title(clipBy(route[1])) : ROUTES[route[0]][1]) + ' | MedalCraft'; m.scrollTop = same ? y : 0; lastHash = location.hash; v.mount?.();
}
function nav() {
  const [, a = 'home', b = ''] = location.hash.split('?')[0].split('/'); if (!ROUTES[a]) { location.replace('#/home'); return; }
  const st = /state=(\w+)/.exec(location.hash)?.[1]; if (st) S.demo = ['empty', 'loading', 'error'].find(s => s === st) || 'data';
  if (a === 'profile' && b !== route[1]) S.profTab = 'clips'; const first = route[0] === '', was = route[0]; route = [a, a === 'profile' ? b || ME : b]; closePop(); S.sel.clear(); if (E && (a !== 'editor' || b !== E.c.id)) leaveEditor(); if (was === 'settings' && a !== was) leaveSettings(); render(); if (!first) $('#main').focus({ preventScroll: true });
}
addEventListener('hashchange', nav);
function leaveEditor() {
  const c = E.c; if (sig() !== E.base) { c.wip = { ...JSON.parse(snap()), title: E.title, tags: E.tags, vis: E.vis }; if (!c.up) c.draft = true; toast(`The changes to “${esc(title(c))}” are in the drafts.`, { icon: 'file-pen', ms: 8000, actions: [['Back to editing', () => location.hash = '#/editor/' + c.id]] }); }
  E = null;
}
function leaveSettings() {
  if (JSON.stringify(S.set) === JSON.stringify(S.saved)) return; const p = S.set; S.set = { ...S.saved };
  toast('The changes in the settings were not saved.', { icon: 'settings', ms: 8000, actions: [['Save them', () => { S.saved = { ...p }; S.set = { ...p }; render(); }]] });
}

/* ---- saving a clip: the same path for F8 and the button ---- */
function beep() { if (!S.set.sound) return; try { const a = new AudioContext(), g = a.createGain(); g.gain.value = S.set.soundVol / 100 * 0.12; g.connect(a.destination); [660, 990].forEach((f, i) => { const o = a.createOscillator(); o.frequency.value = f; o.connect(g); o.start(a.currentTime + i * 0.08); o.stop(a.currentTime + 0.08 + i * 0.08); }); setTimeout(() => a.close(), 500); } catch {} }
let nclip = 0;
function saveClip() {
  if (!S.rec.on) return toast('There is nothing to save. Recording is stopped.', { icon: 'triangle-alert', kind: 'bad', actions: [['Record', () => { S.rec.on = true; S.rec.buf = 0; topbar(); }]] });
  const len = Math.min(S.saved.clip, S.rec.buf, 24); if (len < 3) return toast('The buffer is still filling up. Try in a few seconds.', { icon: 'clock' });
  const from = Math.min(24 - len, (nclip * 2) % 7), c = local(S.rec.game, '', 0, from, len, [10, 6, 14, 18][nclip++ % 4], { res: S.set.res, fps: +S.set.fps, at: Date.now() });
  if (S.demo !== 'data') S.demo = 'data'; S.clips.unshift(c); S.fresh = c.id; beep();
  if (route[0] === 'library' || route[0] === 'home') render();
  toast(`Clip saved, ${tc(len)}.${S.saved.clip > 24 && len === 24 ? ' The sample recording has only 24 s.' : ''}`, { img: thumb(c), ms: 8000, actions: [['Trim', () => location.hash = '#/editor/' + c.id], ['Upload and copy link', () => copyLink(c)]] }); setTimeout(() => { S.fresh = null; }, 2500);
}

const cOf = el => clipBy(el.closest('[data-clip]')?.dataset.clip), selIds = () => [...S.sel];
const share = (el, c) => { const p = pop(el, `<h3>Share</h3><div class="lnk"><input class="in" readonly value="${linkOf(c)}" aria-label="Link to the clip"><button class="btn pri" data-x="1">Copy</button></div><button class="row-b" data-x="2">${ic('code')}Embed code</button>`, 'share'); if (!p) return; const i = $('input', p); i.focus(); i.select(); $('[data-x="1"]', p).onclick = () => { closePop(); copyLink(c); }; $('[data-x="2"]', p).onclick = () => { closePop(); A.embed(el); }; };
function setV(k, v) { S.set[k] = typeof SETTINGS[k] === 'number' ? +v : v; }

const combo = e => [e.ctrlKey && 'Ctrl', e.altKey && 'Alt', e.shiftKey && 'Shift', e.key.length === 1 ? e.code.replace(/^(Key|Digit)/, '') : e.key].filter(Boolean).join('+');
const A = {
  back: () => history.back(), fwd: () => history.forward(),
  panel: () => { const o = document.body.classList.contains('has-panel'); S.panelOpen = !o; render(); },
  clip: saveClip,
  long: () => { if (S.rec.long) { toast(`Recording saved, ${tc((Date.now() - S.rec.long) / 1e3)}. The prototype does not create a file.`, { icon: 'video' }); S.rec.long = 0; } else S.rec.long = Date.now(); topbar(); },
  rec: el => menu(el, [S.rec.on ? { label: 'Stop recording', icon: 'square', act: () => { S.rec.on = false; S.rec.buf = 0; topbar(); toast('Recording stopped. The buffer is empty.', { icon: 'square' }); } } : { label: 'Start recording now', icon: 'video', act: () => { S.rec.on = true; S.rec.buf = 0; topbar(); } }, '-', ...['s9', 'gt', 'pol'].map(g => ({ label: GAMES[g].name, game: g, on: S.rec.on && S.rec.game === g, act: () => { S.rec = { ...S.rec, on: true, game: g, buf: S.rec.game === g ? S.rec.buf : 0 }; topbar(); } })), '-', { label: 'Recording settings', icon: 'settings', act: () => location.hash = '#/settings/recording' }]),
  'demo-menu': el => menu(el, [['data', 'Full data'], ['empty', 'Empty state'], ['loading', 'Loading'], ['error', 'Error']].map(([v, l]) => ({ label: l, on: S.demo === v, act: () => { S.demo = v; E = null; render(); } })).concat('-', { label: 'Interrupt uploads', on: !!S.failUp, act: () => { S.failUp = !S.failUp; } }), 'right'),
  demo: el => { S.demo = el.dataset.v; E = null; render(); },
  bell: el => { const p = pop(el, `<header><h3>Notifications</h3><button class="btn sm ghost" data-a="read">Mark as read</button></header><ul class="nots">${notifs(NOTIFS)}</ul><a class="btn wide" href="#/friends">All activity</a>`, 'bellp', 'right'); p?.setAttribute('role', 'dialog'); },
  read: () => { NOTIFS.forEach(n => n.unread = false); closePop(); render(); },
  me: el => menu(el, [{ label: 'Your profile', icon: 'user', act: () => location.hash = '#/profile/' + ME }, { label: 'Account and privacy', icon: 'shield', act: () => location.hash = '#/settings/account' }, { label: S.set.activity ? 'Hide what I play' : 'Show what I play', icon: 'eye', act: () => { S.set.activity = S.saved.activity = !S.set.activity; USERS[ME].status = S.set.activity ? 'online' : 'offline'; USERS[ME].seen = 'status hidden'; render(); } }], 'side'),
  // Feed
  'h-tab': el => { S.home.tab = el.dataset.v; S.home.game = ''; if (S.demo === 'empty') S.demo = 'data'; render(); }, 'h-game': el => { S.home.game = el.dataset.v; render(); },
  like: el => { const c = cOf(el); S.likes.has(c.id) ? S.likes.delete(c.id) : S.likes.add(c.id); const on = S.likes.has(c.id); el.classList.toggle('on', on); el.setAttribute('aria-pressed', on); $('span', el).textContent = num(likesOf(c)); },
  save: el => { const c = cOf(el); S.saves.has(c.id) ? S.saves.delete(c.id) : S.saves.add(c.id); const on = S.saves.has(c.id); el.classList.toggle('on', on); el.setAttribute('aria-pressed', on); toast(on ? 'Saved for later.' : 'Removed from saved.', { icon: 'bookmark', ms: 2200 }); },
  share: el => share(el, cOf(el)),
  follow: el => { const u = el.dataset.v; S.follows.has(u) ? S.follows.delete(u) : S.follows.add(u); if (route[0] === 'clip') { const f = S.follows.has(u); el.className = 'btn ' + (f ? '' : 'pri'); el.innerHTML = ic(f ? 'user-check' : 'user-plus') + (f ? 'Following' : 'Follow'); } else render(); },
  'go-game': el => { S.home = { tab: 'for-you', game: el.dataset.v }; location.hash = '#/home'; },
  // Library
  'l-sec': el => { S.lib.section = el.dataset.v; S.sel.clear(); $('#main').scrollTop = 0; render(); }, 'l-view': el => { S.lib.view = el.dataset.v; render(); },
  'l-clear': () => { Object.assign(S.lib, { game: '', date: '', status: '', q: '' }); render(); },
  'l-f': el => { const k = el.dataset.k, L = S.lib, o = { game: [['', 'All games'], ...[...new Set(S.clips.map(c => c.game))].map(g => [g, gname(g)])], date: [['', 'Any date'], ['1', 'Today'], ['7', 'Last 7 days'], ['30', 'Last 30 days']], status: [['', 'Any status'], ['disk', 'Not uploaded'], ['up', 'Uploaded'], ['draft', 'Drafts']], sort: [['new', 'Newest'], ['old', 'Oldest'], ['big', 'Largest'], ['long', 'Longest']] }[k]; menu(el, o.map(([v, l]) => ({ label: l, game: k === 'game' && v ? v : undefined, on: L[k] === v, act: () => { L[k] = v; render(); } })), k === 'sort' ? 'right' : 'left'); },
  pick: el => { const id = cOf(el)?.id || el.closest('[data-clip]').dataset.clip; S.sel.has(id) ? S.sel.delete(id) : S.sel.add(id); render(); $(`[data-clip="${id}"] .chk`)?.focus({ preventScroll: true }); },
  'pick-g': el => { const ids = el.dataset.v.split(','), all = ids.every(i => S.sel.has(i)); ids.forEach(i => all ? S.sel.delete(i) : S.sel.add(i)); render(); },
  'pick-all': () => { libList().forEach(c => S.sel.add(c.id)); render(); }, unpick: () => { S.sel.clear(); render(); },
  'b-del': () => trashClips(selIds()), 'b-move': el => albumMenu(el, selIds()),
  'b-up': () => { const l = S.clips.filter(c => S.sel.has(c.id) && !c.up); S.sel.clear(); render(); if (!l.length) return toast('All selected clips are already uploaded.', { icon: 'cloud-check' }); let n = l.length; l.forEach(c => upload(c, () => { if (!--n) toast(`Uploaded ${l.length} ${pl(l.length, 'clip', 'clips')}.`, { icon: 'cloud-check' }); })); },
  'b-restore': () => { const g = S.trash.filter(c => S.sel.has(c.id)); S.trash = S.trash.filter(c => !S.sel.has(c.id)); S.clips.push(...g); S.sel.clear(); render(); },
  'b-purge': () => { const n = S.sel.size; dialog('Delete permanently?', `<p>${n} ${pl(n, 'clip disappears', 'clips disappear')} from the disk. This cannot be undone.</p>`, `<button class="btn" value="x">Cancel</button><button class="btn danger" value="ok">Delete permanently</button>`, () => { S.trash = S.trash.filter(c => !S.sel.has(c.id)); S.sel.clear(); render(); }); },
  restore: el => { const id = el.closest('[data-clip]').dataset.clip, c = S.trash.find(x => x.id === id); S.trash = S.trash.filter(x => x !== c); S.clips.push(c); render(); toast(`“${esc(title(c))}” is back in the library.`, { icon: 'undo-2' }); },
  fav: el => { const c = S.clips.find(x => x.id === el.closest('[data-clip]').dataset.clip); if (!c) return; c.fav = !c.fav; el.setAttribute('aria-pressed', c.fav); if (S.lib.section === 'fav') render(); },
  'pv-mute': el => { hv.muted = !hv.muted; el.innerHTML = ic(hv.muted ? 'volume-x' : 'volume-2'); },
  copy: el => copyLink(cOf(el)), up: el => upload(cOf(el)),
  rename: el => { const card = el.closest('[data-clip]'), c = cOf(el), h = $('h3, .lr-t b', card); const i = document.createElement('input'); i.className = 'in ren-i'; i.value = c.title; i.maxLength = 80; i.placeholder = 'Untitled'; i.setAttribute('aria-label', 'Clip title'); h.replaceWith(i); i.focus(); i.select(); let done; const end = ok => { if (done) return; done = true; if (ok) c.title = i.value.trim(); render(); }; i.onclick = e => e.preventDefault(); i.onblur = () => end(true); i.onkeydown = e => { e.stopPropagation(); if (e.key === 'Enter') end(true); if (e.key === 'Escape') end(false); }; },
  'c-menu': el => { const id = el.closest('[data-clip]').dataset.clip, c = clipBy(id); if (!c) return menu(el, [{ label: 'Restore', icon: 'undo-2', act: () => A.restore(el) }], 'right'); menu(el, [{ label: 'Trim and edit', icon: 'scissors', act: () => location.hash = '#/editor/' + id }, { label: 'Change the title', icon: 'pencil', act: () => A.rename($(`[data-clip="${id}"] [data-a=c-menu]`)) }, { label: c.fav ? 'Remove from favorites' : 'Add to favorites', icon: 'star', act: () => { c.fav = !c.fav; render(); } }, { label: 'Move to an album', icon: 'folder', act: () => albumMenu($(`[data-clip="${id}"] [data-a=c-menu]`), [id]) }, { label: 'Show in folder', icon: 'folder-open', act: () => toast(`File: <code>${esc(S.set.dir)}\\${esc(gname(c.game))}\\${id}.mp4</code>`, { icon: 'folder-open' }) }, '-', { label: 'Move to trash', icon: 'trash-2', danger: true, act: () => trashClips([id]) }], 'right'); },
  album: () => newAlbum(), 'open-album': el => { S.lib.section = el.dataset.v; location.hash = '#/library'; }, import: () => $('#file').click(),
  // Player
  'p-play': () => Player.toggle(), 'p-mute': () => { Player.off = !Player.off; Player.vol(); }, 'p-seek': el => { Player.seek(+el.dataset.t); $('#vid').play().catch(() => {}); $('#player').scrollIntoView({ block: 'nearest', behavior: 'smooth' }); },
  'p-rate': el => menu(el, [0.25, 0.5, 1, 1.5, 2].map(r => ({ label: r + '×', on: $('#vid').playbackRate === r, act: () => { $('#vid').playbackRate = r; $('#rate').textContent = r + '×'; } })), 'right'),
  'p-qual': el => { const c = Player.c, l = ['4K', '1440p', '1080p', '720p', '480p'], cur = el.textContent; menu(el, l.slice(l.indexOf(c.res)).map((q, i) => ({ label: q, hint: i ? '' : 'original', on: cur === q, act: () => { $('#qual').textContent = q; } })), 'right'); },
  'p-loop': el => { Player.loop = !Player.loop; el.setAttribute('aria-pressed', Player.loop); },
  'p-full': () => document.fullscreenElement ? document.exitFullscreen() : $('#player').requestFullscreen?.(),
  stamp: () => { const t = $('.cform textarea'), s = '@' + tc(Player.now()) + ' '; t.setRangeText(s, t.selectionStart, t.selectionEnd, 'end'); t.focus(); },
  embed: el => { const c = cOf(el) || clipBy(route[1]), code = `<iframe src="${linkOf(c)}/embed" width="640" height="360" allowfullscreen></iframe>`; const d = dialog('Embed the clip', `<p>Paste this code on your page.${c.up ? '' : ' It works after the clip is uploaded.'}</p><textarea class="in code" rows="3" readonly aria-label="Code">${esc(code)}</textarea>`, `<button class="btn" value="x">Close</button><button class="btn pri" value="ok">Copy code</button>`, async () => { try { await navigator.clipboard.writeText(code); toast('The code is on the clipboard.', { icon: 'code' }); } catch { toast('The code could not be copied. Copy it from the window by hand.', { icon: 'triangle-alert', kind: 'bad' }); } }); $('textarea', d).select(); },
  'w-menu': el => { const c = cOf(el); menu(el, c.local ? [{ label: 'Show in the library', icon: 'clapperboard', act: () => location.hash = '#/library' }, { label: 'Move to trash', icon: 'trash-2', danger: true, act: () => { location.hash = '#/library'; setTimeout(() => trashClips([c.id]), 30); } }] : [{ label: 'Save for later', icon: 'bookmark', on: S.saves.has(c.id), act: () => S.saves.has(c.id) ? S.saves.delete(c.id) : S.saves.add(c.id) }, { label: 'Report the clip', icon: 'flag', danger: true, act: () => A.report() }], 'right'); },
  report: () => dialog('Report the clip', `<fieldset class="vis"><legend>What is wrong?</legend>${['Harassment or hate speech', 'Cheating in the game', 'Someone else’s material', 'Spam'].map((l, i) => `<label><input type="radio" name="r" ${i ? '' : 'checked'}><span><b>${l}</b></span></label>`).join('')}</fieldset>`, `<button class="btn" value="x">Cancel</button><button class="btn pri" value="ok">Send the report</button>`, () => toast('Report sent. The author will not see who sent it.', { icon: 'flag' })),
  // Profile and friends
  'prof-tab': el => { S.profTab = el.dataset.v; render(); },
  'edit-prof': () => { const u = USERS[ME]; dialog('Edit profile', `<label class="fld"><span>Nickname</span><input class="in" name="nick" required maxlength="24" value="${esc(u.nick)}"></label><label class="fld"><span>About you</span><textarea class="in" name="bio" rows="3" maxlength="160">${esc(u.bio)}</textarea></label><fieldset class="bns"><legend>Banner</legend>${['5-02', '2-10', '3-20', '6-10', '4-20'].map(b => `<label><input type="radio" name="b" value="banner-${b}.jpg" ${u.banner === `banner-${b}.jpg` ? 'checked' : ''}><img src="media/thumb-${b}.jpg" alt="Frame from the game ${GAMES[Object.keys(GAMES).find(g => GAMES[g].scene == b[0])].name}"></label>`).join('')}</fieldset>`, `<button class="btn" value="x" formnovalidate>Cancel</button><button class="btn pri" value="ok">Save profile</button>`, d => { const f = new FormData($('form', d)); u.nick = f.get('nick').trim() || u.nick; u.bio = f.get('bio').trim(); u.banner = f.get('b'); render(); toast('Profile saved.'); }); },
  msg: el => { const u = el.dataset.v; closePop(); dialog(`Message to ${esc(USERS[u].nick)}`, `<textarea class="in" rows="3" maxlength="500" required placeholder="Write something or paste a clip link" aria-label="Message text"></textarea>`, `<button class="btn" value="x" formnovalidate>Cancel</button><button class="btn pri" value="ok">Send</button>`, () => toast(`Message to ${esc(USERS[u].nick)} sent.`, { icon: 'send' })); },
  invite: el => { S.friends.sent.add(el.dataset.v); render(); toast(`Invitation to ${esc(USERS[el.dataset.v].nick)} sent.`, { icon: 'user-plus' }); }, cancel: el => { S.friends.sent.delete(el.dataset.v); delete USERS[el.dataset.v].invite; render(); },
  accept: el => { const u = USERS[el.dataset.v]; delete u.invite; u.friend = true; render(); toast(`${esc(u.nick)} is on your friends list.`, { icon: 'user-check' }); }, decline: el => { delete USERS[el.dataset.v].invite; render(); },
  'f-tab': el => { S.friends.tab = el.dataset.v; if (S.demo === 'empty' && el.dataset.v === 'find') S.demo = 'data'; if (route[1]) history.replaceState(0, '', '#/friends'), route[1] = '', lastHash = location.hash; render(); if (el.dataset.v === 'find') $('#fq')?.focus(); },
  'f-menu': el => { const u = el.dataset.v; menu(el, [{ label: 'View profile', icon: 'user', act: () => location.hash = '#/profile/' + u }, { label: 'Invite to a game', icon: 'gamepad-2', act: () => toast(`Game invitation sent: ${esc(USERS[u].nick)}.`, { icon: 'gamepad-2' }) }, '-', { label: 'Remove from friends', icon: 'x', danger: true, act: () => { USERS[u].friend = false; render(); toast(`${esc(USERS[u].nick)} is no longer on the list.`, { icon: 'users', actions: [['Undo', () => { USERS[u].friend = true; render(); }]] }); } }], 'right'); },
  // Settings
  sw: el => { setV(el.dataset.k, el.getAttribute('aria-checked') !== 'true'); render(); $(`[data-a=sw][data-k=${el.dataset.k}]`)?.focus({ preventScroll: true }); }, seg: el => { setV(el.dataset.k, el.dataset.v); render(); $(`[data-a=seg][data-k=${el.dataset.k}][aria-checked=true]`)?.focus({ preventScroll: true }); },
  's-save': () => { S.saved = { ...S.set }; S.rec.buf = Math.min(S.rec.buf, S.saved.buffer); render(); toast('Settings saved.'); }, 's-undo': () => { S.set = { ...S.saved }; render(); },
  hk: el => { el.classList.add('cap'); el.textContent = 'Press keys'; const k = el.dataset.k; let over = false; const end = () => { over = true; removeEventListener('keydown', on, true); removeEventListener('pointerdown', off, true); render(); $(`[data-a=hk][data-k=${k}]`)?.focus({ preventScroll: true }); }; const off = () => end(); const on = e => { e.preventDefault(); e.stopPropagation(); if (['Control', 'Shift', 'Alt', 'Meta'].includes(e.key)) return; if (e.key === 'Escape') return end(); S.set[k] = e.key === 'Backspace' ? '' : combo(e); end(); }; addEventListener('keydown', on, true); setTimeout(() => { if (!over) addEventListener('pointerdown', off, true); }); },
  mictest: el => { const on = el.getAttribute('aria-pressed') !== 'true'; el.setAttribute('aria-pressed', on); el.textContent = on ? 'Stop' : 'Test'; clearInterval(A._m); if (!on) return $$('#lvl i').forEach(i => i.className = ''); let n = 0; A._m = setInterval(() => { const l = $$('#lvl i'); if (!l.length) return clearInterval(A._m); const v = PEAKS[1].mic[n++ % 480] / 100 * S.set.micVol / 100 * 26; l.forEach((x, i) => x.className = i < v ? i > 20 ? 'hot' : 'on' : ''); }, 60); },
  ding: () => { const s = S.set.sound; S.set.sound = true; beep(); S.set.sound = s; }, pickdir: () => toast('The system folder picker opens here.', { icon: 'folder-open' }), probe: () => toast('Everything works.', { icon: 'check' }), export: () => toast('The archive is being prepared. We will let you know when it is ready.', { icon: 'download' }), logout: () => toast('There is no real account in the prototype.', { icon: 'log-out' }), drive: () => toast('The browser opens here with the Google sign-in.', { icon: 'cloud' }),
  pass: () => dialog('Change password', `<label class="fld"><span>Current password</span><input class="in" type="password" required autocomplete="off"></label><label class="fld"><span>New password, at least 10 characters</span><input class="in" type="password" required minlength="10" autocomplete="off"></label>`, `<button class="btn" value="x" formnovalidate>Cancel</button><button class="btn pri" value="ok">Change password</button>`, () => toast('Password changed.', { icon: 'key-round' })),
  // Editor
  'e-tool': el => { E.tool = el.dataset.v; Ed.tool(); }, 'e-play': () => Ed.toggle(), 'e-step': el => { Ed.pause(); Ed.seek(Ed.t() + el.dataset.v / 30); }, 'e-in': () => { Ed.pause(); Ed.setTrim('in', Ed.t()); Ed.commit(); }, 'e-out': () => { Ed.pause(); Ed.setTrim('out', Ed.t()); Ed.commit(); }, 'e-zoom': el => Ed.zoom(+el.dataset.v), 'e-undo': () => Ed.go(-1), 'e-redo': () => Ed.go(1),
  'e-last': el => { E.out = E.c.dur; Ed.setTrim('in', E.c.dur - el.dataset.v); Ed.commit(); }, 'e-reset': () => { E.in = 0; E.out = E.c.dur; Ed.setTrim('in', 0); Ed.commit(); }, 'e-ratio': el => { E.ratio = el.dataset.v; Ed.tool(); Ed.look(); Ed.commit(); },
  'e-text': () => { const t = { id: 't' + Date.now(), text: 'Your text', x: 50, y: 50, size: 9, style: 'plain', color: '#ffffff', a: clamp(Ed.t(), E.in, Math.max(E.in, E.out - 2)), b: 0 }; t.b = Math.min(E.out, t.a + 5); const cw = RATIOS[E.ratio][0] / (16 / 9); if (cw < 1) { t.x = (100 - cw * 100) * E.pan / 100 + cw * 50; t.size = 6; } E.texts.push(t); Ed.pick(t.id); Ed.commit(); $('#ttx').focus(); $('#ttx').select(); }, 'e-tdel': () => { E.texts = E.texts.filter(t => t.id !== E.sel); E.sel = null; Ed.tool(); Ed.look(); Ed.commit(); },
  'e-style': el => { E.texts.find(t => t.id === E.sel).style = el.dataset.v; Ed.tool(); Ed.look(); Ed.commit(); }, 'e-color': el => { E.texts.find(t => t.id === E.sel).color = el.dataset.v; Ed.tool(); Ed.look(); Ed.commit(); }, 'e-filter': el => { E.f = { n: el.dataset.v, v: [...FILTERS[el.dataset.v][1]] }; Ed.tool(); Ed.look(); Ed.commit(); },
  'e-mute': el => { const k = el.dataset.k; E.mute[k] = !E.mute[k]; Ed.muteIcons(); Ed.vols(); Ed.wave(k); Ed.commit(); }, 'e-master': () => { Ed.mm = !Ed.mm; Ed.vols(); }, 'e-full': () => document.fullscreenElement ? document.exitFullscreen() : $('#stage').requestFullscreen?.(),
  'e-link': () => E.c.up && !E.c.wip && sig() === E.base ? copyLink(E.c) : publish(true),
  'e-copy': () => { const o = Ed.result({ id: 'k' + Date.now(), at: Date.now(), up: false, likes: 0, views: 0, comments: [] }); o.title = o.title ? o.title + ' (copy)' : ''; const k = editOf(); o.edit = { ...k, in: 0, out: o.dur, texts: k.texts.map(t => ({ ...t, a: t.a - k.in, b: t.b - k.in })) }; S.clips.unshift(o); E.base = sig(); Ed.link(); toast(`The copy is in the library, ${tc(o.dur)}. The original is unchanged.`, { icon: 'copy', actions: [['Show', () => location.hash = '#/library']] }); },
};
const editOf = () => ({ ...JSON.parse(snap()), ...Ed.out() });
/* Publishing saves the edit next to the clip. The file on the disk, its length and size stay unchanged. */
function publish(copy) {
  const c = E.c, was = c.up, me = E, b = $('#pub'), l = $('span', b), k = $('#elink'), { title: t, tags, vis } = Ed.result(), edit = editOf();
  if (jobs[c.id]) return; Ed.pause(); E.base = sig(); b.disabled = k.disabled = true; c.up = false;
  const h = e => { if (e.detail.c === c && e.detail.p !== undefined && l.isConnected) l.textContent = `Publishing ${Math.round(e.detail.p)}%`; };
  const end = () => { removeEventListener('upload', h); b.disabled = k.disabled = false; l.textContent = 'Publish'; if (E === me && k.isConnected) Ed.link(); };
  addEventListener('upload', h);
  upload(c, () => {
    Object.assign(c, { title: t, tags, vis, edit, wip: null, up: true, draft: false, views: was ? c.views : 0 }); end();
    if (copy) return copyLink(c);
    toast(`Published. ${AUD[vis]}`, { icon: 'globe', actions: [['Copy link', () => copyLink(c)]] }); if (E === me) location.hash = '#/clip/' + c.id;
  }, () => { c.up = was; if (E === me) E.base = ''; end(); });
}

const INP = {
  'l-q': el => { S.lib.q = el.value; const p = el.selectionStart; render(); const i = $('#lq'); if (i) { i.focus(); i.setSelectionRange(p, p); } }, 'f-q': el => { S.friends.q = el.value; const p = el.selectionStart; render(); const i = $('#fq'); i.focus(); i.setSelectionRange(p, p); },
  'g-q': el => { const q = el.value.trim().toLowerCase(); closePop(); if (!q) return; const u = Object.keys(USERS).filter(k => USERS[k].nick.toLowerCase().includes(q)).slice(0, 3), g = Object.keys(GAMES).filter(k => GAMES[k].name.toLowerCase().includes(q)).slice(0, 2), c = allClips().filter(k => title(k).toLowerCase().includes(q)).slice(0, 5); const box = el.closest('.srch'); pop(box, (c.length + u.length + g.length) ? c.map(k => `<a class="res" href="#/clip/${k.id}"><img src="${thumb(k)}" alt=""><span><b>${esc(title(k))}</b><small>${k.local ? 'On the disk' : USERS[k.user].nick}, ${gname(k.game)}</small></span></a>`).join('') + u.map(k => `<a class="res" href="#/profile/${k}">${av(k)}<span><b>${USERS[k].nick}</b><small>${plays(k)}</small></span></a>`).join('') + g.map(k => `<button class="res" data-a="go-game" data-v="${k}">${gi(k)}<span><b>${GAMES[k].name}</b><small>Game</small></span></button>`).join('') : `<p class="none">Nothing matches “${esc(el.value)}”.</p>`, 'results', 'right'); },
  rng: el => { const k = el.dataset.k; S.set[k] = +el.value; if (k === 'buffer') S.set.clip = Math.min(S.set.clip, S.set.buffer < 60 ? 30 : S.set.buffer < 120 ? 60 : 120); const o = $(`[data-o=${k}]`); if (o) o.textContent = el.dataset.u === 't' ? tc(+el.value) : el.value + el.dataset.u; if ($('[data-o=mem]')) $('[data-o=mem]').textContent = bufMb() + ' MB'; dirty(); }, txt: el => { S.set[el.dataset.k] = el.value; dirty(); },
  'e-vol': el => { E.vol[el.dataset.k] = +el.value; E.mute[el.dataset.k] = false; Ed.muteIcons(); Ed.vols(); Ed.wave(el.dataset.k); }, 'e-pan': el => { E.pan = +el.value; Ed.look(); }, 'e-size': el => { E.texts.find(t => t.id === E.sel).size = +el.value; Ed.look(); }, 'e-txt': el => { E.texts.find(t => t.id === E.sel).text = el.value; Ed.look(); }, 'e-fv': el => { E.f.v[el.dataset.k] = +el.value; E.f.n = ''; $(`[data-o=f${el.dataset.k}]`).textContent = el.value + '%'; $$('.filts button').forEach(b => b.setAttribute('aria-checked', false)); Ed.look(); },
  'e-meta': el => { E[el.dataset.k] = el.value; if (el.dataset.k === 'title') $('.ed-h h1').textContent = el.value || 'Untitled'; if (el.dataset.k === 'vis') { $('.visc select').value = el.value; $$('.ed .vis input').forEach(r => r.checked = r.value === el.value); } Ed.link(); },
};
const dirty = () => { const d = JSON.stringify(S.set) !== JSON.stringify(S.saved), b = $('.savebar'); b.classList.toggle('on', d); b.inert = !d; };
const SUB = {
  comment: f => { const c = clipBy(route[1]), t = f.t.value.trim(); if (!t) return; c.comments.push({ u: ME, at: Date.now(), text: t }); f.reset(); $('#coms').innerHTML = comments(c); $('#cc').textContent = c.comments.length; },
  publish: () => publish(false),
};

document.addEventListener('click', e => { const el = e.target.closest('[data-a]'); if (popEl && e.target.closest('.pop a')) setTimeout(closePop); if (!el || el.disabled) return; const f = A[el.dataset.a]; if (!f) return; if (el.closest('a') !== null || el.tagName === 'BUTTON') e.preventDefault(); if (el.closest('.results')) closePop(); f(el, e); });
document.addEventListener('input', e => { const el = e.target; if (el.type === 'range') el.style.setProperty('--p', (el.value - el.min) / (el.max - el.min) * 100 + '%'); INP[el.dataset?.n]?.(el); });
document.addEventListener('change', e => { const el = e.target; if (el.dataset?.c === 'set') { setV(el.dataset.k, el.value); render(); } if (el.dataset?.k === 'buffer') { render(); $('[data-k=buffer]').focus({ preventScroll: true }); } if (['e-vol', 'e-pan', 'e-size', 'e-txt', 'e-fv'].includes(el.dataset?.n)) Ed.commit(); });
document.addEventListener('submit', e => { const f = SUB[e.target.dataset?.s]; if (f) { e.preventDefault(); f(e.target); } });
$('#file').addEventListener('change', e => { const fs = [...e.target.files]; if (!fs.length) return; const cs = fs.map(f => local(null, f.name.replace(/\.[^.]+$/, ''), 0, 0, 10, 0, { url: URL.createObjectURL(f), poster: 'assets/file.svg', mb: +(f.size / 1048576).toFixed(1), needDur: true })); Promise.all(cs.map(c => new Promise(r => { const v = document.createElement('video'); v.preload = 'auto'; v.muted = true; v.src = c.url; v.onloadeddata = () => { c.dur = v.duration || 10; c.needDur = false; c.res = v.videoHeight >= 2100 ? '4K' : v.videoHeight >= 1400 ? '1440p' : v.videoHeight >= 1000 ? '1080p' : '720p'; v.currentTime = Math.min(1, c.dur / 2); }; v.onseeked = () => { const k = document.createElement('canvas'); k.width = 640; k.height = 360; k.getContext('2d').drawImage(v, 0, 0, 640, 360); try { c.poster = k.toDataURL('image/jpeg', 0.8); } catch {} r(); }; v.onerror = () => { c.bad = true; r(); }; }))).then(() => { const ok = cs.filter(c => !c.bad); S.clips.unshift(...ok); S.demo = 'data'; if (ok.length < cs.length) toast('Some files cannot be read. Use MP4 or WebM.', { icon: 'triangle-alert', kind: 'bad' }); if (ok.length) toast(`Imported ${ok.length} ${pl(ok.length, 'file', 'files')}.`, { icon: 'upload', actions: ok.length === 1 ? [['Trim', () => location.hash = '#/editor/' + ok[0].id]] : [] }); render(); }); e.target.value = ''; });
addEventListener('keydown', e => {
  if (e.key === 'Escape' && popEl) { e.preventDefault(); return closePop(true); }
  if (document.querySelector('dialog[open]')) return;
  const hot = combo(e); if (hot === S.saved.hkClip) { e.preventDefault(); if (!e.repeat) saveClip(); return; } if (hot === S.saved.hkRec) { e.preventDefault(); if (!e.repeat) A.long(); return; }
  const typing = /^(INPUT|TEXTAREA|SELECT)$/.test(e.target.tagName) && e.target.type !== 'range' && e.target.type !== 'radio';
  if (typing) return; if (e.ctrlKey && e.key === 'k') { e.preventDefault(); return $('#gq').focus(); }
  const ed = route[0] === 'editor' && E && $('#stage'), w = route[0] === 'clip' && $('#player');
  if (e.key === ' ' && (ed || w) && !e.target.closest('button,a,[role=slider]')) { e.preventDefault(); ed ? Ed.toggle() : Player.toggle(); }
  if ((e.key === 'ArrowLeft' || e.key === 'ArrowRight') && e.target.type !== 'range' && !popEl && !e.target.closest('[role=radiogroup],[role=tablist]')) { const d = e.key === 'ArrowLeft' ? -1 : 1; if (ed) { e.preventDefault(); Ed.pause(); Ed.seek(Ed.t() + d / 30); } else if (w) { e.preventDefault(); Player.seek(Player.now() + d * 5); } }
  if (e.target.closest?.('[role=radiogroup],[role=tablist]') && /^Arrow/.test(e.key)) { const g = e.target.closest('[role=radiogroup],[role=tablist]'), b = $$('button', g), i = b.indexOf(e.target); if (i >= 0) { e.preventDefault(); b[(i + (/Left|Up/.test(e.key) ? -1 : 1) + b.length) % b.length].focus(); } }
  if (ed) { if (e.key === 'i') A['e-in'](); if (e.key === 'o') A['e-out'](); if (e.ctrlKey && e.key === 'z') { e.preventDefault(); Ed.go(-1); } if (e.ctrlKey && e.key === 'y') { e.preventDefault(); Ed.go(1); } if (e.key === 'Delete' && E.sel) A['e-tdel'](); }
  if (route[0] === 'library' && S.sel.size) { if (e.key === 'Delete' && S.lib.section !== 'trash') trashClips(selIds()); if (e.key === 'Escape') A.unpick(); }
});
let wasWide = innerWidth > 1100; addEventListener('resize', () => { const w = innerWidth > 1100; if (w !== wasWide) { wasWide = w; S.panelOpen = null; if (route[0] !== 'editor' && route[0] !== 'clip') render(); } });
nav();
