//! Sample data of the planned community part. Games, people and numbers are made up;
//! nothing here is stored or sent.
use super::{Comment, Demo, GameChip, Icons, MainWindow, Post, model};
use slint::{Color, ComponentHandle, Image, Model};

/// (name, colour)
const GAMES: [(&str, u32); 6] = [
    ("Zone 9", 0xc2410c),
    ("Coast GT", 0xbe123c),
    ("The Core", 0x0e7490),
    ("Blocks", 0x3f7d20),
    ("The North", 0x1d5f8a),
    ("Three Towers", 0x7a5a16),
];

struct Entry(
    &'static str, // title
    &'static str, // author
    usize,        // avatar
    usize,        // game
    usize,        // picture in Demo.pictures
    &'static str, // when
    &'static str, // duration
    i32,          // likes
    i32,          // comments
);

const FEED: [Entry; 12] = [
    Entry(
        "The whole canal in one breath",
        "Majka",
        3,
        2,
        0,
        "2 h ago",
        "0:24",
        1284,
        3,
    ),
    Entry(
        "Boruta did not even blink",
        "Lira_",
        2,
        5,
        1,
        "4 h ago",
        "0:20",
        642,
        2,
    ),
    Entry(
        "Night ride, northern lights and no tree in the face",
        "Borsuk",
        0,
        4,
        2,
        "7 h ago",
        "0:21",
        903,
        1,
    ),
    Entry(
        "236 km/h and a view of the sea",
        "Zefir",
        7,
        1,
        3,
        "9 h ago",
        "0:22",
        2410,
        1,
    ),
    Entry(
        "Went for wood, came back with nothing",
        "tofik",
        4,
        3,
        4,
        "12 h ago",
        "0:18",
        87,
        1,
    ),
    Entry(
        "Target 09 from the hip",
        "Wektor",
        6,
        0,
        5,
        "20 h ago",
        "0:16",
        356,
        0,
    ),
    Entry(
        "A forest that remembers the days before the update",
        "Iskra",
        9,
        3,
        6,
        "yesterday",
        "0:19",
        518,
        0,
    ),
    Entry(
        "A burst from both cannons",
        "Majka",
        3,
        2,
        7,
        "yesterday",
        "0:15",
        771,
        0,
    ),
    Entry(
        "The whole wave with one spell",
        "Lira_",
        2,
        5,
        8,
        "2 days ago",
        "0:13",
        1120,
        0,
    ),
    Entry(
        "Overtaking on the outside",
        "Zefir",
        7,
        1,
        9,
        "2 days ago",
        "0:16",
        1890,
        0,
    ),
    Entry(
        "Landing on one edge",
        "Borsuk",
        0,
        4,
        10,
        "3 days ago",
        "0:14",
        440,
        0,
    ),
    Entry(
        "The last magazine at three in the morning",
        "nocna_zmiana",
        5,
        0,
        11,
        "4 days ago",
        "0:19",
        95,
        0,
    ),
];

const MINE: [Entry; 3] = [
    Entry(
        "Braking at the last moment",
        "Shaggy",
        1,
        1,
        12,
        "3 h ago",
        "0:21",
        12,
        0,
    ),
    Entry(
        "A spin above the forest",
        "Shaggy",
        1,
        4,
        13,
        "yesterday",
        "0:19",
        31,
        2,
    ),
    Entry(
        "The last tower, 1 against 2",
        "Shaggy",
        1,
        5,
        14,
        "2 days ago",
        "0:20",
        8,
        0,
    ),
];

/// (post, author, avatar, when, text)
const COMMENTS: [(&str, &str, usize, &str, &str); 10] = [
    (
        "The whole canal in one breath",
        "Borsuk",
        0,
        "1 h ago",
        "0:14, here I thought it was all over",
    ),
    (
        "The whole canal in one breath",
        "Lira_",
        2,
        "1 h ago",
        "What sensitivity do you use?",
    ),
    (
        "The whole canal in one breath",
        "Zefir",
        7,
        "48 min ago",
        "Better take the second gate from the left. It saves half a second.",
    ),
    (
        "Boruta did not even blink",
        "grubyzolw",
        8,
        "3 h ago",
        "Right on target",
    ),
    (
        "Boruta did not even blink",
        "Shaggy",
        1,
        "2 h ago",
        "I would have got away anyway",
    ),
    (
        "Night ride, northern lights and no tree in the face",
        "Majka",
        3,
        "5 h ago",
        "That spin at 0:12!",
    ),
    (
        "236 km/h and a view of the sea",
        "Wektor",
        6,
        "8 h ago",
        "Where can I buy calm like that?",
    ),
    (
        "Went for wood, came back with nothing",
        "Iskra",
        9,
        "9 h ago",
        "The wood was at 0:03 on the left",
    ),
    (
        "A spin above the forest",
        "Borsuk",
        0,
        "42 min ago",
        "I know this slope. At 0:09 you go in too wide.",
    ),
    (
        "A spin above the forest",
        "Majka",
        3,
        "20 h ago",
        "Saving it as a wallpaper",
    ),
];

const FOLLOWED: [&str; 3] = ["Majka", "Borsuk", "Lira_"];

fn colour(rgb: u32) -> Color {
    Color::from_argb_encoded(0xff00_0000 | rgb)
}

pub struct Community {
    posts: Vec<Post>,
    mine: Vec<Post>,
    comments: Vec<(String, Comment)>,
}

impl Community {
    pub fn new(ui: &MainWindow) -> Self {
        let (demo, icons) = (ui.global::<Demo>(), ui.global::<Icons>());
        let avatars: Vec<Image> = demo.get_avatars().iter().collect();
        let pictures: Vec<Image> = demo.get_pictures().iter().collect();
        let glyphs = [
            icons.get_game_s9(),
            icons.get_game_gt(),
            icons.get_game_rdz(),
            icons.get_game_klo(),
            icons.get_game_pol(),
            icons.get_game_wie(),
        ];
        let post = |e: &Entry| Post {
            title: e.0.into(),
            author: e.1.into(),
            avatar: avatars[e.2].clone(),
            game: GAMES[e.3].0.into(),
            game_icon: glyphs[e.3].clone(),
            game_color: colour(GAMES[e.3].1),
            picture: pictures[e.4].clone(),
            when: e.5.into(),
            duration: e.6.into(),
            likes: e.7,
            liked: false,
            comments: e.8,
            saved: false,
        };
        demo.set_games(model(
            GAMES
                .iter()
                .zip(&glyphs)
                .map(|((name, rgb), icon)| GameChip {
                    name: (*name).into(),
                    icon: icon.clone(),
                    color: colour(*rgb),
                })
                .collect(),
        ));
        let community = Self {
            posts: FEED.iter().map(post).collect(),
            mine: MINE.iter().map(post).collect(),
            comments: COMMENTS
                .iter()
                .map(|c| {
                    (
                        c.0.to_owned(),
                        Comment {
                            author: c.1.into(),
                            avatar: avatars[c.2].clone(),
                            when: c.3.into(),
                            text: c.4.into(),
                        },
                    )
                })
                .collect(),
        };
        community.show(ui);
        community
    }

    pub fn show(&self, ui: &MainWindow) {
        let demo = ui.global::<Demo>();
        let (tab, game) = (demo.get_tab(), demo.get_game());
        let wanted = usize::try_from(game)
            .ok()
            .and_then(|i| GAMES.get(i))
            .map(|g| g.0);
        let mut feed: Vec<Post> = self
            .posts
            .iter()
            .filter(|p| wanted.is_none_or(|g| p.game == g))
            .filter(|p| tab != 1 || FOLLOWED.iter().any(|f| p.author == *f))
            .cloned()
            .collect();
        if tab == 2 {
            feed.sort_by_key(|p| std::cmp::Reverse(p.likes));
        }
        demo.set_feed(model(feed));
        demo.set_mine(model(self.mine.clone()));
        self.open(ui, &demo.get_post().title);
    }

    pub fn open(&self, ui: &MainWindow, title: &str) {
        let Some(post) = self
            .posts
            .iter()
            .chain(&self.mine)
            .find(|p| p.title == title)
        else {
            return;
        };
        let demo = ui.global::<Demo>();
        demo.set_post(post.clone());
        demo.set_comments(model(
            self.comments
                .iter()
                .filter(|(t, _)| t == title)
                .map(|(_, c)| c.clone())
                .collect(),
        ));
    }

    fn change(&mut self, title: &str, change: impl Fn(&mut Post)) {
        self.posts
            .iter_mut()
            .chain(&mut self.mine)
            .filter(|p| p.title == title)
            .for_each(change);
    }

    pub fn like(&mut self, ui: &MainWindow, title: &str) {
        self.change(title, |p| {
            p.liked = !p.liked;
            p.likes += if p.liked { 1 } else { -1 };
        });
        self.show(ui);
    }

    pub fn save(&mut self, ui: &MainWindow, title: &str) {
        self.change(title, |p| p.saved = !p.saved);
        self.show(ui);
    }

    pub fn comment(&mut self, ui: &MainWindow, text: &str) {
        let demo = ui.global::<Demo>();
        let title = demo.get_post().title.to_string();
        self.comments.push((
            title.clone(),
            Comment {
                author: "Shaggy".into(),
                avatar: demo.get_avatars().row_data(1).unwrap_or_default(),
                when: "now".into(),
                text: text.into(),
            },
        ));
        self.change(&title, |p| p.comments += 1);
        self.show(ui);
    }
}
