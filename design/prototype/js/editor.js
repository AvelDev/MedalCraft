// Edytor: wideo jest wyciszone, dźwięk gry i mikrofonu grają z osobnych plików w synchronizacji.
let E = null;
const snap = () => JSON.stringify({ in: E.in, out: E.out, ratio: E.ratio, pan: E.pan, texts: E.texts, f: E.f, vol: E.vol, mute: E.mute });
const sig = () => snap() + JSON.stringify([E.title, E.tags, E.vis]);
const FILTERS = { none: ['Bez filtra', [100, 100, 100]], punch: ['Wyrazisty', [102, 122, 125]], cold: ['Spokojny', [100, 94, 78]], bright: ['Jasny', [118, 104, 108]], bw: ['Czarno-biały', [104, 118, 0]] };
const RATIOS = { '16:9': [16 / 9, 'Oryginał, YouTube'], '9:16': [9 / 16, 'Shorts, TikTok'], '1:1': [1, 'Kwadrat'], '4:5': [4 / 5, 'Instagram'] };

V.editor = id => {
  if (S.demo === 'loading') return { main: `<div class="page" aria-busy="true"><div class="sk sk-v"></div><div class="sk sk-r"></div><div class="sk sk-r"></div></div>` };
  if (S.demo === 'error') return { main: `<div class="page">${failed('Nie można otworzyć tego nagrania', 'Plik jest uszkodzony albo został przeniesiony. Oryginał nie był zmieniany.')}</div>` };
  const c = S.demo === 'empty' ? null : id ? S.clips.find(x => x.id === id) : null;
  if (!c) { const l = S.demo === 'empty' ? [] : S.clips.slice().sort((a, b) => b.at - a.at).slice(0, 8);
    return { main: `<div class="page"><h1>Edytor</h1>${l.length ? `<p class="lead">Wybierz klip do przycięcia albo wczytaj plik z dysku.</p><div class="grid"><button class="drop" data-a="import">${ic('upload')}<b>Importuj wideo</b><small>MP4, MKV, WebM</small></button>${l.map(c => `<a class="card pickc" href="#/edytor/${c.id}"><span class="th" data-pv="${c.id}"><img src="${thumb(c)}" alt=""><span class="dur">${tc(c.dur)}</span></span><span class="lb"><b>${esc(title(c))}</b><small>${gname(c.game)}, ${ago(c.at)}</small></span></a>`).join('')}</div>` : empty('scissors', 'Nie ma jeszcze czego przycinać', `Zapisz klip skrótem <kbd>${S.set.hkClip}</kbd> albo wczytaj plik z dysku.`, `<button class="btn pri" data-a="import">${ic('upload')}Importuj wideo</button>`)}</div>` }; }
  if (!E || E.c !== c) { E = { c, in: 0, out: c.dur, ratio: '16:9', pan: 50, texts: [], f: { n: 'none', v: [100, 100, 100] }, vol: { game: 80, mic: 100 }, mute: { game: false, mic: false }, tool: 'trim', zoom: 1, sel: null, hist: [], hi: 0, title: c.title, tags: c.tags.join(', '), vis: c.up && c.vis ? c.vis : S.saved.vis }; const was = c.wip || c.edit; if (was) for (const [k, v] of Object.entries(JSON.parse(JSON.stringify(was)))) if (k in E) E[k] = v; E.hist = [snap()]; E.base = sig(); }
  const audio = GAMES[c.game] && !c.url, scene = GAMES[c.game]?.scene;
  const lane = (k, l, icon) => `<div class="tr-h"><button class="ib sm" data-a="e-mute" data-k="${k}" aria-pressed="${E.mute[k]}" aria-label="Wycisz: ${l}">${ic(E.mute[k] ? 'volume-x' : icon)}</button><span>${l}</span>${range(k, E.vol[k], 0, 150, 'Głośność: ' + l, 'e-vol', 5)}</div>`;
  return {
    main: `<div class="ed" data-clip="${c.id}"><header class="ed-h"><a class="ib" href="#/biblioteka" aria-label="Wróć do biblioteki">${ic('chevron-left')}</a><h1>${esc(title(c))}</h1><span class="sp"></span>
      <button class="ib" id="undo" data-a="e-undo" aria-label="Cofnij" title="Cofnij, Ctrl+Z">${ic('undo-2')}</button><button class="ib" id="redo" data-a="e-redo" aria-label="Ponów" title="Ponów, Ctrl+Y">${ic('redo-2')}</button><button class="btn" data-a="e-copy">${ic('copy')}Zapisz jako kopię</button><button class="btn" id="elink" data-a="e-link">${ic('link')}<span></span></button></header>
      <div class="ed-t" role="tablist" aria-label="Narzędzia" aria-orientation="vertical">${[['trim', 'scissors', 'Przytnij'], ['crop', 'crop', 'Kadr'], ['text', 'type', 'Tekst'], ['filter', 'sliders-horizontal', 'Filtry']].map(([v, i, l]) => `<button role="tab" data-a="e-tool" data-v="${v}" aria-selected="${E.tool === v}">${ic(i)}${l}</button>`).join('')}<button class="pubt" role="tab" data-a="e-tool" data-v="pub" aria-selected="false">${ic('send')}Publikuj</button></div>
      <section class="ed-p" id="edp"></section>
      <div class="ed-s"><div class="stage" id="stage"><video id="vid" src="${src(c)}" ${audio ? 'muted' : ''} playsinline preload="auto"></video><div class="crop" id="crop" hidden><span></span></div><div class="texts" id="texts"></div></div>
        ${audio ? `<audio id="a-game" src="media/game-${scene}.m4a" preload="auto"></audio><audio id="a-mic" src="media/mic-${scene}.m4a" preload="auto"></audio>` : ''}
        <div class="ed-c"><span class="time"><b id="cur">0:00,0</b> / <span id="len"></span></span><button class="ib" data-a="e-step" data-v="-1" aria-label="Klatka wstecz" title="Klatka wstecz, ←">${ic('step-back')}</button><button class="ib play" id="pp" data-a="e-play" aria-label="Odtwórz" title="Spacja">${ic('play')}</button><button class="ib" data-a="e-step" data-v="1" aria-label="Klatka naprzód" title="Klatka naprzód, →">${ic('step-forward')}</button><span class="ed-cv"><button class="ib" id="mu" data-a="e-master" aria-label="Wycisz podgląd">${ic('volume-2')}</button><span class="rng vol"><input type="range" id="master" min="0" max="100" value="70" style="--p:70%" aria-label="Głośność podglądu"></span><button class="ib" data-a="e-full" aria-label="Pełny ekran">${ic('maximize')}</button></span></div></div>
      <form class="ed-r" data-s="publish"><h2>Publikacja</h2><label class="fld"><span>Tytuł</span><input class="in" name="title" maxlength="80" value="${esc(E.title)}" placeholder="Co się tu wydarzyło?" data-n="e-meta" data-k="title"></label><label class="fld"><span>Tagi</span><input class="in" name="tags" value="${esc(E.tags)}" placeholder="np. ranked, triki" data-n="e-meta" data-k="tags"></label>
        <fieldset class="vis"><legend>Kto zobaczy</legend>${[['public', 'globe', 'Publiczny', 'Widoczny na profilu i w odkrywaniu'], ['link', 'link', 'Niepubliczny', 'Tylko osoby z linkiem'], ['friends', 'users', 'Tylko dla znajomych', 'Wymaga zalogowania']].map(([v, i, l, h]) => `<label><input type="radio" name="vis" value="${v}" ${E.vis === v ? 'checked' : ''} data-n="e-meta" data-k="vis">${ic(i)}<span><b>${l}</b><small>${h}</small></span></label>`).join('')}</fieldset>
        <div class="pubf"><label class="fld visc"><span>Kto zobaczy</span><span class="slc"><select data-n="e-meta" data-k="vis">${[['public', 'Publiczny'], ['link', 'Niepubliczny, z linkiem'], ['friends', 'Tylko dla znajomych']].map(([v, l]) => `<option value="${v}" ${E.vis === v ? 'selected' : ''}>${l}</option>`).join('')}</select>${ic('chevron-down')}</span></label><p class="meta exp" id="exp"></p><button class="btn pri wide lg" id="pub">${ic('send')}<span>Opublikuj</span></button></div></form>
      <section class="tl" aria-label="Oś czasu"><div class="tl-b"><button class="btn sm" data-a="e-in" title="Klawisz I">Początek tutaj</button><button class="btn sm" data-a="e-out" title="Klawisz O">Koniec tutaj</button><span class="meta" id="rngt"></span><span class="sp"></span><button class="ib sm" data-a="e-zoom" data-v="-1" aria-label="Oddal">${ic('zoom-out')}</button><button class="ib sm" data-a="e-zoom" data-v="1" aria-label="Przybliż">${ic('zoom-in')}</button></div>
        <div class="tl-g"><div class="tl-l"><div class="tr-h r"></div><div class="tr-h v">${ic('film')}<span>Wideo</span></div><div class="tr-h t" id="th-t">${ic('type')}<span>Tekst</span></div>${lane('game', 'Dźwięk gry', 'volume-2')}${lane('mic', 'Mikrofon', 'mic')}</div>
          <div class="tl-s" id="tls"><div class="tl-w" id="tlw"><div class="ruler" id="ruler"></div><div class="lane strip" id="strip"></div><div class="lane tx" id="tx"></div><canvas class="lane wave" id="w-game"></canvas><canvas class="lane wave" id="w-mic"></canvas>
            <div class="cut a" id="cuta"></div><div class="cut b" id="cutb"></div><div class="sel-r" id="selr"><button class="hd hd-a" data-h="in" role="slider" aria-label="Początek przycięcia" aria-valuemin="0" aria-valuemax="${c.dur}"></button><button class="hd hd-b" data-h="out" role="slider" aria-label="Koniec przycięcia" aria-valuemin="0" aria-valuemax="${c.dur}"></button></div><div class="ph" id="phd"><i></i></div></div></div></div></section></div>`,
    mount: () => Ed.mount(),
  };
};

const Ed = {
  mount() {
    const v = $('#vid'), c = E.c; if (!v) return; v.muted = !!$('#a-game'); this.master = 0.7; this.mm = false;
    v.addEventListener('loadedmetadata', () => { if (c.needDur) { c.dur = Math.min(v.duration, 600); c.needDur = false; E.out = c.dur; E.hist = [snap()]; E.base = sig(); render(); return; } v.currentTime = c.from + E.in; this.loop(); }, { once: true });
    v.addEventListener('ended', () => { this.pause(); this.seek(E.in); });
    v.addEventListener('error', () => toast('Tego pliku nie da się odtworzyć w podglądzie.', { icon: 'triangle-alert', kind: 'bad' }));
    $('#master').oninput = e => { this.master = e.target.value / 100; this.mm = false; e.target.style.setProperty('--p', e.target.value + '%'); this.vols(); };
    this.ro?.disconnect(); this.ro = new ResizeObserver(() => { this.fit(); this.timeline(); }); this.ro.observe($('.ed-s')); this.ro.observe($('#tls'));
    $('#tlw').addEventListener('pointerdown', e => this.down(e));
    $('#tls').addEventListener('wheel', e => { if (e.ctrlKey) { e.preventDefault(); this.zoom(e.deltaY < 0 ? 1 : -1); } }, { passive: false });
    $$('.hd').forEach(h => h.addEventListener('keydown', e => { const d = { ArrowLeft: -1, ArrowRight: 1 }[e.key]; if (!d) return; e.preventDefault(); e.stopPropagation(); this.setTrim(h.dataset.h, E[h.dataset.h] + d * (e.shiftKey ? 1 : 0.1)); this.commit(); }));
    $('#crop').addEventListener('pointerdown', e => { const s = $('#stage').getBoundingClientRect(), x0 = e.clientX, p0 = E.pan, free = s.width - s.height * RATIOS[E.ratio][0]; e.currentTarget.setPointerCapture(e.pointerId); const mv = m => { E.pan = clamp(p0 + (m.clientX - x0) / free * 100, 0, 100); this.look(); }; e.currentTarget.onpointermove = mv; e.currentTarget.onpointerup = () => { e.target.closest('.crop').onpointermove = null; this.commit(); }; });
    this.tool(); this.fit(); this.timeline(); this.look(); this.hist();
  },
  fit() { const box = $('.ed-s'), st = $('#stage'); if (!box || !E) return; const w = box.clientWidth - 32, h = box.clientHeight - 84, k = Math.min(w / 16, h / 9); st.style.width = k * 16 + 'px'; st.style.height = k * 9 + 'px'; st.style.setProperty('--u', k * 9 / 100 + 'px'); },
  t() { return clamp(($('#vid')?.currentTime || 0) - E.c.from, 0, E.c.dur); },
  each(f) { ['game', 'mic'].forEach(k => { const a = $('#a-' + k); if (a) f(a, k); }); },
  vols() { const v = $('#vid'), m = this.mm ? 0 : this.master; this.each((a, k) => { a.volume = clamp(m * (E.mute[k] ? 0 : E.vol[k] / 100), 0, 1); }); if (!$('#a-game')) { v.volume = m; v.muted = this.mm || E.mute.game; } $('#mu').innerHTML = ic(this.mm ? 'volume-x' : 'volume-2'); },
  play() { const v = $('#vid'); if (this.t() >= E.out - 0.05 || this.t() < E.in - 0.05) v.currentTime = E.c.from + E.in; this.vols(); v.play().then(() => { this.each(a => { a.currentTime = v.currentTime; a.play().catch(() => {}); }); }).catch(() => {}); $('#pp').innerHTML = ic('pause'); $('#pp').setAttribute('aria-label', 'Pauza'); },
  pause() { $('#vid')?.pause(); this.each(a => a.pause()); if ($('#pp')) { $('#pp').innerHTML = ic('play'); $('#pp').setAttribute('aria-label', 'Odtwórz'); } },
  toggle() { $('#vid')?.paused ? this.play() : this.pause(); },
  seek(t) { const v = $('#vid'); v.currentTime = E.c.from + clamp(t, 0, E.c.dur - 0.02); this.each(a => { a.currentTime = v.currentTime; }); },
  loop() {
    const v = $('#vid'); if (!v || !E) return; const t = this.t();
    if (!v.paused) { if (t >= E.out - 0.02) { this.pause(); this.seek(E.out - 0.02); } this.each(a => { if (Math.abs(a.currentTime - v.currentTime) > 0.18) a.currentTime = v.currentTime; }); }
    $('#cur').textContent = tcf(t); $('#phd').style.left = t / E.c.dur * 100 + '%';
    $$('.ov').forEach(o => { const x = E.texts.find(y => y.id == o.dataset.id); if (x) o.classList.toggle('off', t < x.a - 0.01 || t > x.b + 0.01); });
    if (!v.paused && E.zoom > 1) { const s = $('#tls'), x = t / E.c.dur * s.scrollWidth; if (x < s.scrollLeft || x > s.scrollLeft + s.clientWidth - 40) s.scrollLeft = x - 40; }
    requestAnimationFrame(() => this.loop());
  },
  setTrim(k, t) { if (k === 'in') E.in = clamp(t, 0, E.out - 0.5); else E.out = clamp(t, E.in + 0.5, E.c.dur); this.marks(); this.seek(E[k] - (k === 'out' ? 0.03 : 0)); },
  // Rozmiar i wymiary gotowego pliku: liczy je podgląd eksportu i strona klipu.
  out() { const [r] = RATIOS[E.ratio], h = { '720p': 720, '1080p': 1080, '1440p': 1440, '4K': 2160 }[E.c.res] || 1080; return { px: `${Math.round(h * r / 2) * 2}×${h}`, mb: +(E.c.mb * (E.out - E.in) / E.c.dur * r / (16 / 9)).toFixed(1) }; },
  link() { const l = $('#elink span'); if (l && !$('#pub').disabled) l.textContent = E.c.up && !E.c.wip && sig() === E.base ? 'Kopiuj link' : 'Opublikuj i kopiuj link'; },
  marks() {
    const d = E.c.dur, a = E.in / d * 100, b = E.out / d * 100; if (!$('#selr')) return;
    $('#cuta').style.width = a + '%'; $('#cutb').style.left = b + '%'; Object.assign($('#selr').style, { left: a + '%', width: b - a + '%' });
    $$('.hd').forEach(h => { h.setAttribute('aria-valuenow', E[h.dataset.h].toFixed(1)); h.setAttribute('aria-valuetext', tcf(E[h.dataset.h])); });
    const len = E.out - E.in, o = this.out(); $('#len').textContent = tcf(len); $('#rngt').innerHTML = `<span>${tcf(E.in)} do ${tcf(E.out)}</span><b>${tcf(len)}</b>`;
    $('#exp').innerHTML = `<span>${tcf(len)}</span><span>${o.px}, ${E.c.fps} kl./s</span><span>około ${mbs(o.mb)}</span>`;
    const inp = $('#t-in'); if (inp) { inp.textContent = tcf(E.in); $('#t-out').textContent = tcf(E.out); }
  },
  down(e) {
    const w = $('#tlw'), r = () => w.getBoundingClientRect(), at = x => clamp((x - r().left) / r().width, 0, 1) * E.c.dur, h = e.target.closest('.hd'), b = e.target.closest('.tb'); e.preventDefault(); this.pause(); w.setPointerCapture(e.pointerId);
    let mv;
    if (h) { h.focus(); mv = m => this.setTrim(h.dataset.h, at(m.clientX)); }
    else if (b) { const x = E.texts.find(t => t.id == b.dataset.id), t0 = at(e.clientX), a0 = x.a, b0 = x.b, edge = e.target.dataset.e; this.pick(x.id); mv = m => { const dt = at(m.clientX) - t0; if (edge === 'a') x.a = clamp(a0 + dt, 0, x.b - 0.3); else if (edge === 'b') x.b = clamp(b0 + dt, x.a + 0.3, E.c.dur); else { const s = clamp(dt, -a0, E.c.dur - b0); x.a = a0 + s; x.b = b0 + s; } this.look(); }; }
    else { mv = m => this.seek(at(m.clientX)); mv(e); }
    w.onpointermove = mv; w.onpointerup = w.onpointercancel = () => { w.onpointermove = w.onpointerup = null; if (h || b) this.commit(); };
  },
  zoom(d) { E.zoom = clamp(E.zoom * (d > 0 ? 1.5 : 1 / 1.5), 1, 7.6); this.timeline(); },
  timeline() {
    if (!E || !$('#tls')) return; const s = $('#tls'), w = $('#tlw'), c = E.c; const W = (s.clientWidth - 28) * E.zoom; w.style.width = W + 'px';
    const step = [0.5, 1, 2, 5, 10, 30, 60].find(x => x / c.dur * W > 64) || 120; let r = ''; for (let t = 0; t <= c.dur - step * 0.25; t += step) r += `<span style="left:${t / c.dur * 100}%">${step < 1 ? tcf(t) : tc(t)}</span>`; $('#ruler').innerHTML = r;
    const st = $('#strip'); if (!c.url) { st.style.backgroundImage = ''; const h = 52, fw = h * 16 / 9, n = Math.ceil(W / fw); st.innerHTML = Array.from({ length: n }, (_, i) => { const sec = Math.min(23, Math.floor(c.from + (i + 0.5) / n * c.dur)); return `<i style="background-image:url(media/strip-${GAMES[c.game].scene}.jpg);background-position:${sec / 23 * 100}% 0"></i>`; }).join(''); } else st.innerHTML = `<b>${esc(title(c))}</b>`;
    ['game', 'mic'].forEach(k => this.wave(k)); this.marks(); this.look();
  },
  wave(k) {
    const cv = $('#w-' + k), c = E.c, dpr = devicePixelRatio || 1; if (!cv) return; const W = Math.min(cv.clientWidth, 8000), H = cv.clientHeight; cv.width = W * dpr; cv.height = H * dpr; const x = cv.getContext('2d'); x.scale(dpr, dpr);
    const p = c.url ? null : PEAKS[GAMES[c.game].scene][k], n = Math.floor(W / 3), g = E.mute[k] ? 0 : E.vol[k] / 100; x.fillStyle = E.mute[k] ? '#4b4b57' : k === 'game' ? '#8b6cf0' : '#5fb6c9';
    for (let i = 0; i < n; i++) { const a = p ? Math.floor((c.from + i / n * c.dur) * 20) : 0, b = p ? Math.max(a + 1, Math.floor((c.from + (i + 1) / n * c.dur) * 20)) : 0; const v = p ? Math.max(...p.slice(a, b), 2) / 100 : 0.03, h = clamp(v * (E.mute[k] ? 0.5 : g), 0.03, 1) * (H - 10); x.fillRect(i * 3, (H - h) / 2, 2, h); }
  },
  look() {
    const s = $('#stage'); if (!s) return; const [b, ct, sa] = E.f.v; $('#vid').style.filter = `brightness(${b}%) contrast(${ct}%) saturate(${sa}%)`;
    const cr = $('#crop'), r = RATIOS[E.ratio][0] / (16 / 9); cr.hidden = E.ratio === '16:9'; cr.style.width = r * 100 + '%'; cr.style.left = (100 - r * 100) * E.pan / 100 + '%'; $('span', cr).textContent = E.ratio;
    $('#texts').innerHTML = E.texts.map(t => `<div class="ov ${t.style} ${E.sel === t.id ? 'sel' : ''}" data-id="${t.id}" style="left:${t.x}%;top:${t.y}%;font-size:calc(var(--u)*${t.size});color:${t.color}">${esc(t.text) || '&nbsp;'}</div>`).join('');
    $$('.ov').forEach(o => o.addEventListener('pointerdown', e => { e.preventDefault(); const t = E.texts.find(x => x.id == o.dataset.id), R = s.getBoundingClientRect(), x0 = e.clientX, y0 = e.clientY, a = t.x, q = t.y; if (E.sel !== t.id) { E.sel = t.id; E.tool = 'text'; this.tool(); } const mv = m => { t.x = clamp(a + (m.clientX - x0) / R.width * 100, 4, 96); t.y = clamp(q + (m.clientY - y0) / R.height * 100, 5, 95); const el = $(`.ov[data-id="${t.id}"]`); el.style.left = t.x + '%'; el.style.top = t.y + '%'; }, up = () => { removeEventListener('pointermove', mv); this.commit(); }; addEventListener('pointermove', mv); addEventListener('pointerup', up, { once: true }); }));
    const has = E.texts.length > 0; $('#tx').hidden = $('#th-t').hidden = !has; $('#tx').innerHTML = E.texts.map(t => `<div class="tb ${E.sel === t.id ? 'sel' : ''}" data-id="${t.id}" style="left:${t.a / E.c.dur * 100}%;width:${(t.b - t.a) / E.c.dur * 100}%"><i data-e="a"></i><span>${esc(t.text) || 'Pusty tekst'}</span><i data-e="b"></i></div>`).join('');
  },
  pick(id) { E.sel = id; E.tool = 'text'; this.tool(); this.look(); },
  tool() {
    $('.ed').classList.toggle('pubv', E.tool === 'pub'); if (E.tool === 'pub') { $$('.ed-t button').forEach(b => b.setAttribute('aria-selected', b.dataset.v === 'pub')); return; } const T = E.tool, t = E.texts.find(x => x.id === E.sel); $$('.ed-t button').forEach(b => b.setAttribute('aria-selected', b.dataset.v === T));
    $('#edp').innerHTML = T === 'trim' ? `<h2>Przytnij</h2><p>Przeciągnij fioletowe uchwyty na osi czasu albo ustaw głowicę i użyj przycisków.</p><dl class="io"><div><dt>Początek</dt><dd id="t-in"></dd></div><div><dt>Koniec</dt><dd id="t-out"></dd></div></dl><h3>Szybki wybór</h3><div class="col">${[10, 15, 30].filter(n => n < E.c.dur).map(n => `<button class="btn" data-a="e-last" data-v="${n}">Ostatnie ${n} s</button>`).join('')}<button class="btn" data-a="e-reset">Cały klip</button></div>`
      : T === 'crop' ? `<h2>Kadr</h2><p>${E.ratio === '16:9' ? 'Wybierz proporcje. Kadr przesuniesz na podglądzie.' : 'Przeciągnij jasny kadr na podglądzie albo użyj suwaka.'}</p><div class="ratios" role="radiogroup" aria-label="Proporcje">${Object.entries(RATIOS).map(([k, [r, l]]) => `<button role="radio" aria-checked="${E.ratio === k}" data-a="e-ratio" data-v="${k}"><i style="aspect-ratio:${r};${r > 1 ? 'width:30px' : 'height:30px'}"></i><b>${k}</b><small>${l}</small></button>`).join('')}</div>${E.ratio === '16:9' ? '' : `<label class="fld"><span>Położenie kadru</span>${range('pan', E.pan, 0, 100, 'Położenie kadru', 'e-pan')}</label>`}`
        : T === 'text' ? `<h2>Tekst</h2><button class="btn pri wide" data-a="e-text">${ic('plus')}Dodaj tekst</button>${t ? `<label class="fld"><span>Treść</span><textarea class="in" rows="2" maxlength="80" data-n="e-txt" id="ttx">${esc(t.text)}</textarea></label><label class="fld"><span>Rozmiar</span>${range('size', t.size, 4, 18, 'Rozmiar', 'e-size')}</label><div class="fld"><span>Styl</span>${seg('style', t.style, [['plain', 'Cień'], ['box', 'Tło'], ['line', 'Obrys']], 'Styl', 'e-style')}</div><div class="fld"><span>Kolor</span><div class="sws">${['#ffffff', '#ffd84a', '#ff6b57', '#6fe3a1', '#b79cff'].map((k, i) => `<button data-a="e-color" data-v="${k}" style="background:${k}" aria-label="Kolor: ${['biały', 'żółty', 'czerwony', 'zielony', 'fioletowy'][i]}" aria-pressed="${t.color === k}"></button>`).join('')}</div></div><p>Czas wyświetlania zmienisz blokiem na osi czasu.</p><button class="btn danger wide" data-a="e-tdel">${ic('trash-2')}Usuń tekst</button>` : `<p>Napis pojawi się na środku kadru. Potem przeciągnij go w dowolne miejsce.</p>`}`
          : `<h2>Filtry</h2><div class="filts" role="radiogroup" aria-label="Filtr">${Object.entries(FILTERS).map(([k, [l, f]]) => `<button role="radio" aria-checked="${E.f.n === k}" data-a="e-filter" data-v="${k}"><img src="${E.c.url ? 'media/thumb-1-08.jpg' : thumb(E.c)}" alt="" style="filter:brightness(${f[0]}%) contrast(${f[1]}%) saturate(${f[2]}%)">${l}</button>`).join('')}</div>${['Jasność', 'Kontrast', 'Nasycenie'].map((l, i) => `<label class="fld"><span>${l}<output data-o="f${i}">${E.f.v[i]}%</output></span>${range(i, E.f.v[i], i === 2 ? 0 : 50, i === 2 ? 200 : 150, l, 'e-fv')}</label>`).join('')}`;
    this.marks();
  },
  commit() { const s = snap(); if (s === E.hist[E.hi]) return; E.hist = E.hist.slice(0, E.hi + 1); E.hist.push(s); E.hi++; this.hist(); },
  hist() { $('#undo').disabled = E.hi === 0; $('#redo').disabled = E.hi >= E.hist.length - 1; this.link(); },
  go(d) { const i = E.hi + d; if (!E.hist[i]) return; E.hi = i; Object.assign(E, JSON.parse(E.hist[i])); if (!E.texts.some(t => t.id === E.sel)) E.sel = null; this.tool(); this.timeline(); this.look(); this.vols(); this.hist(); $$('[data-n=e-vol]').forEach(r => { r.value = E.vol[r.dataset.k]; r.style.setProperty('--p', r.value / 1.5 + '%'); }); this.muteIcons(); },
  muteIcons() { $$('[data-a=e-mute]').forEach(b => { const k = b.dataset.k; b.setAttribute('aria-pressed', E.mute[k]); b.innerHTML = ic(E.mute[k] ? 'volume-x' : k === 'mic' ? 'mic' : 'volume-2'); }); },
  result(o = {}) { const c = E.c; return { ...c, title: E.title.trim(), tags: E.tags.split(',').map(t => t.trim().replace(/^#/, '')).filter(Boolean), vis: E.vis, from: c.from + E.in, dur: +(E.out - E.in).toFixed(2), mb: this.out().mb, wip: null, t: c.url ? 0 : clamp(Math.round((c.from + E.in + 2) / 2) * 2, 0, 22), draft: false, ...o }; },
};
