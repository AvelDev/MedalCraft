// Dane przykładowe. Gry, osoby, liczby i komentarze są zmyślone.
const NOW = Date.now(), H = 3600e3, D = 24 * H;

const GAMES = {
  s9: { name: 'Strefa 9', scene: 1, color: '#c2410c', glyph: '<circle cx="12" cy="12" r="6"/><path d="M12 3v5M12 16v5M3 12h5M16 12h5"/>' },
  gt: { name: 'Wybrzeże GT', scene: 2, color: '#be123c', glyph: '<circle cx="12" cy="12" r="8"/><circle cx="12" cy="12" r="2"/><path d="M4.5 10h5.500M14 10h5.500M12 14v6"/>' },
  rdz: { name: 'Rdzeń', scene: 3, color: '#0e7490', glyph: '<path d="M12 3l8 4.500v9L12 21l-8-4.500v-9z"/><circle cx="12" cy="12" r="2.5"/>' },
  klo: { name: 'Klocki', scene: 4, color: '#3f7d20', glyph: '<path d="M12 3l8 4.500v9L12 21l-8-4.500v-9zM4 7.500l8 4.5 8-4.500M12 12v9"/>' },
  pol: { name: 'Północ', scene: 5, color: '#1d5f8a', glyph: '<path d="M3 19L10 6l4 7 2-3 5 9z"/>' },
  wie: { name: 'Trzy Wieże', scene: 6, color: '#7a5a16', glyph: '<path d="M7 21V9H5V4h3v2h2.500V4h3v2H16V4h3v5h-2v12zM10.5 21v-5h3v5"/>' },
};

const USERS = {
  kosmaty: { nick: 'Kosmaty', av: 1, bio: 'Gram po pracy, nagrywam głównie wpadki. Najczęściej Strefa 9 i wyścigi.', followers: 214, following: 63, views: 18420, me: true, status: 'online', game: 's9', banner: 'banner-5-02.jpg' },
  lira: { nick: 'Lira_', av: 2, bio: 'Trzy Wieże na środkowej alei. Klipy z rankedów.', followers: 1830, following: 91, views: 240600, status: 'online', game: 'wie', friend: true, banner: 'banner-6-10.jpg' },
  borsuk: { nick: 'Borsuk', av: 0, bio: 'Północ, każdy stok, każda noc.', followers: 942, following: 120, views: 88300, status: 'online', game: 'pol', friend: true, banner: 'banner-5-20.jpg' },
  majka: { nick: 'Majka', av: 3, bio: 'Rdzeń na czas. Rekord trasy: 1:58.', followers: 3120, following: 44, views: 512000, status: 'online', game: 'rdz', friend: true, banner: 'banner-3-20.jpg' },
  tofik: { nick: 'tofik', av: 4, bio: 'Buduję, potem spadam.', followers: 76, following: 80, views: 4100, status: 'online', game: null, friend: true, banner: 'banner-4-20.jpg' },
  zefir: { nick: 'Zefir', av: 7, bio: 'Wyścigi i nic poza tym.', followers: 5210, following: 18, views: 790400, status: 'offline', seen: '2 godz. temu', friend: true, banner: 'banner-2-10.jpg' },
  wektor: { nick: 'Wektor', av: 6, bio: 'Celność to nawyk.', followers: 388, following: 210, views: 36700, status: 'offline', seen: 'wczoraj', friend: true, banner: 'banner-1-10.jpg' },
  nocna: { nick: 'nocna_zmiana', av: 5, bio: 'Aktywność od 23:00.', followers: 129, following: 77, views: 9800, status: 'offline', seen: '5 dni temu', banner: 'banner-5-02.jpg', invite: 'in' },
  zolw: { nick: 'grubyzolw', av: 8, bio: 'Wspieram z tylnej linii.', followers: 54, following: 61, views: 2300, status: 'offline', seen: 'wczoraj', banner: 'banner-6-02.jpg', invite: 'in' },
  iskra: { nick: 'Iskra', av: 9, bio: 'Drwal z zamiłowania.', followers: 610, following: 132, views: 41200, status: 'online', game: 'klo', banner: 'banner-4-02.jpg', invite: 'out' },
};
const ME = 'kosmaty';

// from/dur: wycinek 24-sekundowej sceny demo; t: sekunda miniatury (parzysta)
let _id = 0;
const local = (game, title, ago, from, dur, t, o = {}) => ({
  id: 'k' + ++_id, local: true, user: ME, game, title, at: NOW - ago, from, dur, t,
  mb: +(dur * (o.res === '4K' ? 5.6 : o.res === '1440p' ? 3.3 : 2.05)).toFixed(1),
  res: '1080p', fps: 60, up: false, draft: false, fav: false, album: null, likes: 0, views: 0, tags: [], desc: '', vis: 'link', comments: [], ...o,
});
const CLIPS = [
  local('s9', 'Trzy tarcze jedną serią', 0.6 * H, 0, 18, 8),
  local('s9', '', 1.1 * H, 8, 15, 14, { mb: 30.8 }),
  local('gt', 'Hamowanie na ostatnią chwilę', 3 * H, 2, 21, 4, { fav: true, up: true, likes: 12, views: 143, tags: ['wyścigi'], desc: 'Myślałem, że wypadnę w barierkę.' }),
  local('pol', 'Obrót nad lasem', 1 * D + 2 * H, 1, 19, 2, { res: '1440p', fav: true, up: true, likes: 31, views: 402, album: 'a1', tags: ['snowboard', 'triki'] }),
  local('pol', '', 1 * D + 3 * H, 9, 14, 18, { res: '1440p' }),
  local('wie', 'Ostatnia wieża, 1 na 2', 2 * D + 1 * H, 3, 20, 10, { up: true, likes: 8, views: 96 }),
  local('wie', 'Do przycięcia: walka przy rzece', 2 * D + 2 * H, 0, 24, 4, { draft: true }),
  local('rdz', 'Przelot bez zadrapania', 3 * D + 4 * H, 4, 18, 20, { res: '4K', fps: 120, album: 'a1' }),
  local('klo', 'Kilof życia', 4 * D + 1 * H, 0, 16, 20),
  local('klo', '', 4 * D + 2 * H, 6, 12, 10),
  local('gt', 'Szlif: start z ósmego pola', 6 * D, 6, 17, 20, { draft: true, fps: 120 }),
  local('s9', 'Rozgrzewka przed meczem', 8 * D, 3, 21, 20, { up: true, likes: 3, views: 41, album: 'a2' }),
  local('rdz', 'Brama w ostatniej sekundzie', 11 * D, 10, 13, 12, { res: '4K' }),
];
const SHOTS = [{ id: 'z1', game: 'pol', at: NOW - 1 * D - 2 * H, img: 'thumb-5-12.jpg', mb: 2.4 }, { id: 'z2', game: 'gt', at: NOW - 6 * D, img: 'thumb-2-16.jpg', mb: 1.9 }, { id: 'z3', game: 'rdz', at: NOW - 11 * D, img: 'thumb-3-08.jpg', mb: 2.8 }];
const ALBUMS = [{ id: 'a1', name: 'Do pokazania' }, { id: 'a2', name: 'Treningi' }];

const c = (u, ago, text) => ({ u, at: NOW - ago, text });
const feed = (user, game, title, ago, from, dur, t, likes, views, o = {}) => ({
  id: 'f' + ++_id, user, game, title, at: NOW - ago, from, dur, t, likes, views, up: true, vis: 'public',
  res: '1080p', fps: 60, mb: +(dur * 2.05).toFixed(1), tags: [], desc: '', comments: [], ...o,
});
const FEED = [
  feed('majka', 'rdz', 'Cały kanał na jednym oddechu', 2 * H, 0, 24, 20, 1284, 21400, { tags: ['speedrun', 'rdzeń'], desc: 'Czterdzieste podejście tego wieczoru. Przy trzeciej bramie skrzydło minęło ścianę o włos.', comments: [c('borsuk', 1.6 * H, '@0:14 tu już myślałem, że po wszystkim'), c('lira', 1.2 * H, 'Jakiej czułości używasz?'), c('zefir', 0.8 * H, 'Druga brama @0:06, lepiej wejść od lewej. Zyskasz pół sekundy.')] }),
  feed('lira', 'wie', 'Boruta nie zdążył mrugnąć', 4 * H, 1, 20, 2, 642, 9100, { tags: ['ranked'], comments: [c('zolw', 3 * H, '@0:01 od razu w punkt'), c('kosmaty', 2 * H, 'I tak bym uciekł')] }),
  feed('borsuk', 'pol', 'Nocny zjazd, zorza i zero drzew na twarzy', 7 * H, 2, 21, 20, 903, 14800, { tags: ['snowboard'], desc: 'Stok nr 4, ustawienia bez zmian.', comments: [c('majka', 5 * H, 'Ten obrót @0:12!')] }),
  feed('zefir', 'gt', '236 km/h i widok na morze', 9 * H, 0, 22, 10, 2410, 38800, { tags: ['wyścigi'], comments: [c('wektor', 8 * H, 'Gdzie kupić taki spokój?')] }),
  feed('tofik', 'klo', 'Poszedłem po drewno, wróciłem z niczym', 12 * H, 0, 18, 20, 87, 940, { comments: [c('iskra', 9 * H, 'Drewno było @0:03 po lewej')] }),
  feed('wektor', 's9', 'Tarcza 09 z biodra', 20 * H, 6, 16, 10, 356, 5200, { tags: ['celowanie'] }),
  feed('iskra', 'klo', 'Las, który pamięta czasy sprzed aktualizacji', 1.3 * D, 5, 19, 6, 518, 7700),
  feed('majka', 'rdz', 'Seria z obu działek', 1.6 * D, 8, 15, 8, 771, 11200),
  feed('lira', 'wie', 'Cała fala jednym zaklęciem', 2.2 * D, 10, 13, 12, 1120, 16900, { tags: ['ranked'] }),
  feed('zefir', 'gt', 'Wyprzedzanie po zewnętrznej', 2.8 * D, 8, 16, 20, 1890, 30100),
  feed('borsuk', 'pol', 'Lądowanie na jednej krawędzi', 3.5 * D, 9, 14, 12, 440, 6100),
  feed('nocna', 's9', 'Ostatni magazynek o trzeciej nad ranem', 4.1 * D, 2, 19, 4, 95, 1300),
];

const NOTIFS = [
  { u: 'lira', kind: 'heart', text: 'lubi Twój klip', clip: 'k4', ago: '12 min temu', unread: true },
  { u: 'borsuk', kind: 'message-circle', text: 'komentuje „Obrót nad lasem”', clip: 'k4', ago: '40 min temu', unread: true },
  { u: 'nocna', kind: 'user-plus', text: 'zaprasza Cię do znajomych', ago: '2 godz. temu', unread: true },
  { u: 'iskra', kind: 'user-check', text: 'obserwuje Twój profil', ago: '5 godz. temu' },
  { u: 'zefir', kind: 'heart', text: 'lubi „Hamowanie na ostatnią chwilę”', clip: 'k3', ago: 'wczoraj' },
  { u: 'majka', kind: 'message-circle', text: 'komentuje „Obrót nad lasem”', clip: 'k4', ago: 'wczoraj' },
];
CLIPS[3].comments = [c('borsuk', 0.7 * H, 'Ten stok znam. @0:09 wchodzisz za szeroko.'), c('majka', 20 * H, 'Zapisuję jako tapetę')];

const SETTINGS = {
  trigger: 'game', target: 'screen', display: '0', res: '1080p', fps: '60', codec: 'h264', encoder: 'auto', bitrate: 16, buffer: 120, clip: 15, cursor: true, software: false,
  gameAudio: 'app', gameVol: 100, mic: 'default', micVol: 85, split: true, denoise: true, ptt: false,
  hkClip: 'F8', hkRec: 'Alt+F9', hkShot: 'Alt+F1', hkMic: 'Alt+M',
  dir: 'D:\\Wideo\\MedalCraft', limit: 500, autoDelete: false, autoDays: '30',
  sound: true, soundVol: 60, overlay: true, overlayPos: 'tr', notifyLikes: true, notifyFriends: true,
  vis: 'link', activity: true, drive: false,
};
