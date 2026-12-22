//! Sample data of the planned community part. Games, people and numbers are made up;
//! nothing here is stored or sent.
use super::{Comment, Demo, GameChip, Icons, MainWindow, Person, Post, model};
use slint::{Color, ComponentHandle, Image, Model};

/// (name, colour)
const GAMES: [(&str, u32); 6] = [
    ("Strefa 9", 0xc2410c),
    ("Wybrzeże GT", 0xbe123c),
    ("Rdzeń", 0x0e7490),
    ("Klocki", 0x3f7d20),
    ("Północ", 0x1d5f8a),
    ("Trzy Wieże", 0x7a5a16),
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
        "Cały kanał na jednym oddechu",
        "Majka",
        3,
        2,
        0,
        "2 godz. temu",
        "0:24",
        1284,
        3,
    ),
    Entry(
        "Boruta nie zdążył mrugnąć",
        "Lira_",
        2,
        5,
        1,
        "4 godz. temu",
        "0:20",
        642,
        2,
    ),
    Entry(
        "Nocny zjazd, zorza i zero drzew na twarzy",
        "Borsuk",
        0,
        4,
        2,
        "7 godz. temu",
        "0:21",
        903,
        1,
    ),
    Entry(
        "236 km/h i widok na morze",
        "Zefir",
        7,
        1,
        3,
        "9 godz. temu",
        "0:22",
        2410,
        1,
    ),
    Entry(
        "Poszedłem po drewno, wróciłem z niczym",
        "tofik",
        4,
        3,
        4,
        "12 godz. temu",
        "0:18",
        87,
        1,
    ),
    Entry(
        "Tarcza 09 z biodra",
        "Wektor",
        6,
        0,
        5,
        "20 godz. temu",
        "0:16",
        356,
        0,
    ),
    Entry(
        "Las, który pamięta czasy sprzed aktualizacji",
        "Iskra",
        9,
        3,
        6,
        "wczoraj",
        "0:19",
        518,
        0,
    ),
    Entry(
        "Seria z obu działek",
        "Majka",
        3,
        2,
        7,
        "wczoraj",
        "0:15",
        771,
        0,
    ),
    Entry(
        "Cała fala jednym zaklęciem",
        "Lira_",
        2,
        5,
        8,
        "2 dni temu",
        "0:13",
        1120,
        0,
    ),
    Entry(
        "Wyprzedzanie po zewnętrznej",
        "Zefir",
        7,
        1,
        9,
        "2 dni temu",
        "0:16",
        1890,
        0,
    ),
    Entry(
        "Lądowanie na jednej krawędzi",
        "Borsuk",
        0,
        4,
        10,
        "3 dni temu",
        "0:14",
        440,
        0,
    ),
    Entry(
        "Ostatni magazynek o trzeciej nad ranem",
        "nocna_zmiana",
        5,
        0,
        11,
        "4 dni temu",
        "0:19",
        95,
        0,
    ),
];

const MINE: [Entry; 3] = [
    Entry(
        "Hamowanie na ostatnią chwilę",
        "Kosmaty",
        1,
        1,
        12,
        "3 godz. temu",
        "0:21",
        12,
        0,
    ),
    Entry(
        "Obrót nad lasem",
        "Kosmaty",
        1,
        4,
        13,
        "wczoraj",
        "0:19",
        31,
        2,
    ),
    Entry(
        "Ostatnia wieża, 1 na 2",
        "Kosmaty",
        1,
        5,
        14,
        "2 dni temu",
        "0:20",
        8,
        0,
    ),
];

/// (post, author, avatar, when, text)
const COMMENTS: [(&str, &str, usize, &str, &str); 10] = [
    (
        "Cały kanał na jednym oddechu",
        "Borsuk",
        0,
        "1 godz. temu",
        "0:14, tu już myślałem, że po wszystkim",
    ),
    (
        "Cały kanał na jednym oddechu",
        "Lira_",
        2,
        "1 godz. temu",
        "Jakiej czułości używasz?",
    ),
    (
        "Cały kanał na jednym oddechu",
        "Zefir",
        7,
        "48 min temu",
        "Drugą bramę lepiej wziąć od lewej. Zyskasz pół sekundy.",
    ),
    (
        "Boruta nie zdążył mrugnąć",
        "grubyzolw",
        8,
        "3 godz. temu",
        "Od razu w punkt",
    ),
    (
        "Boruta nie zdążył mrugnąć",
        "Kosmaty",
        1,
        "2 godz. temu",
        "I tak bym uciekł",
    ),
    (
        "Nocny zjazd, zorza i zero drzew na twarzy",
        "Majka",
        3,
        "5 godz. temu",
        "Ten obrót w 0:12!",
    ),
    (
        "236 km/h i widok na morze",
        "Wektor",
        6,
        "8 godz. temu",
        "Gdzie kupić taki spokój?",
    ),
    (
        "Poszedłem po drewno, wróciłem z niczym",
        "Iskra",
        9,
        "9 godz. temu",
        "Drewno było w 0:03 po lewej",
    ),
    (
        "Obrót nad lasem",
        "Borsuk",
        0,
        "42 min temu",
        "Ten stok znam. W 0:09 wchodzisz za szeroko.",
    ),
    (
        "Obrót nad lasem",
        "Majka",
        3,
        "20 godz. temu",
        "Zapisuję jako tapetę",
    ),
];

/// (name, avatar, online, activity, friend)
const PEOPLE: [(&str, usize, bool, &str, bool); 9] = [
    ("Lira_", 2, true, "gra w Trzy Wieże", true),
    ("Borsuk", 0, true, "gra w Północ", true),
    ("Majka", 3, true, "gra w Rdzeń", true),
    ("tofik", 4, true, "online", true),
    ("Zefir", 7, false, "2 godz. temu", true),
    ("Wektor", 6, false, "wczoraj", true),
    ("nocna_zmiana", 5, false, "zaprasza do znajomych", false),
    ("grubyzolw", 8, false, "zaprasza do znajomych", false),
    ("Iskra", 9, true, "zaproszenie wysłane", false),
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
        demo.set_people(model(
            PEOPLE
                .iter()
                .map(|p| Person {
                    name: p.0.into(),
                    avatar: avatars[p.1].clone(),
                    online: p.2,
                    activity: p.3.into(),
                    friend: p.4,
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
                author: "Kosmaty".into(),
                avatar: demo.get_avatars().row_data(1).unwrap_or_default(),
                when: "teraz".into(),
                text: text.into(),
            },
        ));
        self.change(&title, |p| p.comments += 1);
        self.show(ui);
    }
}
