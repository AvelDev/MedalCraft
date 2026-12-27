// Player: a clip is the part [from, from+dur] of a video file. Used in the clip view.
// The crop, filter and texts from the editor are played here, not burned into the file.
const framed = c => {
  const v = `<video id="vid" src="${src(c)}" poster="${thumb(c)}" playsinline preload="auto"`, e = c.edit; if (!e) return v + '></video>';
  const r = RATIOS[e.ratio][0], k = (16 / 9) / r;
  return `<div class="frame" style="--ar:${r}"><div style="left:${-(k - 1) * e.pan}%;width:${k * 100}%">${v} style="filter:brightness(${e.f.v[0]}%) contrast(${e.f.v[1]}%) saturate(${e.f.v[2]}%)"></video>${e.texts.map(t => `<span class="ov ${t.style}" data-a0="${t.a - e.in}" data-b0="${t.b - e.in}" style="left:${t.x}%;top:${t.y}%;font-size:${t.size}cqh;color:${t.color}">${esc(t.text)}</span>`).join('')}</div></div>`;
};
const Player = {
  html(c) {
    c = cut(c); const mix = c.edit && GAMES[c.game] && !c.url, sc = GAMES[c.game]?.scene;
    const marks = c.comments.flatMap(k => [...k.text.matchAll(/@(\d+):(\d\d)/g)].map(m => [+m[1] * 60 + +m[2], k.u])).filter(m => m[0] <= c.dur);
    return `<div class="player paused" id="player" data-pl>
      ${framed(c)}${mix ? `<audio data-k="game" src="media/game-${sc}.m4a" preload="auto"></audio><audio data-k="mic" src="media/mic-${sc}.m4a" preload="auto"></audio>` : ''}
      <button class="big-play" data-a="p-play" aria-label="Play">${ic('play')}</button>
      <div class="p-ctl">
        <div class="seek"><input type="range" id="seek" min="0" max="${c.dur}" step="0.01" value="0" aria-label="Position">${marks.map(m => `<button class="mark" style="left:${m[0] / c.dur * 100}%" data-a="p-seek" data-t="${m[0]}" aria-label="Comment: ${USERS[m[1]].nick}, ${tc(m[0])}" title="${USERS[m[1]].nick}, ${tc(m[0])}"></button>`).join('')}</div>
        <div class="p-row">
          <button class="ib" id="pp" data-a="p-play" aria-label="Play">${ic('play')}</button>
          <button class="ib" id="mu" data-a="p-mute" aria-label="Mute">${ic('volume-2')}</button>
          <span class="rng vol"><input type="range" id="vol" min="0" max="100" value="70" style="--p:70%" aria-label="Volume"></span>
          <span class="time"><b id="cur">0:00</b> / ${tc(c.dur)}</span><span class="sp"></span>
          <button class="ib txt" data-a="p-rate" aria-haspopup="menu" title="Speed" id="rate">1×</button>
          <button class="ib txt" data-a="p-qual" aria-haspopup="menu" title="Quality" id="qual">${c.res}</button>
          <button class="ib" data-a="p-loop" id="loop" aria-pressed="true" aria-label="Loop" title="Loop">${ic('repeat')}</button>
          <a class="ib" href="${src(c)}" download="${esc(title(c))}.mp4" aria-label="Download MP4" title="Download MP4, without a watermark">${ic('download')}</a>
          <button class="ib" data-a="p-full" aria-label="Full screen" title="Full screen">${ic('maximize')}</button>
        </div>
      </div>
      <p class="p-err" hidden>${ic('triangle-alert')}The file cannot be played. Check whether it is still in the clip folder.</p>
    </div>`;
  },
  mount(c) {
    const v = $('#vid'), box = $('#player'), seek = $('#seek'); if (!v) return;
    this.c = c = cut(c); this.loop = true; this.vl = 0.7; this.off = false; const au = this.au = $$('audio', box); this.vol();
    const paint = () => { const t = clamp(v.currentTime - c.from, 0, c.dur); seek.value = t; seek.style.setProperty('--p', t / c.dur * 100 + '%'); $('#cur').textContent = tc(t); $$('.frame .ov').forEach(o => o.classList.toggle('off', t < +o.dataset.a0 || t > +o.dataset.b0)); };
    const tick = () => { if (!v.isConnected) return au.forEach(a => a.pause()); if (!v.paused) au.forEach(a => { if (Math.abs(a.currentTime - v.currentTime) > 0.18) a.currentTime = v.currentTime; a.playbackRate = v.playbackRate; }); if (v.currentTime >= c.from + c.dur - 0.03) { if (this.loop) v.currentTime = c.from; else if (!v.paused) v.pause(); } paint(); requestAnimationFrame(tick); };
    v.addEventListener('loadedmetadata', () => { v.currentTime = c.from + (this.startAt || 0); this.startAt = 0; tick(); }, { once: true });
    v.addEventListener('ended', () => { if (this.loop) { v.currentTime = c.from; v.play(); } });
    v.addEventListener('error', () => { $('.p-err', box).hidden = false; });
    const st = () => { au.forEach(a => v.paused ? a.pause() : a.play().catch(() => {})); if (!v.isConnected) return; box.classList.toggle('paused', v.paused); $('#pp').innerHTML = ic(v.paused ? 'play' : 'pause'); $('#pp').setAttribute('aria-label', v.paused ? 'Play' : 'Pause'); };
    v.onplay = v.onpause = st; v.onclick = () => this.toggle();
    seek.oninput = () => { v.currentTime = c.from + +seek.value; };
    $('#vol').oninput = e => { this.vl = e.target.value / 100; this.off = false; e.target.style.setProperty('--p', e.target.value + '%'); this.vol(); };
    v.play().catch(() => {});
  },
  // Mix from the editor: the game and the microphone keep separate volumes after publishing too.
  vol() { const v = $('#vid'), e = this.c.edit, g = k => this.off ? 0 : clamp(this.vl * (e ? e.mute[k] ? 0 : e.vol[k] / 100 : 1), 0, 1); this.au.forEach(a => { a.volume = g(a.dataset.k); }); v.volume = g('game'); v.muted = this.off || this.au.length > 0; const x = this.off || !this.vl; $('#mu').innerHTML = ic(x ? 'volume-x' : 'volume-2'); $('#mu').setAttribute('aria-label', x ? 'Unmute' : 'Mute'); },
  toggle() { const v = $('#vid'); if (!v) return; if (v.paused) { if (v.currentTime >= this.c.from + this.c.dur - 0.1) v.currentTime = this.c.from; v.play().catch(() => {}); } else v.pause(); },
  seek(t) { const v = $('#vid'); if (v) { v.currentTime = this.c.from + clamp(t, 0, this.c.dur - 0.1); } },
  now() { return clamp(($('#vid')?.currentTime || 0) - this.c.from, 0, this.c.dur); },
};

/* Hover preview: one <video> element moves between the thumbnails */
const hv = document.createElement('video'); hv.muted = true; hv.playsInline = true; hv.className = 'hv'; hv.tabIndex = -1; hv.setAttribute('aria-hidden', 'true');
let hvT = 0, hvC = null;
function hoverOn(th) {
  let c = clipBy(th.dataset.pv); if (c && !th.closest('.lib')) c = cut(c); if (!c || S.demo !== 'data') return; clearTimeout(hvT);
  hvT = setTimeout(() => { hvC = c; hv.classList.remove('on'); hv.muted = true; const s = src(c); if (!hv.src.endsWith(s)) hv.src = s; th.append(hv); hv.currentTime = c.from; hv.play().then(() => hv.classList.add('on')).catch(() => {}); th.classList.add('pv'); }, 160);
}
function hoverOff(th) { clearTimeout(hvT); hv.pause(); hv.classList.remove('on'); th.classList.remove('pv'); const m = $('[data-a=pv-mute]', th); if (m) m.innerHTML = ic('volume-x'); }
hv.addEventListener('timeupdate', () => { if (!hvC) return; if (hv.currentTime > hvC.from + hvC.dur) hv.currentTime = hvC.from; hv.parentElement?.style.setProperty('--pv', (hv.currentTime - hvC.from) / hvC.dur * 100 + '%'); });
document.addEventListener('pointerover', e => { const t = e.target.closest?.('[data-pv]'); if (t && !t.contains(e.relatedTarget)) hoverOn(t); });
document.addEventListener('pointerout', e => { const t = e.target.closest?.('[data-pv]'); if (t && !t.contains(e.relatedTarget)) hoverOff(t); });
