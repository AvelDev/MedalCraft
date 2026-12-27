// Views. Each returns { panel, main } as HTML; mount() connects what has to be live.
const V = {};
const gameTiles = (cur, act, games = Object.keys(GAMES)) => `<div class="tiles" role="group" aria-label="Game filter"><button class="tile" data-a="${act}" data-v="" aria-pressed="${!cur}"><span class="gi">${ic('gamepad-2')}</span>All</button>${games.map(g => `<button class="tile" data-a="${act}" data-v="${g}" aria-pressed="${cur === g}">${gi(g)}${GAMES[g].name}</button>`).join('')}</div>`;
const tabs = (cur, act, list) => `<div class="tabs" role="tablist">${list.map(([v, l, n]) => `<button role="tab" aria-selected="${cur === v}" data-a="${act}" data-v="${v}">${l}${n ? `<span class="cnt">${n}</span>` : ''}</button>`).join('')}</div>`;
const plays = u => USERS[u].status === 'online' ? (USERS[u].game ? 'Playing ' + GAMES[USERS[u].game].name : 'Online') : 'Offline, ' + (USERS[u].seen || 'recently');

function feedCard(c) {
  const like = S.likes.has(c.id), save = S.saves.has(c.id);
  return `<article class="card feed" data-clip="${c.id}">
    <a class="th" href="#/clip/${c.id}" data-pv="${c.id}" aria-label="Open: ${esc(title(c))}"><img src="${thumb(c)}" alt="" loading="lazy"><span class="dur">${tc(cut(c).dur)}</span><i class="pvb"></i></a>
    <div class="fb">
      <a href="#/profile/${c.user}" class="fa" aria-label="Profile: ${USERS[c.user].nick}">${av(c.user)}</a>
      <div class="fm"><h3><a href="#/clip/${c.id}">${esc(title(c))}</a></h3>
        <p class="meta"><a href="#/profile/${c.user}">${USERS[c.user].nick}</a><span>${ago(c.at)}</span></p>
        <p class="meta">${gi(c.game, 'xs')}<span>${gname(c.game)}</span></p></div>
    </div>
    <div class="acts">
      <button class="act ${like ? 'on' : ''}" data-a="like" aria-pressed="${like}" aria-label="Like">${ic('heart')}<span>${num(likesOf(c))}</span></button>
      <a class="act" href="#/clip/${c.id}" aria-label="Comments: ${c.comments.length}">${ic('message-circle')}<span>${c.comments.length}</span></a>
      <button class="act" data-a="share">${ic('share-2')}<span>Share</span></button>
      <button class="act end ${save ? 'on' : ''}" data-a="save" aria-pressed="${save}" aria-label="Save for later" title="Save for later">${ic('bookmark')}</button>
    </div></article>`;
}

/* ============ 1. Home ============ */
V.home = () => {
  const { tab, game } = S.home, on = Object.keys(USERS).filter(u => USERS[u].friend && USERS[u].status === 'online' && S.demo !== 'empty');
  let l = S.feed.slice();
  if (tab === 'following') l = l.filter(c => S.follows.has(c.user)).sort((a, b) => b.at - a.at);
  if (tab === 'popular') l.sort((a, b) => b.views - a.views);
  if (tab === 'your-games') l = l.filter(c => ['s9', 'gt', 'pol'].includes(c.game));
  if (game) l = l.filter(c => c.game === game);
  const body = S.demo === 'loading' ? skel(8) : S.demo === 'error' ? failed('The clips could not be loaded', 'The community server does not respond. Recording and the library on the disk work as usual.')
    : S.demo === 'empty' || !l.length ? (game && S.demo !== 'empty' ? empty('gamepad-2', `Nothing here from ${gname(game)}`, 'Choose another game or look at the popular clips.', `<button class="btn" data-a="h-game" data-v="">Show all games</button>`)
      : empty('users', 'Start with a few friends', 'Clips from people you follow appear here. Until then, see what is popular.', `<a class="btn pri" href="#/friends/find">${ic('user-plus')}Find friends</a><button class="btn" data-a="h-tab" data-v="popular">Popular now</button>`))
      : `<div class="grid">${l.map(feedCard).join('')}</div>`;
  return {
    panel: `<header><h2>Friends online</h2><a class="ib" href="#/friends" aria-label="All friends" title="All friends">${ic('users')}</a></header>
      ${on.length ? '' : '<p class="pnone">Nobody is here yet.</p>'}<ul class="plist">${on.map(u => `<li><a href="#/profile/${u}">${av(u, '', true)}<span><b>${USERS[u].nick}</b><small>${plays(u)}</small></span></a></li>`).join('')}</ul>
      <h3 class="pt">New on this computer</h3>${S.demo === 'empty' ? `<p class="pnone">Press ${S.saved.hkClip} in a game and the clip appears here.</p>` : ''}<ul class="mini">${(S.demo === 'empty' ? [] : S.clips).slice().sort((a, b) => b.at - a.at).slice(0, 3).map(c => `<li data-clip="${c.id}"><a href="#/editor/${c.id}"><img src="${thumb(c)}" alt=""><span><b>${esc(title(c))}</b><small>${gname(c.game)}, ${ago(c.at)}</small></span></a><button class="ib sm" data-a="copy" aria-label="${copyLabel(c)}: ${esc(title(c))}" title="${copyLabel(c)}">${ic('link')}</button></li>`).join('')}</ul>
      <div class="pfoot"><a class="btn wide" href="#/library">${ic('clapperboard')}Open the library</a></div>`,
    main: `<div class="page"><h1 class="vh">Home</h1>${tabs(tab, 'h-tab', [['for-you', 'For you'], ['following', 'Following'], ['popular', 'Popular now'], ['your-games', 'Your games']])}
      ${gameTiles(game, 'h-game', tab === 'your-games' ? ['s9', 'gt', 'pol'] : undefined)}${body}</div>`,
  };
};

/* ============ 2. Library ============ */
const SECT = { all: 'All', shots: 'Screenshots', drafts: 'Drafts', trash: 'Trash', fav: 'Favorites', up: 'Uploaded' };
function libList() {
  const L = S.lib, now = day0(Date.now());
  let l = L.section === 'trash' ? S.trash.slice() : S.clips.slice();
  if (L.section === 'drafts') l = l.filter(c => c.draft || c.wip); if (L.section === 'fav') l = l.filter(c => c.fav); if (L.section === 'up') l = l.filter(c => c.up);
  if (L.section.startsWith('a')&& L.section !== 'all') l = l.filter(c => c.album === L.section);
  if (L.game) l = l.filter(c => c.game === L.game);
  if (L.status) l = l.filter(c => L.status === 'up' ? c.up : L.status === 'draft' ? c.draft || c.wip : !c.up && !c.draft);
  if (L.date) l = l.filter(c => c.at >= now - (+L.date - 1) * D);
  if (L.q) { const q = L.q.toLowerCase(); l = l.filter(c => (title(c) + ' ' + gname(c.game) + ' ' + c.tags.join(' ')).toLowerCase().includes(q)); }
  const f = { new: (a, b) => b.at - a.at, old: (a, b) => a.at - b.at, big: (a, b) => b.mb - a.mb, long: (a, b) => b.dur - a.dur };
  return l.sort(f[L.sort]);
}
const chk = c => `<button class="chk" role="checkbox" aria-checked="${S.sel.has(c.id)}" data-a="pick" aria-label="Select: ${esc(title(c))}">${ic('check')}</button>`;
function libCard(c, head) {
  const p = S.uploads[c.id], tr = S.lib.section === 'trash';
  return `<div class="cell">${head === undefined ? '' : `<div class="ghead">${head}</div>`}
  <article class="card lib ${S.sel.has(c.id) ? 'sel' : ''} ${S.fresh === c.id ? 'fresh' : ''}" data-clip="${c.id}">
    <div class="th" data-pv="${c.id}"><a href="#/${tr ? 'library' : (c.draft ? 'editor/' : 'clip/') + c.id}" aria-label="Open: ${esc(title(c))}"><img src="${thumb(c)}" alt="" loading="lazy"></a>${chk(c)}
      <button class="fav" data-a="fav" aria-pressed="${c.fav}" aria-label="Favorite">${ic('star')}</button><button class="pvm" data-a="pv-mute" aria-label="Preview sound">${ic('volume-x')}</button><span class="dur">${tc(c.dur)}</span><i class="pvb"></i><i class="up-bar" ${p === undefined ? 'hidden' : ''} style="--p:${p || 0}%"></i></div>
    <div class="lb"><div class="lt"><h3 class="${c.title ? '' : 'un'}">${esc(title(c))}</h3>${tr ? '' : `<button class="ib sm ren" data-a="rename" aria-label="Change the title">${ic('pencil')}</button>`}<button class="ib sm more" data-a="c-menu" aria-haspopup="menu" aria-label="More">${ic('ellipsis-vertical')}</button></div>
      <p class="meta">${gi(c.game, 'xs')}${where(c)}<span>${ago(c.at)}</span><span>${mbs(c.mb)}</span><span>${c.res} ${c.fps}fps</span></p></div>
    ${tr ? `<div class="lf"><button class="copy" data-a="restore">${ic('undo-2')}<span>Restore</span></button></div>` : `<div class="lf"><button class="copy" data-a="copy">${ic('copy')}<span class="copy-l">${p === undefined ? copyLabel(c) : `Uploading ${Math.round(p)}%`}</span></button><a class="ib" href="#/editor/${c.id}" aria-label="Trim" title="Trim">${ic('scissors')}</a><button class="ib" data-a="up" ${c.up ? 'disabled' : ''} aria-label="Upload" title="${c.up ? 'The clip is already uploaded' : 'Upload'}">${ic(c.up ? 'check' : 'cloud-upload')}</button></div>`}
  </article></div>`;
}
const libRow = c => `<tr data-clip="${c.id}" class="${S.sel.has(c.id) ? 'sel' : ''}"><td>${chk(c)}</td><td class="lr-t"><a href="#/${c.draft ? 'editor' : 'clip'}/${c.id}"><img src="${thumb(c)}" alt=""><b class="${c.title ? '' : 'un'}">${esc(title(c))}</b></a></td><td><span class="gm">${gi(c.game, 'xs')}${gname(c.game)}</span></td><td>${where(c)}</td><td class="n">${tc(c.dur)}</td><td class="n">${c.res} ${c.fps}</td><td class="n">${mbs(c.mb)}</td><td class="n">${ago(c.at)}</td><td class="ra"><button class="ib sm" data-a="copy" aria-label="${copyLabel(c)}" title="${copyLabel(c)}">${ic('link')}</button><a class="ib sm" href="#/editor/${c.id}" aria-label="Trim" title="Trim">${ic('scissors')}</a><button class="ib sm" data-a="c-menu" aria-haspopup="menu" aria-label="More">${ic('ellipsis-vertical')}</button></td></tr>`;

V.library = () => {
  const L = S.lib, l = S.demo === 'empty' ? [] : libList(), nav = (v, icon, n, label = SECT[v]) => `<button class="nv" data-a="l-sec" data-v="${v}" aria-current="${L.section === v ? 'page' : 'false'}">${ic(icon)}<span>${label}</span>${n && S.demo !== 'empty' ? `<small>${n}</small>` : ''}</button>`;
  const fb = (k, icon, label, on) => `<button class="fbtn ${on ? 'on' : ''}" data-a="l-f" data-k="${k}" aria-haspopup="menu" aria-expanded="false" aria-label="${{ game: 'Game', date: 'Date', status: 'Status', sort: 'Order' }[k]}: ${on || k === 'sort' ? label : 'all'}" title="${{ game: 'Game', date: 'Date', status: 'Status', sort: 'Order' }[k]}">${ic(icon)}<span>${label}</span>${ic('chevron-down', 'ch')}</button>`;
  const dl = { '': 'Date', 1: 'Today', 7: 'Last 7 days', 30: 'Last 30 days' }, sl = { '': 'Status', disk: 'Not uploaded', up: 'Uploaded', draft: 'Drafts' }, ol = { new: 'Newest', old: 'Oldest', big: 'Largest', long: 'Longest' };
  const filt = L.game || L.date || L.status || L.q; let body, prev = '';
  const secTitle = SECT[L.section] || S.albums.find(a => a.id === L.section)?.name || 'All';
  if (S.demo === 'loading') body = skel(8);
  else if (S.demo === 'error') body = failed('The clip folder cannot be read', `<code>${esc(S.set.dir)}</code> does not respond. Connect the disk or choose another folder in the <a href="#/settings/storage">storage settings</a>.`);
  else if (L.section === 'shots' && S.demo !== 'empty') body = `<div class="grid">${S.shots.map(s => `<div class="cell"><div class="ghead"><b>${dayName(s.at)}</b> ${gname(s.game)}</div><figure class="card shot"><div class="th"><img src="media/${s.img}" alt="Screenshot from ${gname(s.game)}"></div><figcaption class="meta">${gi(s.game, 'xs')}<span>${mbs(s.mb)}</span><span>${ago(s.at)}</span><a class="ib sm end" href="media/${s.img}" download aria-label="Download the screenshot">${ic('download')}</a></figcaption></figure></div>`).join('')}</div>`;
  else if (!l.length) body = filt && S.demo !== 'empty' ? empty('search', 'No clip matches', 'Change the filters or clear them all.', `<button class="btn" data-a="l-clear">Clear the filters</button>`)
    : L.section === 'trash' ? empty('trash-2', 'The trash is empty', 'Deleted clips wait here for 30 days. Until then you can restore them.')
      : L.section !== 'all' ? empty('folder-open', `There is nothing yet in “${esc(secTitle)}”`, 'Select clips in the library and move them here, or use the menu on a card.', `<button class="btn" data-a="l-sec" data-v="all">All clips</button>`)
        : empty('clapperboard', `Your first clip is waiting for you to press ${S.saved.hkClip || 'the button'}`, `While a game runs, the last ${tc(S.saved.buffer)} of play is in memory. Press <kbd>${S.saved.hkClip}</kbd> to save it here.`, `<button class="btn pri" data-a="clip">${ic('video')}Save a clip now</button><button class="btn" data-a="import">${ic('upload')}Import a video</button>`);
  else if (L.view === 'list') body = `<div class="tw"><table class="ltab"><thead><tr><th><span class="vh">Select</span></th><th>Clip</th><th>Game</th><th>Status</th><th class="n">Length</th><th class="n">Quality</th><th class="n">Size</th><th class="n">Saved</th><th><span class="vh">Actions</span></th></tr></thead><tbody>${l.map(libRow).join('')}</tbody></table></div>`;
  else {
    const grouped = L.sort === 'new' || L.sort === 'old', key = c => day0(c.at) + c.game;
    body = `<div class="grid ${grouped ? 'gr' : ''}">${l.map(c => { let h; if (grouped) { const k = key(c); h = ''; if (k !== prev) { const ids = l.filter(x => key(x) === k), all = ids.every(x => S.sel.has(x.id)); h = `<button class="chk" role="checkbox" aria-checked="${all}" data-a="pick-g" data-v="${ids.map(x => x.id)}" aria-label="Select the group: ${dayName(c.at)}, ${gname(c.game)}">${ic('check')}</button><b>${dayName(c.at)}</b> ${gname(c.game)}`; } prev = k; } return libCard(c, h); }).join('')}</div>`;
  }
  const n = S.sel.size, used = usedMb() / 1024, tr = L.section === 'trash';
  return {
    panel: `<header><h2>Library</h2><button class="ib" data-a="panel" aria-label="Collapse the panel" title="Collapse the panel">${ic('panel-left')}</button></header>
      <div class="pscroll">${nav('all', 'layout-grid', S.clips.length)}${nav('shots', 'camera', S.shots.length)}${nav('drafts', 'file-pen', S.clips.filter(c => c.draft || c.wip).length)}${nav('trash', 'trash-2', S.trash.length)}
      <h3 class="pt">Collections</h3>${nav('fav', 'star', S.clips.filter(c => c.fav).length)}${nav('up', 'globe', S.clips.filter(c => c.up).length)}${S.albums.map(a => nav(a.id, 'folder', S.clips.filter(c => c.album === a.id).length, esc(a.name))).join('')}<button class="nv dim" data-a="album">${ic('folder-plus')}<span>New album</span></button></div>
      <div class="pfoot"><button class="btn wide" data-a="import">${ic('upload')}Import a video</button>
        <div class="disk"><p><b>Disk</b><a class="ib sm" href="#/settings/storage" aria-label="Storage settings" title="Storage settings">${ic('settings')}</a></p><div class="meter ${used / S.set.limit > 0.9 ? 'warn' : ''}" role="meter" aria-valuemin="0" aria-valuemax="${S.set.limit}" aria-valuenow="${used.toFixed(1)}" aria-label="Used space"><i style="width:${Math.max(1.5, used / S.set.limit * 100)}%"></i></div><small>${used.toFixed(1)} GB of ${S.set.limit} GB, ${(S.set.limit - used).toFixed(0)} GB free</small></div></div>`,
    main: `<div class="page"><h1 class="vh">Library: ${esc(secTitle)}</h1>
      <div class="bar">${n ? `<div class="bulk"><button class="ib" data-a="unpick" aria-label="Clear the selection">${ic('x')}</button><b>Selected: ${n}</b><button class="btn ghost" data-a="pick-all">Select all</button><span class="sp"></span>${tr ? `<button class="btn" data-a="b-restore">${ic('undo-2')}Restore</button><button class="btn danger" data-a="b-purge">${ic('trash-2')}Delete permanently</button>` : `<button class="btn" data-a="b-up">${ic('cloud-upload')}Upload</button><button class="btn" data-a="b-move" aria-haspopup="menu">${ic('folder')}Move</button><button class="btn danger" data-a="b-del">${ic('trash-2')}Delete</button>`}</div>`
        : `<div class="filters">${fb('game', 'gamepad-2', L.game ? gname(L.game) : 'Game', L.game)}${fb('date', 'calendar', dl[L.date], L.date)}${fb('status', 'cloud', sl[L.status], L.status)}${filt ? `<button class="btn ghost" data-a="l-clear">Clear</button>` : ''}</div><span class="sp"></span><span class="count">${l.length} ${pl(l.length, 'clip', 'clips')}</span>${fb('sort', 'arrow-up-down', ol[L.sort])}${seg('view', L.view, [['grid', ic('layout-grid') + '<span class="vh">Grid</span>'], ['list', ic('list') + '<span class="vh">List</span>']], 'View', 'l-view')}<label class="srch">${ic('search')}<input id="lq" type="search" placeholder="Search the library" value="${esc(L.q)}" data-n="l-q" aria-label="Search the library"></label>`}</div>${body}</div>`,
  };
};

/* ============ 4. Clip ============ */
const cText = t => esc(t).replace(/@(\d+):(\d\d)/g, (m, a, b) => `<button class="ts" data-a="p-seek" data-t="${+a * 60 + +b}">${m}</button>`);
const comments = c => c.comments.length ? c.comments.slice().sort((a, b) => b.at - a.at).map(k => `<li><a href="#/profile/${k.u}" aria-label="Profile: ${USERS[k.u].nick}">${av(k.u)}</a><div><p class="meta"><b>${USERS[k.u].nick}</b><span>${ago(k.at)}</span></p><p>${cText(k.text)}</p></div></li>`).join('') : `<li class="none">No comments yet. Insert a time to point to an exact moment.</li>`;
V.watch = id => {
  if (S.demo === 'loading') return { main: `<div class="watch" aria-busy="true"><div class="w-l"><div class="sk sk-v"></div><div class="sk sk-l"></div><div class="sk sk-s"></div></div><div class="w-r"><div class="sk sk-c"></div><div class="sk sk-c"></div></div></div>` };
  if (S.demo === 'error') return { main: `<div class="page">${failed('The clip cannot be loaded', 'The connection was lost. You can still open clips from the disk in the library.')}</div>` };
  const c = clipBy(id); if (!c || S.demo === 'empty') return { main: `<div class="page">${empty('film', 'This clip is gone', 'The author deleted it or limited who can see it.', `<a class="btn pri" href="#/home">Back to home</a>`)}</div>` };
  const u = USERS[c.user], like = S.likes.has(c.id), fol = S.follows.has(c.user);
  const sim = allClips().filter(x => x.id !== c.id && (c.local ? x.local : !x.local)).sort((a, b) => (b.game === c.game) - (a.game === c.game)).slice(0, 5);
  return {
    main: `<div class="watch" data-clip="${c.id}"><div class="w-l">${Player.html(c)}
      <div class="w-h"><h1>${esc(title(c))}</h1><div class="w-a">${c.local ? `${c.up ? `<button class="btn pri" data-a="copy">${ic('link')}<span class="copy-l">Copy link</span></button>` : ''}<a class="btn" href="#/editor/${c.id}">${ic('scissors')}Edit</a>` : `<button class="btn ${like ? 'on' : ''}" data-a="like" aria-pressed="${like}">${ic('heart')}<span>${num(likesOf(c))}</span></button><button class="btn pri" data-a="share">${ic('share-2')}Share</button>`}<button class="btn" data-a="embed">${ic('code')}Embed</button><button class="ib" data-a="w-menu" aria-haspopup="menu" aria-label="More">${ic('ellipsis-vertical')}</button></div></div>
      <p class="meta w-m">${c.up ? `<span>${ic('eye')}${num(c.views)} ${pl(c.views, 'view', 'views')}</span><span>${num(likesOf(c))} ${pl(likesOf(c), 'like', 'likes')}</span>` : where(c)}<span>${ago(c.at)}</span><span>${cut(c).px || c.res}, ${c.fps} fps, ${mbs(cut(c).mb)}</span></p>
      <div class="author"><a href="#/profile/${c.user}">${av(c.user, 'md', true)}<span><b>${u.nick}</b><small>${num(u.followers)} ${pl(u.followers, 'follower', 'followers')}</small></span></a>${u.me ? `<a class="btn" href="#/profile/${ME}">Your profile</a>` : `<button class="btn ${fol ? '' : 'pri'}" data-a="follow" data-v="${c.user}">${ic(fol ? 'user-check' : 'user-plus')}${fol ? 'Following' : 'Follow'}</button>`}</div>
      <div class="desc">${c.desc ? `<p>${esc(c.desc)}</p>` : ''}<div class="tags"><button class="tag g" data-a="go-game" data-v="${c.game}">${gi(c.game, 'xs')}${gname(c.game)}</button>${c.tags.map(t => `<span class="tag">#${esc(t)}</span>`).join('')}</div></div></div>
      <aside class="w-r">${c.up ? `<section><h2>Comments <span class="cnt" id="cc">${c.comments.length}</span></h2><form class="cform" data-s="comment">${av(ME)}<div><textarea class="in" name="t" rows="2" maxlength="300" placeholder="Write a comment" aria-label="Comment" required></textarea><div class="row"><button type="button" class="btn sm" data-a="stamp">${ic('clock')}Insert <span id="st">@0:00</span></button><span class="sp"></span><button class="btn sm pri">${ic('send')}Send</button></div></div></form><ul class="coms" id="coms">${comments(c)}</ul></section>`
        : `<section class="note">${ic('hard-drive')}<h2>The clip is only on your disk</h2><p>Comments and likes appear after uploading. ${AUD[c.vis || S.saved.vis]} You can change the visibility in the editor.</p><button class="btn pri wide" data-a="copy">${ic('cloud-upload')}<span class="copy-l">Upload and copy link</span></button></section>`}
      <section><h2>${c.local ? 'More from your disk' : 'Similar clips'}</h2><ul class="sim">${sim.map(x => `<li><a href="#/clip/${x.id}"><span class="th" data-pv="${x.id}"><img src="${thumb(x)}" alt=""><span class="dur">${tc(cut(x).dur)}</span></span><span><b>${esc(title(x))}</b><small>${USERS[x.user].nick}</small><small>${x.up ? num(x.views) + ' ' + pl(x.views, 'view', 'views') : 'On the disk'}, ${ago(x.at)}</small></span></a></li>`).join('')}</ul></section></aside></div>`,
    mount: () => { Player.mount(c); const t = setInterval(() => { const s = $('#st'); if (!s) return clearInterval(t); s.textContent = '@' + tc(Player.now()); }, 250); },
  };
};

/* ============ 5. Profile ============ */
V.profile = id => {
  const u = USERS[id]; if (!u || S.demo === 'error') return { main: `<div class="page">${failed('The profile cannot be loaded', 'Check the connection and try again.')}</div>` };
  if (S.demo === 'loading') return { main: `<div class="prof" aria-busy="true"><div class="sk sk-b"></div><div class="page">${skel(4)}</div></div>` };
  const list = S.demo === 'empty' ? [] : u.me ? S.clips.filter(c => c.up) : S.feed.filter(c => c.user === id), T = S.profTab, fol = S.follows.has(id);
  const games = [...new Set(list.map(c => c.game))], pins = u.me ? list.filter(c => c.fav) : list.slice(0, 1);
  const none = u.me ? empty('globe', 'There are no clips on the profile yet', 'Clips you upload from the library appear here. The rest stays only on the disk.', `<a class="btn pri" href="#/library">Choose a clip</a>`) : empty('film', `${u.nick} has no clips yet`, 'Follow this profile to see new clips on the home page.');
  const albums = u.me ? S.albums.map(a => ({ ...a, l: S.clips.filter(c => c.album === a.id) })) : list.length > 1 ? [{ name: 'The best', l: list }] : [];
  const body = T === 'games' ? (games.length ? `<div class="gtiles">${games.map(g => { const n = list.filter(c => c.game === g).length; return `<button data-a="go-game" data-v="${g}"><img src="media/thumb-${GAMES[g].scene}-20.jpg" alt=""><span>${gi(g)}<b>${gname(g)}</b><small>${n} ${pl(n, 'clip', 'clips')}</small></span></button>`; }).join('')}</div>` : none)
    : T === 'albums' ? (albums.length && S.demo !== 'empty' ? `<div class="albums">${albums.map(a => `<button ${u.me ? `data-a="open-album" data-v="${a.id}"` : 'data-a="prof-tab" data-v="clips"'}><span class="stack">${a.l.slice(0, 3).map(c => `<img src="${thumb(c)}" alt="">`).join('') || ic('folder-open')}</span><b>${esc(a.name)}</b><small>${a.l.length} ${pl(a.l.length, 'clip', 'clips')}</small></button>`).join('')}</div>` : empty('folder', 'No albums', u.me ? 'An album keeps clips in one place, for example the best of the month.' : 'This profile does not share albums.', u.me ? `<button class="btn pri" data-a="album">Create album</button>` : ''))
      : (T === 'pins' ? pins : list).length ? `<div class="grid">${(T === 'pins' ? pins : list).map(feedCard).join('')}</div>` : T === 'pins' ? empty('pin', 'Nothing is pinned', 'Star a clip in the library and it appears here.') : none;
  const st = (n, l) => `<li><b>${num(n)}</b> ${l}</li>`;
  return {
    main: `<div class="prof"><div class="banner"><img src="media/${u.banner}" alt=""></div><div class="page"><div class="ph">${av(id, 'xl', true)}<div class="pi"><h1>${esc(u.nick)}</h1><p class="stat ${u.status}">${u.game ? gi(u.game, 'xs') : ''}${plays(id)}</p><p class="bio">${esc(u.bio)}</p><ul class="stats">${st(list.length, pl(list.length, 'clip', 'clips'))}${st(u.followers + (fol && !['maya', 'lira', 'badger', 'zephyr'].includes(id) ? 1 : 0), 'followers')}${st(u.following, 'following')}${st(u.views, 'views')}</ul></div>
      <div class="pa">${u.me ? `<button class="btn" data-a="edit-prof">${ic('pencil')}Edit profile</button>` : `<button class="btn ${fol ? '' : 'pri'}" data-a="follow" data-v="${id}">${ic(fol ? 'user-check' : 'user-plus')}${fol ? 'Following' : 'Follow'}</button>${u.friend ? `<button class="btn" data-a="msg" data-v="${id}">${ic('send')}Message</button>` : `<button class="btn" data-a="invite" data-v="${id}" ${S.friends.sent.has(id) ? 'disabled' : ''}>${S.friends.sent.has(id) ? 'Invitation sent' : 'Add to friends'}</button>`}`}</div></div>
      ${tabs(T, 'prof-tab', [['clips', 'All clips'], ['pins', 'Pinned'], ['albums', 'Albums'], ['games', 'Games']])}${body}</div></div>`,
  };
};

/* ============ 6. Friends ============ */
const notifs = l => l.map(n => `<li class="${n.unread ? 'un' : ''}"><a href="#/${n.clip ? 'clip/' + n.clip : 'profile/' + n.u}">${av(n.u)}<span><b>${USERS[n.u].nick}</b> ${n.text}<small>${n.ago}</small></span>${n.clip && clipBy(n.clip) ? `<img src="${thumb(clipBy(n.clip))}" alt="">` : ic(n.kind)}</a></li>`).join('');
V.friends = sub => {
  const F = S.friends; if (sub === 'find') F.tab = 'find';
  const fr = Object.keys(USERS).filter(u => USERS[u].friend), inv = Object.keys(USERS).filter(u => USERS[u].invite === 'in'), out = Object.keys(USERS).filter(u => USERS[u].invite === 'out' || F.sent.has(u));
  const row = (u, act) => { const last = S.feed.find(c => c.user === u); return `<li class="fr"><a href="#/profile/${u}">${av(u, 'md', true)}<span><b>${USERS[u].nick}</b><small class="${USERS[u].status}">${USERS[u].game && USERS[u].status === 'online' ? gi(USERS[u].game, 'xs') : ''}${plays(u)}</small></span></a>${last ? `<a class="last" href="#/clip/${last.id}" title="Last clip: ${esc(title(last))}"><img src="${thumb(last)}" alt=""><span>${esc(title(last))}<small>${ago(last.at)}</small></span></a>` : '<span class="last none">No clips</span>'}<div class="row">${act}</div></li>`; };
  const std = u => `<button class="btn sm" data-a="msg" data-v="${u}">${ic('send')}Message</button><button class="ib sm" data-a="f-menu" data-v="${u}" aria-haspopup="menu" aria-label="More: ${USERS[u].nick}">${ic('ellipsis-vertical')}</button>`;
  let body; const q = F.q.toLowerCase();
  if (S.demo === 'loading') body = `<ul class="frs" aria-busy="true">${'<li class="fr"><span class="sk sk-a"></span><span class="sk sk-l"></span></li>'.repeat(6)}</ul>`;
  else if (S.demo === 'error') body = failed('The friends list is unavailable', 'The server does not respond. We will try again in a minute, or you can do it now.');
  else if (F.tab === 'find') { const r = Object.keys(USERS).filter(u => !USERS[u].me && USERS[u].nick.toLowerCase().includes(q)); body = `<label class="srch big">${ic('search')}<input id="fq" type="search" placeholder="Nickname, e.g. Lira_" value="${esc(F.q)}" data-n="f-q" aria-label="Search users"></label>${S.demo === 'empty' || !r.length ? empty('search', `There is nobody with the nickname “${esc(F.q)}”`, 'Check the spelling. Upper and lower case do not matter.') : `<ul class="frs">${r.map(u => row(u, USERS[u].friend ? std(u) : `<button class="btn sm pri" data-a="invite" data-v="${u}" ${out.includes(u) ? 'disabled' : ''}>${out.includes(u) ? 'Invitation sent' : 'Add'}</button>`)).join('')}</ul>`}`; }
  else if (F.tab === 'inv') body = S.demo === 'empty' || !(inv.length + out.length) ? empty('user-check', 'You have no pending invitations', 'New ones appear here and in the notifications.') : `${inv.length ? `<h2 class="fh">Received</h2><ul class="frs">${inv.map(u => row(u, `<button class="btn sm pri" data-a="accept" data-v="${u}">Accept</button><button class="btn sm" data-a="decline" data-v="${u}">Decline</button>`)).join('')}</ul>` : ''}${out.length ? `<h2 class="fh">Sent</h2><ul class="frs">${out.map(u => row(u, `<button class="btn sm" data-a="cancel" data-v="${u}">Withdraw</button>`)).join('')}</ul>` : ''}`;
  else { const l = fr.filter(u => F.tab === 'all' || USERS[u].status === 'online').sort((a, b) => (USERS[b].status === 'online') - (USERS[a].status === 'online')); body = S.demo === 'empty' || !l.length ? empty('users', 'Play and share clips together', 'Add friends by nickname. You will see what they play and their latest clips.', `<button class="btn pri" data-a="f-tab" data-v="find">${ic('user-plus')}Find friends</button>`) : `<ul class="frs">${l.map(u => row(u, std(u))).join('')}</ul>`; }
  return {
    main: `<div class="page two"><section><h1>Friends</h1>${tabs(F.tab, 'f-tab', [['all', 'All', fr.length], ['online', 'Online', fr.filter(u => USERS[u].status === 'online').length], ['inv', 'Pending invitations', inv.length], ['find', 'Find users']])}${body}</section>
      <aside class="actv"><header><h2>Activity</h2><button class="btn sm ghost" data-a="read">Mark as read</button></header>${S.demo === 'empty' ? '<p class="none">Likes, comments and new followers appear here.</p>' : `<ul class="nots">${notifs(NOTIFS)}</ul>`}</aside></div>`,
  };
};

/* ============ 7. Settings ============ */
const CATS = [['recording', 'video', 'Recording'], ['audio', 'mic', 'Audio'], ['shortcuts', 'keyboard', 'Keyboard shortcuts'], ['storage', 'hard-drive', 'Storage'], ['appearance', 'palette', 'Appearance and notifications'], ['account', 'shield', 'Account and privacy'], ['cloud', 'cloud', 'Google Drive'], ['diagnostics', 'gauge', 'Diagnostics']];
const row = (l, h, c, cls = '') => `<div class="set ${cls}"><div><b>${l}</b>${h ? `<small>${h}</small>` : ''}</div><div class="sc">${c}</div></div>`;
const rv = (k, v, u) => `<output data-o="${k}">${v}${u}</output>`;
const hk = (k, l) => { const s = S.set, dup = ['hkClip', 'hkRec', 'hkShot', 'hkMic'].some(x => x !== k && s[x] && s[x] === s[k]); return `<div class="hkw">${dup ? `<small class="bad">This shortcut is already used</small>` : ''}<button type="button" class="hk ${dup ? 'dup' : ''}" data-a="hk" data-k="${k}" aria-label="${l}: ${s[k] || 'none'}. Press to change">${s[k] ? s[k].split('+').map(x => `<kbd>${x}</kbd>`).join('') : 'None'}</button></div>`; };
const bufMb = () => Math.round(S.set.bitrate * S.set.buffer / 8);
const SET = {
  recording: s => `<h2>When and what to record</h2>${row('Mode', 'The replay buffer works only while recording is on.', seg('trigger', s.trigger, [['game', 'While a game runs'], ['always', 'Always'], ['manual', 'Manually']], 'Mode'))}${row('Picture source', 'The game window leaves out other apps and notifications.', seg('target', s.target, [['screen', 'Full screen'], ['window', 'Game window']], 'Picture source'))}${row('Monitor', '', sel('display', s.display, [['0', '1: 1920×1080 (main)']], 'Monitor'))}${row('Mouse cursor', 'Visible in the recording.', sw('cursor', s.cursor, 'Mouse cursor'))}
    <h2>Quality</h2>${row('Resolution', 'The picture is not enlarged beyond the screen size.', seg('res', s.res, [['720p', '720p'], ['1080p', '1080p'], ['1440p', '1440p'], ['4K', '4K']], 'Resolution'))}${row('Frames per second', '', seg('fps', s.fps, [['30', '30'], ['60', '60'], ['120', '120']], 'Frames per second'))}${row('Codec', 'HEVC gives smaller files, but not every browser can play it.', seg('codec', s.codec, [['h264', 'H.264'], ['hevc', 'HEVC']], 'Codec'))}${row('Bitrate', 'More means a better picture and a larger file.', range('bitrate', s.bitrate, 4, 120, 'Bitrate', 'rng', 1, ' Mbps') + rv('bitrate', s.bitrate, ' Mbps'))}${row('Encoder', 'Automatic uses the first working encoder of the graphics card.', sel('encoder', s.encoder, [['auto', 'Automatic'], ['nvenc', 'NVIDIA NVENC'], ['amf', 'AMD AMF'], ['qsv', 'Intel QSV'], ['cpu', 'Processor']], 'Encoder'))}
    <h2>Buffer and clip</h2>${row('Buffer length', `This much play waits in memory. Now it takes about <b data-o="mem">${bufMb()} MB</b> RAM.`, range('buffer', s.buffer, 30, 300, 'Buffer length', 'rng', 30, 't') + rv('buffer', tc(s.buffer), ''))}${row('Clip length', 'One press of the shortcut saves this much. Not more than the buffer.', seg('clip', s.clip, [['15', '15 s'], ['30', '30 s'], ['60', '1 min'], ['120', '2 min']].filter(([v]) => +v <= s.buffer), 'Clip length'))}`,
  audio: s => `<h2>Sources</h2>${row('Game sound', '“Game only” leaves out music and voice chat. Requires Windows 11.', seg('gameAudio', s.gameAudio, [['app', 'Game only'], ['system', 'Whole system'], ['off', 'Off']], 'Game sound'))}${row('Game volume', '', range('gameVol', s.gameVol, 0, 150, 'Game volume', 'rng', 5, '%') + rv('gameVol', s.gameVol, '%'))}${row('Microphone', '', sel('mic', s.mic, [['default', 'System default'], ['usb', 'USB microphone'], ['headset', 'Headset'], ['off', 'Off']], 'Microphone'))}${row('Microphone volume', '', range('micVol', s.micVol, 0, 150, 'Microphone volume', 'rng', 5, '%') + rv('micVol', s.micVol, '%'))}${row('Microphone test', 'Speak in a normal voice. The level should reach three quarters of the bar.', `<div class="lvl" id="lvl" aria-hidden="true">${'<i></i>'.repeat(24)}</div><button type="button" class="btn sm" data-a="mictest" aria-pressed="false">Test</button>`)}
    <h2>Processing</h2>${row('Separate tracks', 'You can mute the game and the microphone separately in the editor.', sw('split', s.split, 'Separate tracks'))}${row('Noise reduction', 'Reduces fan and keyboard noise. Works only on the microphone.', sw('denoise', s.denoise, 'Noise reduction'))}${row('Push to talk', 'Records your voice while you hold the microphone shortcut.', sw('ptt', s.ptt, 'Push to talk'))}`,
  shortcuts: () => `<h2>Global shortcuts</h2><p class="lead">They also work when a game is in full screen. Click a shortcut and press new keys. <kbd>Esc</kbd> cancels, <kbd>Backspace</kbd> clears.</p>${row('Save clip', 'Saves the last seconds from the buffer.', hk('hkClip', 'Save clip'))}${row('Start or stop recording', 'A long recording, independent of the buffer.', hk('hkRec', 'Recording'))}${row('Take a screenshot', '', hk('hkShot', 'Screenshot'))}${row('Turn on or mute the microphone', '', hk('hkMic', 'Microphone'))}
    <h2>In the editor</h2>${[['Play or pause', 'Space'], ['Previous and next frame', '← →'], ['Start and end of the trim', 'I O'], ['Undo and redo', 'Ctrl+Z Ctrl+Y']].map(([l, k]) => row(l, '', k.split(' ').map(x => `<kbd>${x}</kbd>`).join(' '))).join('')}`,
  storage: s => { const u = usedMb() / 1024; return `<h2>Clip folder</h2>${row('Save path', 'Current clips stay in the old folder.', `<input class="in" value="${esc(s.dir)}" data-n="txt" data-k="dir" aria-label="Save path"><button type="button" class="btn" data-a="pickdir">${ic('folder-open')}Change</button>`, 'w')}
    <h2>Disk space</h2><div class="use"><div class="meter big"><i style="width:${Math.max(1, u / s.limit * 100)}%"></i></div><p class="meta"><span><b>${u.toFixed(1)} GB</b> used</span><span>${S.clips.length} ${pl(S.clips.length, 'clip', 'clips')}</span><span>Trash: ${mbs(S.trash.reduce((a, c) => a + c.mb, 0))}</span></p></div>${row('Space limit', 'You see a warning when you go over it. Clips do not disappear by themselves.', range('limit', s.limit, 20, 1000, 'Space limit', 'rng', 20, ' GB') + rv('limit', s.limit, ' GB'))}${row('Delete from the disk after uploading', 'Only for clips that are already online. Favorites stay.', sw('autoDelete', s.autoDelete, 'Delete from the disk after uploading'))}${s.autoDelete ? row('Delete after', '', sel('autoDays', s.autoDays, [['1', '1 day'], ['7', '7 days'], ['30', '30 days']], 'Delete after')) : ''}`; },
  appearance: s => `<h2>After a clip is saved</h2>${row('Sound', 'A short sound when a clip is saved.', `<button type="button" class="btn sm" data-a="ding">${ic('volume-2')}Listen</button>` + sw('sound', s.sound, 'Sound after saving'))}${s.sound ? row('Volume of the sound', '', range('soundVol', s.soundVol, 0, 100, 'Volume of the sound', 'rng', 5, '%') + rv('soundVol', s.soundVol, '%')) : ''}
    <h2>In-game overlay</h2>${row('Show the overlay', 'A small message about saving. It is not in the recording.', sw('overlay', s.overlay, 'Show the overlay'))}${s.overlay ? row('Position', 'Choose a place on the screen.', `<div class="ovl" role="radiogroup" aria-label="Overlay position"><img src="media/thumb-1-08.jpg" alt="">${[['tl', 'top left'], ['tc', 'top'], ['tr', 'top right'], ['bl', 'bottom left'], ['bc', 'bottom'], ['br', 'bottom right']].map(([v, l]) => `<button type="button" role="radio" class="o-${v}" aria-checked="${s.overlayPos === v}" data-a="seg" data-k="overlayPos" data-v="${v}" aria-label="${l}"><span>${ic('check')}Clip saved</span></button>`).join('')}</div>`, 'w') : ''}
    <h2>Notifications</h2>${row('Likes and comments', '', sw('notifyLikes', s.notifyLikes, 'Likes and comments'))}${row('Invitations and followers', '', sw('notifyFriends', s.notifyFriends, 'Invitations'))}`,
  account: s => `<h2>Privacy</h2>${row('Default visibility of clips', 'You can change it for each clip.', sel('vis', s.vis, [['public', 'Public'], ['link', 'Unlisted: only with the link'], ['friends', 'Friends only']], 'Default visibility'))}${row('Show what I play', 'Only friends see it.', sw('activity', s.activity, 'Show what I play'))}
    <h2>Account</h2>${row('Password', '', `<button type="button" class="btn" data-a="pass">${ic('key-round')}Change password</button>`)}${row('Data export', 'A ZIP archive with online clips, comments and settings.', `<button type="button" class="btn" data-a="export">${ic('download')}Prepare the archive</button>`)}${row('Sign out', 'Recording and the library also work without an account.', `<button type="button" class="btn" data-a="logout">${ic('log-out')}Sign out</button>`)}`,
  cloud: s => `<h2>Google Drive</h2>${row('Upload to Google Drive', 'Optional. Clips always stay on the disk too.', sw('drive', s.drive, 'Google Drive'))}${s.drive ? row('OAuth client ID', 'From your own Google Cloud project, a client of the Desktop type.', `<input class="in" placeholder="…apps.googleusercontent.com" aria-label="OAuth client ID">`, 'w') + row('Account', 'Not signed in.', `<button type="button" class="btn" data-a="drive">Sign in in the browser</button>`) : ''}`,
  diagnostics: () => `<h2>Environment status</h2><dl class="diag">${[['FFmpeg', 'Found in PATH'], ['Hardware encoder', 'NVENC: H.264, HEVC'], ['Sound of a single game', 'Available'], ['Global shortcut', 'Registered: ' + S.saved.hkClip]].map(([a, b]) => `<div><dt>${a}</dt><dd>${ic('check')}${b}</dd></div>`).join('')}</dl><button type="button" class="btn" data-a="probe">${ic('refresh-cw')}Check again</button>`,
};
V.settings = cat => {
  if (cat && SET[cat]) S.setCat = cat; const k = S.setCat, dirty = JSON.stringify(S.set) !== JSON.stringify(S.saved);
  const body = S.demo === 'loading' ? `<div aria-busy="true">${'<div class="sk sk-r"></div>'.repeat(7)}</div>` : S.demo === 'error' ? failed('The settings cannot be read', 'The configuration file is damaged. Default values are in use, and the old file stays unchanged.') : SET[k](S.set);
  return {
    panel: `<header><h2>Settings</h2></header><div class="pscroll">${CATS.map(([v, i, l]) => `<a class="nv" href="#/settings/${v}" aria-current="${k === v ? 'page' : 'false'}">${ic(i)}<span>${l}</span></a>`).join('')}</div><div class="pfoot"><small>MedalCraft 0.1.0, GPL-3.0</small></div>`,
    main: `<div class="page narrow"><h1>${CATS.find(c => c[0] === k)[2]}</h1>${body}<div class="savebar ${dirty ? 'on' : ''}" ${dirty ? '' : 'inert'}><p>You have unsaved changes</p><button class="btn" data-a="s-undo">Undo</button><button class="btn pri" data-a="s-save">Save settings</button></div></div>`,
  };
};
