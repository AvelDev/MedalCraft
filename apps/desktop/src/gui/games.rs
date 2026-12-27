//! Icons of games on the screen. The window asks for one by the name of the game; it gets the
//! picture if it is ready, and until then a tile with a letter. One picture is shared by every
//! place of the same size, so thousands of clips cost as much as a few.
use super::{GameLook, Games, MainWindow, shelf};
use image::RgbaImage;
use medalcraft_core::library::{game_icon_key, icon_number, icon_path, program_icon_key};
use medalcraft_platform::pictures;
use slint::{Color, ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer, SharedString};
use std::{
    cell::RefCell,
    collections::HashMap,
    path::{Path, PathBuf},
    sync::mpsc,
};

/// Backgrounds of the letters; white is easy to read on each of them.
const COLORS: [u32; 12] = [
    0x7c_3a_ed, 0x4f_5b_d5, 0x25_63_c9, 0x0e_72_90, 0x0f_76_6e, 0x2b_7a_3d, 0x5c_70_1c, 0x8f_5f_0a,
    0xb0_4a_14, 0xb9_32_33, 0xb0_2a_6b, 0x91_37_a8,
];
/// Part of the place that a picture on a light plate takes.
const ON_PLATE: f32 = 0.8;
/// An icon whose lightest parts are darker than this disappears on a dark background.
const DARK: f32 = 0.12;
/// And one whose darkest parts are lighter than this, on a light one.
const PALE: f32 = 0.72;
/// Pictures in the sizes of the window; a few for each game.
const SIZED: usize = 512;

struct Ready {
    picture: RgbaImage,
    dark: bool,
    pale: bool,
}

enum State {
    Asked,
    Missing,
    Ready(Ready),
}

#[derive(Default)]
struct Marks {
    library: PathBuf,
    states: HashMap<String, State>,
    sized: HashMap<(String, i32), Image>,
    /// To the thread that reads files; it starts with the first question.
    asked: Option<mpsc::Sender<(PathBuf, String)>>,
    window: slint::Weak<MainWindow>,
    /// The window has a light look.
    light: bool,
}

thread_local! {
    /// Not in `Gui`: the window asks in the middle of any work.
    static MARKS: RefCell<Marks> = RefCell::default();
}

fn read(library: &Path, key: &str) -> State {
    let icon = pictures::of_file(&icon_path(library, key));
    let picture = icon.and_then(|i| RgbaImage::from_raw(i.width, i.height, i.rgba));
    picture.map_or(State::Missing, |picture| {
        let (dark, pale) = (is_dark(&picture), is_pale(&picture));
        State::Ready(Ready {
            picture,
            dark,
            pale,
        })
    })
}

/// Nearly everything that is seen of the picture is as dark as the window.
fn is_dark(picture: &RgbaImage) -> bool {
    nearly_all(picture, |light| light <= DARK)
}

/// The same for a light window.
fn is_pale(picture: &RgbaImage) -> bool {
    nearly_all(picture, |light| light >= PALE)
}

fn nearly_all(picture: &RgbaImage, is: impl Fn(f32) -> bool) -> bool {
    let part = |c: u8| (f32::from(c) / 255.0).powf(2.2);
    let (mut all, mut others) = (0u32, 0u32);
    for pixel in picture.pixels().filter(|p| p.0[3] > 100) {
        let [r, g, b, _] = pixel.0;
        all += 1;
        others += u32::from(!is(0.2126 * part(r) + 0.7152 * part(g) + 0.0722 * part(b)));
    }
    others * 20 < all
}

/// The first letter or digit of any script; for a name without them its first character.
fn letter(name: &str) -> String {
    let name = name.trim();
    let first = name.chars().find(|c| c.is_alphanumeric());
    let Some(first) = first.or_else(|| name.chars().next()) else {
        return "?".into();
    };
    let upper: Vec<char> = first.to_uppercase().collect();
    match upper[..] {
        [one] => one.to_string(),
        // "ß" would become two letters.
        _ => first.to_string(),
    }
}

/// The same on every computer, so a game does not change its color.
fn color(key: &str) -> u32 {
    // Names that differ only at the end differ only in some of the bits.
    let n = icon_number(key);
    let n = (n ^ (n >> 32)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    COLORS[(n >> 32) as usize % COLORS.len()]
}

impl Marks {
    /// Asks for the icon when nobody has yet.
    fn is_ready(&mut self, key: &str) -> bool {
        match self.states.get(key) {
            Some(State::Ready(_)) => true,
            Some(_) => false,
            None => {
                self.states.insert(key.to_owned(), State::Asked);
                self.ask(key);
                false
            }
        }
    }

    fn ask(&mut self, key: &str) {
        let window = &self.window;
        let asked = self.asked.get_or_insert_with(|| {
            let (tx, rx) = mpsc::channel::<(PathBuf, String)>();
            let window = window.clone();
            std::thread::spawn(move || {
                while let Ok(first) = rx.recv() {
                    // All that wait come at once, so that the window is drawn once.
                    let keys = std::iter::once(first).chain(rx.try_iter());
                    let read: Vec<_> = keys.map(|(l, k)| (read(&l, &k), l, k)).collect();
                    let sent = window.upgrade_in_event_loop(move |ui| {
                        MARKS.with_borrow_mut(|m| m.answer(read));
                        let games = ui.global::<Games>();
                        games.set_loaded(games.get_loaded() + 1);
                    });
                    if sent.is_err() {
                        return; // the window is closed
                    }
                }
            });
            tx
        });
        let _ = asked.send((self.library.clone(), key.to_owned()));
    }

    fn answer(&mut self, read: Vec<(State, PathBuf, String)>) {
        for (state, library, key) in read {
            if library == self.library {
                self.sized.retain(|(k, _), _| *k != key);
                self.states.insert(key, state);
            }
        }
    }

    fn picture(&mut self, key: String, pixels: i32) -> Option<(Image, bool)> {
        let State::Ready(ready) = self.states.get(&key)? else {
            return None;
        };
        let plate = if self.light { ready.pale } else { ready.dark };
        let place = (key, pixels);
        if let Some(image) = self.sized.get(&place) {
            return Some((image.clone(), plate));
        }
        let side = match plate {
            true => (pixels as f32 * ON_PLATE).round() as u32,
            false => pixels as u32,
        };
        let small = pictures::scale(ready.picture.clone(), side.max(1));
        let (width, height) = small.dimensions();
        let buffer =
            SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(small.as_raw(), width, height);
        let image = Image::from_rgba8(buffer);
        if self.sized.len() >= SIZED {
            self.sized.clear();
        }
        self.sized.insert(place, image.clone());
        Some((image, plate))
    }

    fn look(&mut self, name: &str, file: &str, pixels: i32) -> GameLook {
        if name.is_empty() || name == shelf::no_game() || name == shelf::screen() {
            return GameLook {
                none: true,
                ..GameLook::default()
            };
        }
        let pixels = pixels.clamp(1, 256);
        let key = game_icon_key(name);
        let program = (!file.is_empty()).then(|| program_icon_key(file));
        let keys = [Some(key.clone()), program];
        let ready = keys.into_iter().flatten().find(|k| self.is_ready(k));
        let found = ready.and_then(|k| self.picture(k, pixels));
        let mut look = GameLook {
            letter: SharedString::from(letter(name)),
            color: Color::from_argb_encoded(0xff00_0000 | color(&key)),
            ..GameLook::default()
        };
        if let Some((picture, dark)) = found {
            (look.picture, look.has_picture, look.plate) = (picture, true, dark);
        }
        look
    }
}

/// `library`: the folder with the clips, where the icons are kept.
pub fn connect(ui: &MainWindow, library: PathBuf) {
    MARKS.with_borrow_mut(|m| {
        *m = Marks {
            light: m.light,
            library,
            window: ui.as_weak(),
            ..Marks::default()
        };
    });
    ui.global::<Games>()
        .on_look(|name, file, pixels, _| MARKS.with_borrow_mut(|m| m.look(&name, &file, pixels)));
}

/// Which icons need a plate depends on the background.
pub fn set_light(ui: &MainWindow, light: bool) {
    MARKS.with_borrow_mut(|m| {
        m.light = light;
        m.sized.clear();
    });
    let games = ui.global::<Games>();
    games.set_loaded(games.get_loaded() + 1);
}

/// New icons were kept: those that are missing or small are read again. A small one stays
/// on the screen until then.
pub fn refresh(ui: &MainWindow) {
    MARKS.with_borrow_mut(|m| {
        m.states.retain(|_, s| matches!(s, State::Ready(_)));
        let small = |s: &State| matches!(s, State::Ready(r) if r.picture.width() < 48);
        let again = m.states.iter().filter(|(_, s)| small(s));
        for key in again.map(|(k, _)| k.clone()).collect::<Vec<_>>() {
            m.ask(&key);
        }
    });
    let games = ui.global::<Games>();
    games.set_loaded(games.get_loaded() + 1);
}

/// For tests, which have no event loop: everything that was asked for, now.
#[cfg(test)]
pub fn read_now(ui: &MainWindow) {
    MARKS.with_borrow_mut(|m| {
        let waiting = m.states.iter().filter(|(_, s)| matches!(s, State::Asked));
        let keys: Vec<String> = waiting.map(|(k, _)| k.clone()).collect();
        let library = m.library.clone();
        m.answer(
            keys.into_iter()
                .map(|k| (read(&library, &k), library.clone(), k))
                .collect(),
        );
    });
    let games = ui.global::<Games>();
    games.set_loaded(games.get_loaded() + 1);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::{
        App, ClipItem, ClipRow, Form, GameEntry, Lib, MenuItem, Player, SpaceRow, lang, model,
        offscreen::Offscreen,
    };
    use image::Rgba;
    use std::time::Instant;

    /// Made up, one of each kind of an icon that is hard to show.
    const ROUND: &str = "Green Valley";
    const BLACK: &str = "Nocny Cień";
    const TINY: &str = "Old Racer 2";
    const SQUARE: &str = "星の旅";
    const NONE: &str = "Żaglowce: Bitwa o Zatokę Długich Nazw";
    const GREEK: &str = "Ωκεανός";

    fn save(library: &Path, key: &str, side: u32, pixel: impl Fn(f32, f32) -> [u8; 4]) {
        let to = icon_path(library, key);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        let at = |n: u32| (n as f32 + 0.5) / side as f32 * 2.0 - 1.0;
        RgbaImage::from_fn(side, side, |x, y| Rgba(pixel(at(x), at(y))))
            .save(to)
            .unwrap();
    }

    fn library() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let ring = |x: f32, y: f32| x.hypot(y);
        save(dir.path(), &game_icon_key(ROUND), 128, |x, y| {
            match ring(x, y) {
                r if r > 1.0 => [255, 255, 255, 0],
                r if r > 0.6 => [60, 190, 90, 255],
                _ => [250, 230, 120, 255],
            }
        });
        save(dir.path(), &game_icon_key(BLACK), 128, |x, y| {
            let on = ring(x, y) < 1.0 && ring(x - 0.5, y) > 0.7;
            [16, 16, 20, if on { 255 } else { 0 }]
        });
        save(dir.path(), &game_icon_key(TINY), 16, |x, y| match x * y {
            p if p > 0.0 => [220, 60, 50, 255],
            _ => [240, 240, 240, 255],
        });
        save(dir.path(), &game_icon_key(SQUARE), 48, |_, y| {
            [40, 90, (150.0 + 90.0 * y) as u8, 255]
        });
        dir
    }

    #[test]
    fn letters_of_any_script_on_readable_colors() {
        for (name, first) in [
            ("żaglowce", "Ż"),
            ("  2048", "2"),
            ("«Ωκεανός»", "Ω"),
            ("星の旅", "星"),
            ("العاب", "ا"),
            ("ßtrand", "ß"),
            ("한국", "한"),
            ("!!!", "!"),
            ("", "?"),
        ] {
            assert_eq!(letter(name), first, "{name}");
        }
        let part = |c: u32, shift: u32| {
            let c = ((c >> shift) & 0xff) as f32 / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        let light = |c: u32| 0.2126 * part(c, 16) + 0.7152 * part(c, 8) + 0.0722 * part(c, 0);
        for c in COLORS {
            assert!(1.05 / (light(c) + 0.05) > 4.5, "letter on {c:06x}");
            let menu = light(0x2a_2a_33) + 0.05;
            assert!((light(c) + 0.05) / menu > 1.6, "{c:06x} in a menu");
        }
        let used: std::collections::HashSet<u32> = (0..100)
            .map(|i| color(&game_icon_key(&format!("Game {i}"))))
            .collect();
        assert!(used.len() > 9);
        assert_eq!(
            color(&game_icon_key("Game  7")),
            color(&game_icon_key("game 7"))
        );
    }

    #[test]
    fn a_picture_is_shared_and_missing_ones_get_a_letter() {
        let dir = library();
        save(dir.path(), &program_icon_key("Notepad.exe"), 48, |_, _| {
            [90, 160, 250, 255]
        });
        let broken = icon_path(dir.path(), &game_icon_key("Zepsuta"));
        std::fs::write(&broken, b"\x89PNG\r\n\x1a\n nothing").unwrap();
        let o = Offscreen::new(200, 200);
        connect(&o.ui, dir.path().into());
        let games = o.ui.global::<Games>();
        let ask = |name: &str, file: &str, pixels| {
            let look = || games.invoke_look(name.into(), file.into(), pixels, 0);
            if !look().has_picture {
                read_now(&o.ui);
            }
            look()
        };
        let first = games.invoke_look(ROUND.into(), "".into(), 18, 0);
        assert!(!first.has_picture && first.letter == "G");
        let round = ask(ROUND, "", 18);
        assert!(round.has_picture && !round.plate);
        assert_eq!(round.picture.size(), (18, 18).into());
        assert!(round.picture == ask("green  valley", "", 18).picture);
        assert_eq!(ask(ROUND, "", 36).picture.size(), (36, 36).into());
        assert_eq!(ask(TINY, "", 40).picture.size(), (40, 40).into());
        let black = ask(BLACK, "", 40);
        assert!(black.plate && black.picture.size() == (32, 32).into());
        for name in ["Zepsuta", NONE] {
            let look = ask(name, "", 18);
            assert!(!look.has_picture && !look.none && !look.letter.is_empty());
        }
        assert!(ask("Notepad.exe", "Notepad.exe", 24).has_picture);
        assert!(ask(shelf::no_game(), "", 18).none && ask("", "", 18).none);
        // A new icon shows up after the news from the engine.
        save(dir.path(), &game_icon_key(NONE), 64, |_, _| {
            [200, 90, 90, 255]
        });
        assert!(!ask(NONE, "", 18).has_picture);
        refresh(&o.ui);
        let tiny = games.invoke_look(TINY.into(), "".into(), 40, 0);
        assert!(tiny.has_picture, "a small one does not blink");
        assert!(ask(NONE, "", 18).has_picture);
        assert!(
            ask(ROUND, "", 18).picture == round.picture,
            "a good one stays"
        );
    }

    fn clip(id: usize, game: &str) -> ClipItem {
        ClipItem {
            id: id.to_string().into(),
            title: format!("Clip {id}").into(),
            game: game.into(),
            when: "14:05".into(),
            duration: "0:30".into(),
            kind: "clip".into(),
            size: "123 MB".into(),
            status: "disk".into(),
            status_text: lang::tr!("On the disk").into(),
            progress: -1.0,
            smaller: -1.0,
            primary: lang::tr!("Copy file").into(),
            ..ClipItem::default()
        }
    }

    fn rows(count: usize, columns: usize) -> slint::ModelRc<ClipRow> {
        let games = [ROUND, BLACK, TINY, SQUARE, NONE, shelf::no_game(), GREEK];
        let row = |r: usize| ClipRow {
            headed: r == 0,
            cells: model(
                (r * columns..count.min((r + 1) * columns))
                    .map(|i| ClipItem {
                        heading: if i == 0 { "24.12" } else { "" }.into(),
                        heading_game: if i == 0 { games[0] } else { "" }.into(),
                        ..clip(i, games[i % games.len()])
                    })
                    .collect(),
            ),
        };
        model((0..count.div_ceil(columns)).map(row).collect())
    }

    fn show(o: &Offscreen, name: &str) {
        o.press_nothing();
        read_now(&o.ui);
        o.press_nothing();
        o.picture(name);
    }

    fn views(code: &'static str, scale: f32, icons: bool) {
        let dir = if icons {
            library()
        } else {
            tempfile::tempdir().unwrap()
        };
        let o = Offscreen::scaled(1280, 800, scale);
        lang::use_language(code);
        lang::show();
        connect(&o.ui, dir.path().into());
        let look = if icons { "icons" } else { "letters" };
        let name = |view: &str| format!("games-{view}-{code}-{}-{look}", (scale * 100.0) as u32);
        let (app, lib, form) = (
            o.ui.global::<App>(),
            o.ui.global::<Lib>(),
            o.ui.global::<Form>(),
        );
        app.set_game(SQUARE.into());
        app.set_game_why(lang::tr!("Added by you").into());
        app.set_capturing(true);
        app.set_view("library".into());
        lib.set_loading(false);
        lib.set_found(7);
        lib.set_count_all(7);
        lib.set_rows(rows(7, 3));
        let entry = |id: &str, text: &str, checked| MenuItem {
            id: id.into(),
            text: text.into(),
            checked,
            danger: false,
            hidden: false,
        };
        let mut filter = vec![entry("", lang::tr!("All games"), true)];
        let names = [ROUND, BLACK, TINY, SQUARE, NONE, shelf::no_game(), GREEK];
        filter.extend(names.map(|n| entry(n, n, false)));
        lib.set_games(model(filter));
        show(&o, &name("cards"));
        o.click(300.0, 28.0);
        show(&o, &name("menu"));
        o.press(slint::platform::Key::Escape);
        lib.set_game_chosen(true);
        lib.set_game_text(BLACK.into());
        lib.set_as_list(true);
        lib.set_rows(rows(7, 1));
        show(&o, &name("list"));
        o.click(420.0, 92.0);
        show(&o, &name("filter"));
        o.press(slint::platform::Key::Escape);

        let mut open = clip(1, BLACK);
        open.title = "Clip".into();
        o.ui.global::<Player>().set_clip(open);
        app.set_view("clip".into());
        show(&o, &name("player"));

        let games = |list: &[(&str, &str)]| {
            let entry = |(name, file): &(&str, &str)| GameEntry {
                name: (*name).into(),
                file: (*file).into(),
            };
            model(list.iter().map(entry).collect())
        };
        form.set_section("games".into());
        form.set_unsure_games(games(&[(NONE, "ships.exe")]));
        form.set_added_games(games(&[(ROUND, "valley.exe"), (TINY, "racer.exe")]));
        form.set_ignored_games(games(&[("editor.exe", "editor.exe")]));
        app.set_view("settings".into());
        show(&o, &name("settings"));
        form.set_section("storage".into());
        let space = |name: &str, game: &str, detail: &str| SpaceRow {
            name: name.into(),
            game: game.into(),
            detail: detail.into(),
            size: "1,2 GB".into(),
            ..SpaceRow::default()
        };
        form.set_largest(model(vec![
            space("Clip 1", ROUND, ROUND),
            space("Clip 2", BLACK, BLACK),
        ]));
        form.set_by_game(model(names.map(|n| space(n, n, "12")).to_vec()));
        let (wide, high) = ((1280.0 * scale) as u32, (1500.0 * scale) as u32);
        o.ui.window().set_size(slint::PhysicalSize::new(wide, high));
        show(&o, &name("storage"));
        form.set_section("second".into());
        let scopes = [lang::tr!("Every game"), ROUND, NONE].map(SharedString::from);
        form.set_second_scopes(model(scopes.to_vec()));
        form.set_second_scope_files(model(["", "valley.exe", "z.exe"].map(Into::into).to_vec()));
        form.set_second_scope(1);
        show(&o, &name("second"));
    }

    /// Pictures for people; here only that nothing breaks while they are drawn.
    #[test]
    fn views_with_games_in_three_languages_and_two_scales() {
        for (code, scale, icons) in [
            ("en", 1.0, true),
            ("en", 2.0, true),
            ("pl", 1.0, true),
            ("pl", 1.5, false),
            ("ja", 1.0, false),
            ("ja", 2.0, true),
        ] {
            std::thread::spawn(move || views(code, scale, icons))
                .join()
                .unwrap();
        }
    }

    /// Few pictures and a short time, however many clips there are.
    #[test]
    fn thousands_of_clips_share_a_few_pictures() {
        let dir = library();
        let o = Offscreen::new(1280, 800);
        connect(&o.ui, dir.path().into());
        o.ui.global::<App>().set_view("library".into());
        let lib = o.ui.global::<Lib>();
        lib.set_loading(false);
        lib.set_found(6_000);
        lib.set_rows(rows(6_000, 3));
        o.press_nothing();
        let began = Instant::now();
        read_now(&o.ui);
        let read = began.elapsed();
        let games = o.ui.global::<Games>();
        let names = [ROUND, BLACK, TINY, SQUARE, NONE, GREEK].map(SharedString::from);
        let began = Instant::now();
        for i in 0..6_000 {
            games.invoke_look(names[i % 6].clone(), "".into(), 18, 1);
        }
        let asked = began.elapsed();
        let frame = || {
            o.press_nothing();
            let began = Instant::now();
            for _ in 0..20 {
                o.draw();
            }
            began.elapsed() / 20
        };
        let drawn = frame();
        lib.set_rows(rows(12, 3));
        let few = frame();
        let kept = MARKS.with_borrow(|m| (m.states.len(), m.sized.len()));
        println!(
            "read {read:?}, 6000 questions {asked:?}, a frame {drawn:?}, of 12 clips {few:?}, kept {kept:?}"
        );
        assert!(kept.0 <= 7 && kept.1 <= 12, "{kept:?}");
    }
}
