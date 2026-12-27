// Sample data. The games, people, numbers and comments are made up.
const NOW = Date.now(), H = 3600e3, D = 24 * H;

const GAMES = {
  s9: { name: 'Zone 9', scene: 1, color: '#c2410c', glyph: '<circle cx="12" cy="12" r="6"/><path d="M12 3v5M12 16v5M3 12h5M16 12h5"/>' },
  gt: { name: 'Coast GT', scene: 2, color: '#be123c', glyph: '<circle cx="12" cy="12" r="8"/><circle cx="12" cy="12" r="2"/><path d="M4.5 10h5.500M14 10h5.500M12 14v6"/>' },
  rdz: { name: 'Core', scene: 3, color: '#0e7490', glyph: '<path d="M12 3l8 4.500v9L12 21l-8-4.500v-9z"/><circle cx="12" cy="12" r="2.5"/>' },
  klo: { name: 'Blocks', scene: 4, color: '#3f7d20', glyph: '<path d="M12 3l8 4.500v9L12 21l-8-4.500v-9zM4 7.500l8 4.5 8-4.500M12 12v9"/>' },
  pol: { name: 'North', scene: 5, color: '#1d5f8a', glyph: '<path d="M3 19L10 6l4 7 2-3 5 9z"/>' },
  wie: { name: 'Three Towers', scene: 6, color: '#7a5a16', glyph: '<path d="M7 21V9H5V4h3v2h2.500V4h3v2H16V4h3v5h-2v12zM10.5 21v-5h3v5"/>' },
};

const USERS = {
  shaggy: { nick: 'Shaggy', av: 1, bio: 'I play after work and mostly record fails. Usually Zone 9 and racing.', followers: 214, following: 63, views: 18420, me: true, status: 'online', game: 's9', banner: 'banner-5-02.jpg' },
  lira: { nick: 'Lira_', av: 2, bio: 'Three Towers in the mid lane. Clips from ranked.', followers: 1830, following: 91, views: 240600, status: 'online', game: 'wie', friend: true, banner: 'banner-6-10.jpg' },
  badger: { nick: 'Badger', av: 0, bio: 'North, every slope, every night.', followers: 942, following: 120, views: 88300, status: 'online', game: 'pol', friend: true, banner: 'banner-5-20.jpg' },
  maya: { nick: 'Maya', av: 3, bio: 'Core against the clock. Track record: 1:58.', followers: 3120, following: 44, views: 512000, status: 'online', game: 'rdz', friend: true, banner: 'banner-3-20.jpg' },
  toffee: { nick: 'toffee', av: 4, bio: 'I build, then I fall off.', followers: 76, following: 80, views: 4100, status: 'online', game: null, friend: true, banner: 'banner-4-20.jpg' },
  zephyr: { nick: 'Zephyr', av: 7, bio: 'Racing and nothing else.', followers: 5210, following: 18, views: 790400, status: 'offline', seen: '2 h ago', friend: true, banner: 'banner-2-10.jpg' },
  vector: { nick: 'Vector', av: 6, bio: 'Accuracy is a habit.', followers: 388, following: 210, views: 36700, status: 'offline', seen: 'yesterday', friend: true, banner: 'banner-1-10.jpg' },
  night: { nick: 'night_shift', av: 5, bio: 'Active from 11 PM.', followers: 129, following: 77, views: 9800, status: 'offline', seen: '5 days ago', banner: 'banner-5-02.jpg', invite: 'in' },
  turtle: { nick: 'fatturtle', av: 8, bio: 'Support from the back line.', followers: 54, following: 61, views: 2300, status: 'offline', seen: 'yesterday', banner: 'banner-6-02.jpg', invite: 'in' },
  spark: { nick: 'Spark', av: 9, bio: 'Lumberjack at heart.', followers: 610, following: 132, views: 41200, status: 'online', game: 'klo', banner: 'banner-4-02.jpg', invite: 'out' },
};
const ME = 'shaggy';

// from/dur: a part of the 24-second demo scene; t: second of the thumbnail (even)
let _id = 0;
const local = (game, title, ago, from, dur, t, o = {}) => ({
  id: 'k' + ++_id, local: true, user: ME, game, title, at: NOW - ago, from, dur, t,
  mb: +(dur * (o.res === '4K' ? 5.6 : o.res === '1440p' ? 3.3 : 2.05)).toFixed(1),
  res: '1080p', fps: 60, up: false, draft: false, fav: false, album: null, likes: 0, views: 0, tags: [], desc: '', vis: 'link', comments: [], ...o,
});
const CLIPS = [
  local('s9', 'Three targets in one burst', 0.6 * H, 0, 18, 8),
  local('s9', '', 1.1 * H, 8, 15, 14, { mb: 30.8 }),
  local('gt', 'Braking at the last moment', 3 * H, 2, 21, 4, { fav: true, up: true, likes: 12, views: 143, tags: ['racing'], desc: 'I thought I would hit the barrier.' }),
  local('pol', 'Spin over the forest', 1 * D + 2 * H, 1, 19, 2, { res: '1440p', fav: true, up: true, likes: 31, views: 402, album: 'a1', tags: ['snowboard', 'tricks'] }),
  local('pol', '', 1 * D + 3 * H, 9, 14, 18, { res: '1440p' }),
  local('wie', 'Last tower, 1 vs 2', 2 * D + 1 * H, 3, 20, 10, { up: true, likes: 8, views: 96 }),
  local('wie', 'To trim: fight by the river', 2 * D + 2 * H, 0, 24, 4, { draft: true }),
  local('rdz', 'A run without a scratch', 3 * D + 4 * H, 4, 18, 20, { res: '4K', fps: 120, album: 'a1' }),
  local('klo', 'Pickaxe of a lifetime', 4 * D + 1 * H, 0, 16, 20),
  local('klo', '', 4 * D + 2 * H, 6, 12, 10),
  local('gt', 'Practice: start from eighth', 6 * D, 6, 17, 20, { draft: true, fps: 120 }),
  local('s9', 'Warm-up before the match', 8 * D, 3, 21, 20, { up: true, likes: 3, views: 41, album: 'a2' }),
  local('rdz', 'Gate in the last second', 11 * D, 10, 13, 12, { res: '4K' }),
];
const SHOTS = [{ id: 'z1', game: 'pol', at: NOW - 1 * D - 2 * H, img: 'thumb-5-12.jpg', mb: 2.4 }, { id: 'z2', game: 'gt', at: NOW - 6 * D, img: 'thumb-2-16.jpg', mb: 1.9 }, { id: 'z3', game: 'rdz', at: NOW - 11 * D, img: 'thumb-3-08.jpg', mb: 2.8 }];
const ALBUMS = [{ id: 'a1', name: 'To show' }, { id: 'a2', name: 'Practice' }];

const c = (u, ago, text) => ({ u, at: NOW - ago, text });
const feed = (user, game, title, ago, from, dur, t, likes, views, o = {}) => ({
  id: 'f' + ++_id, user, game, title, at: NOW - ago, from, dur, t, likes, views, up: true, vis: 'public',
  res: '1080p', fps: 60, mb: +(dur * 2.05).toFixed(1), tags: [], desc: '', comments: [], ...o,
});
const FEED = [
  feed('maya', 'rdz', 'The whole canal in one breath', 2 * H, 0, 24, 20, 1284, 21400, { tags: ['speedrun', 'core'], desc: 'Fortieth attempt that evening. At the third gate the wing missed the wall by a hair.', comments: [c('badger', 1.6 * H, '@0:14 here I thought it was all over'), c('lira', 1.2 * H, 'What sensitivity do you use?'), c('zephyr', 0.8 * H, 'Second gate @0:06, better to enter from the left. You gain half a second.')] }),
  feed('lira', 'wie', 'Boruta had no time to blink', 4 * H, 1, 20, 2, 642, 9100, { tags: ['ranked'], comments: [c('turtle', 3 * H, '@0:01 right on the spot'), c('shaggy', 2 * H, 'I would have escaped anyway')] }),
  feed('badger', 'pol', 'Night run, aurora and zero trees in the face', 7 * H, 2, 21, 20, 903, 14800, { tags: ['snowboard'], desc: 'Slope no. 4, same settings as always.', comments: [c('maya', 5 * H, 'That spin @0:12!')] }),
  feed('zephyr', 'gt', '236 km/h with a sea view', 9 * H, 0, 22, 10, 2410, 38800, { tags: ['racing'], comments: [c('vector', 8 * H, 'Where can I buy calm like that?')] }),
  feed('toffee', 'klo', 'Went for wood, came back with nothing', 12 * H, 0, 18, 20, 87, 940, { comments: [c('spark', 9 * H, 'The wood was @0:03 on the left')] }),
  feed('vector', 's9', 'Target 09 from the hip', 20 * H, 6, 16, 10, 356, 5200, { tags: ['aiming'] }),
  feed('spark', 'klo', 'A forest that remembers the time before the update', 1.3 * D, 5, 19, 6, 518, 7700),
  feed('maya', 'rdz', 'A burst from both cannons', 1.6 * D, 8, 15, 8, 771, 11200),
  feed('lira', 'wie', 'The whole wave with one spell', 2.2 * D, 10, 13, 12, 1120, 16900, { tags: ['ranked'] }),
  feed('zephyr', 'gt', 'Overtaking on the outside', 2.8 * D, 8, 16, 20, 1890, 30100),
  feed('badger', 'pol', 'Landing on one edge', 3.5 * D, 9, 14, 12, 440, 6100),
  feed('night', 's9', 'The last magazine at three in the morning', 4.1 * D, 2, 19, 4, 95, 1300),
];

const NOTIFS = [
  { u: 'lira', kind: 'heart', text: 'likes your clip', clip: 'k4', ago: '12 min ago', unread: true },
  { u: 'badger', kind: 'message-circle', text: 'comments on “Spin over the forest”', clip: 'k4', ago: '40 min ago', unread: true },
  { u: 'night', kind: 'user-plus', text: 'invites you to be friends', ago: '2 h ago', unread: true },
  { u: 'spark', kind: 'user-check', text: 'follows your profile', ago: '5 h ago' },
  { u: 'zephyr', kind: 'heart', text: 'likes “Braking at the last moment”', clip: 'k3', ago: 'yesterday' },
  { u: 'maya', kind: 'message-circle', text: 'comments on “Spin over the forest”', clip: 'k4', ago: 'yesterday' },
];
CLIPS[3].comments = [c('badger', 0.7 * H, 'I know this slope. @0:09 you go in too wide.'), c('maya', 20 * H, 'Saving it as a wallpaper')];

const SETTINGS = {
  trigger: 'game', target: 'screen', display: '0', res: '1080p', fps: '60', codec: 'h264', encoder: 'auto', bitrate: 16, buffer: 120, clip: 15, cursor: true, software: false,
  gameAudio: 'app', gameVol: 100, mic: 'default', micVol: 85, split: true, denoise: true, ptt: false,
  hkClip: 'F8', hkRec: 'Alt+F9', hkShot: 'Alt+F1', hkMic: 'Alt+M',
  dir: 'D:\\Videos\\MedalCraft', limit: 500, autoDelete: false, autoDays: '30',
  sound: true, soundVol: 60, overlay: true, overlayPos: 'tr', notifyLikes: true, notifyFriends: true,
  vis: 'link', activity: true, drive: false,
};
