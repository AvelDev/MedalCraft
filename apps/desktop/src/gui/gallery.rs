//! Every main view drawn in memory with made-up data, for people who judge the look and for
//! the comparison of two versions pixel by pixel. The pictures go where `offscreen` puts them.
use super::{
    Account, Album, App, AudioLane, CheckItem, ClipItem, ClipRow, CutItem, Detail, Edit, Fit, Form,
    Friend, Friends, GameEntry, Gif, Lib, Marks, MenuItem, Meters, Mix, MonitorItem, Notice,
    PieceItem, Question, Report, ReportFile, Share, SpaceRow, TextItem, Toast, VolumeItem, Welcome,
    demo, games,
    lang::{self, tr},
    model,
    offscreen::Offscreen,
};
use medalcraft_core::{
    config::{EventChoice, EventSettings},
    events::{AutoClip, EventGame, Link, MarkKind},
    look::{Look, Palette, Skin},
    season::Event,
};
use slint::{ComponentHandle, Image, PhysicalSize, SharedString, platform::Key};
use std::path::Path;

const GAMES: [&str; 5] = [
    "Green Valley",
    "Night Shadow",
    "Old Racer 2",
    "星の旅",
    "Tall Ships: Battle for the Bay of Long Names",
];
const PICTURES: [&str; 6] = ["rdz-20", "wie-02", "pol-20", "gt-10", "klo-20", "s9-10"];

fn picture(i: usize) -> Image {
    let name = format!("ui/demo/{}.jpg", PICTURES[i % PICTURES.len()]);
    Image::load_from_path(&Path::new(env!("CARGO_MANIFEST_DIR")).join(name)).unwrap()
}

fn clip(i: usize) -> ClipItem {
    let states = [
        ("disk", tr!("On the disk").to_owned(), -1.0),
        ("busy", tr!("Preparing {percent}%", percent = 40), 0.4),
        ("disk", tr!("On the disk").to_owned(), -1.0),
        ("error", tr!("Not uploaded").to_owned(), -1.0),
        ("smaller", tr!("Shrinking {percent}%", percent = 45), -1.0),
        ("disk", tr!("On the disk").to_owned(), -1.0),
    ];
    let (status, text, progress) = states[i % states.len()].clone();
    let screenshot = i % 6 == 2;
    ClipItem {
        id: i.to_string().into(),
        title: format!("{} {:02}", GAMES[i % GAMES.len()], i + 1).into(),
        game: GAMES[i % GAMES.len()].into(),
        when: "14:05".into(),
        duration: if screenshot { "" } else { "0:30" }.into(),
        kind: ["clip", "clip", "screenshot", "clip", "recording", "clip"][i % 6].into(),
        size: "123 MB".into(),
        // One card without a picture
        has_thumbnail: i != 5,
        thumbnail: picture(i),
        favorite: i.is_multiple_of(3),
        edited: i == 0,
        draft: i == 3,
        paired: i == 1,
        status: status.into(),
        status_text: text.into(),
        progress,
        smaller: if status == "smaller" { 0.45 } else { -1.0 },
        shrinks: status == "smaller",
        primary: tr!("Copy file").into(),
        ..ClipItem::default()
    }
}

fn rows(count: usize, columns: usize, change: impl Fn(&mut ClipItem)) -> slint::ModelRc<ClipRow> {
    let row = |r: usize| ClipRow {
        headed: r == 0,
        cells: model(
            (r * columns..count.min((r + 1) * columns))
                .map(|i| {
                    let mut c = clip(i);
                    if i == 0 {
                        c.heading = "24.12".into();
                        c.heading_game = GAMES[0].into();
                    }
                    change(&mut c);
                    c
                })
                .collect(),
        ),
    };
    model((0..count.div_ceil(columns)).map(row).collect())
}

fn entry(id: &str, text: &str, checked: bool, danger: bool) -> MenuItem {
    MenuItem {
        id: id.into(),
        text: text.into(),
        checked,
        danger,
        hidden: false,
    }
}

fn strings(list: &[&str]) -> slint::ModelRc<SharedString> {
    model(list.iter().map(|t| SharedString::from(*t)).collect())
}

/// The look from the settings file in `MEDALCRAFT_GALLERY_LOOK`, or the usual one.
fn look() -> Look {
    let file = std::env::var_os("MEDALCRAFT_GALLERY_LOOK");
    let mut look = file.map_or_else(Look::default, |f| {
        let settings = medalcraft_engine::config::load(Path::new(&f)).expect("settings");
        assert!(
            settings.look.faults.is_empty(),
            "{:?}",
            settings.look.faults
        );
        settings.look
    });
    let palette = Palette::Ocean;
    let ocean = Skin {
        palette,
        ..Skin::default()
    };
    look.keep("Night shift", ocean);
    let skin = look.skin.clone();
    look.keep("Mój ulubiony", skin);
    look
}

/// Draws a view when it is one of the wanted ones.
pub struct Gallery<'a> {
    pub o: &'a Offscreen,
    /// Before the name of a picture
    pub prefix: String,
    /// Beginnings of names; empty = everything
    pub only: Vec<String>,
}

impl Gallery<'_> {
    fn wants(&self, name: &str) -> bool {
        self.only.is_empty() || self.only.iter().any(|o| name.starts_with(o.as_str()))
    }

    fn show(&self, name: &str) {
        if self.wants(name) {
            self.o.press_nothing();
            games::read_now(&self.o.ui);
            self.o.press_nothing();
            self.o.picture(&format!("{}{name}", self.prefix));
        }
    }

    fn size(&self, height: u32) {
        let window = self.o.ui.window();
        let scale = window.scale_factor();
        let pixels = |v: f32| (v * scale) as u32;
        window.set_size(PhysicalSize::new(
            pixels(self.o.width as f32),
            pixels(height as f32),
        ));
    }

    /// What is on the screen in every view.
    fn shell(&self) {
        let ui = &self.o.ui;
        games::connect(ui, "no such folder".into());
        let app = ui.global::<App>();
        app.set_version("0.1.0".into());
        app.set_can_back(true);
        app.set_capturing(true);
        app.set_state_kind("rec".into());
        app.set_state_text(tr!("Recording: {game}", game = GAMES[0]).into());
        app.set_game(GAMES[0].into());
        app.set_game_why(tr!("Added by you").into());
        app.set_hotkey("F8".into());
        app.set_save_key("F8".into());
        app.set_buffer_fraction(0.7);
        app.set_buffer_text("1:24 / 2:00, 210 MB".into());
        app.set_pipeline("1920×1080, 60 fps, H.264".into());
        app.set_unread(3);
        app.set_save_lengths(model(vec![
            entry("15", "15 s", false, false),
            entry("60", "1 min", true, false),
        ]));
        app.set_engine_ready(true);
        app.set_screens(model(vec![
            entry(
                "a",
                &tr!("Record the screen: {monitor}", monitor = "DELL U2720Q"),
                false,
                false,
            ),
            entry(
                "b",
                &tr!("Record the screen: {monitor}", monitor = "LG ULTRAWIDE"),
                false,
                false,
            ),
            entry(
                "c",
                &tr!(
                    "Record a part of the screen: {monitor}",
                    monitor = "DELL U2720Q"
                ),
                false,
                false,
            ),
            entry(
                "d",
                &tr!(
                    "Record a part of the screen: {monitor}",
                    monitor = "LG ULTRAWIDE"
                ),
                false,
                false,
            ),
            entry(
                "e",
                &tr!("Record the same part again: {size}", size = "1280×720"),
                false,
                false,
            ),
        ]));
        ui.global::<crate::gui::Player>()
            .on_clock(|s| super::text::clock(s).into());
        ui.on_key(|_, _, _| false);
    }

    fn library(&self) {
        let ui = &self.o.ui;
        let (app, lib) = (ui.global::<App>(), ui.global::<Lib>());
        lib.set_recent(model((0..5).map(clip).collect()));
        app.set_view("home".into());
        self.show("home");
        lib.set_recent(model(vec![]));
        self.show("home-empty");
        lib.set_recent(model((0..5).map(clip).collect()));

        app.set_view("library".into());
        self.show("library-loading");
        lib.set_loading(false);
        lib.set_empty(true);
        self.show("library-empty");
        lib.set_unavailable(true);
        self.show("library-unavailable");
        lib.set_unavailable(false);
        lib.set_empty(false);
        lib.set_found(6);
        lib.set_found_text(super::text::clips_label(6).into());
        lib.set_count_all(24);
        lib.set_count_recordings(2);
        lib.set_count_favorites(5);
        lib.set_count_trash(1);
        lib.set_total_size("3,4 GB".into());
        lib.set_albums(model(vec![Album {
            name: "Best".into(),
            count: 4,
        }]));
        lib.set_games(model(vec![
            entry("", tr!("All games"), true, false),
            entry(GAMES[0], GAMES[0], false, false),
            entry(GAMES[4], GAMES[4], false, false),
        ]));
        lib.set_rows(rows(6, 3, |_| {}));
        self.show("library");
        app.set_recording(true);
        app.set_recording_time("1:02:45".into());
        self.show("library-recording");
        app.set_recording_screen(true);
        app.set_game("".into());
        app.set_state_text(tr!("Recording the screen").into());
        self.show("screen-recording");
        app.set_recording_screen(false);
        app.set_recording(false);
        self.screens();
        app.set_game(GAMES[0].into());
        app.set_state_text(tr!("Recording: {game}", game = GAMES[0]).into());
        if self.wants("library-focus") {
            for _ in 0..12 {
                self.o.press(Key::Tab);
            }
            self.show("library-focus");
            ui.invoke_take_focus();
        }
        lib.set_selected(2);
        lib.set_selected_text(super::text::clips_label(2).into());
        lib.set_rows(rows(6, 3, |c| c.selected = c.id == "0" || c.id == "3"));
        self.show("library-selected");
        lib.set_as_list(true);
        lib.set_rows(rows(6, 1, |c| c.selected = c.id == "0" || c.id == "3"));
        self.show("library-list");
        lib.set_selected(0);
        lib.set_as_list(false);
        lib.set_section("trash".into());
        lib.set_trash_note(tr!("Deleted clips go here.").into());
        lib.set_rows(rows(6, 3, |c| c.trashed = true));
        self.show("library-trash");
        lib.set_section("all".into());
        lib.set_rows(rows(6, 3, |_| {}));

        let toast = |id, kind: &str, text: &str, clip: &str| Toast {
            id,
            kind: kind.into(),
            text: text.into(),
            clip: clip.into(),
            primary: tr!("Copy file").into(),
            report: kind == "error",
            retry: kind == "error",
            ..Toast::default()
        };
        app.set_toasts(model(vec![
            toast(1, "ok", &tr!("Clip saved: {title}", title = GAMES[1]), "1"),
            toast(2, "error", tr!("Not copied: the file is damaged."), ""),
        ]));
        app.set_questions(model(vec![Question {
            file: "racer.exe".into(),
            name: GAMES[2].into(),
        }]));
        self.show("toasts");
        app.set_toasts(model(vec![]));
        app.set_questions(model(vec![]));
        if self.wants("menu") {
            app.set_notices(model(vec![
                Notice {
                    text: tr!("Clip saved: {title}", title = GAMES[1]).into(),
                    when: "14:05".into(),
                    kind: "ok".into(),
                    clip: "1".into(),
                },
                Notice {
                    text: tr!("Not copied: the file is damaged.").into(),
                    when: "14:02".into(),
                    kind: "error".into(),
                    clip: "".into(),
                },
            ]));
            self.o.click(self.o.width as f32 - 34.0, 28.0);
            self.show("menu-notices");
            self.o.press(Key::Escape);
            self.o.click(200.0, 28.0);
            self.show("menu-recorder");
            self.o.press(Key::Escape);
            self.o.click(420.0, 92.0);
            self.show("menu-games");
            self.o.press(Key::Escape);
        }
    }

    /// The menu next to the button of the long recording, found with the keyboard.
    fn screens(&self) {
        if !self.wants("screen-menu") {
            return;
        }
        let app = self.o.ui.global::<App>();
        let opened = std::rc::Rc::new(std::cell::Cell::new(false));
        let to = std::rc::Rc::clone(&opened);
        app.on_look_at_screens(move || to.set(true));
        app.on_save_clip(|| {});
        for _ in 0..40 {
            self.o.press(Key::Tab);
            self.o.press(Key::Space);
            if opened.get() {
                break;
            }
            self.o.press(Key::Escape);
        }
        assert!(opened.get(), "the menu was not found");
        self.show("screen-menu");
        self.o.press(Key::Escape);
        self.o.ui.invoke_take_focus();
    }

    fn lanes(&self) {
        let ui = &self.o.ui;
        let lane = |name: &str, kind, volume, quiet| AudioLane {
            name: name.into(),
            kind,
            volume,
            quiet,
            muted: quiet,
            waves: model(vec![wave()]),
            ..AudioLane::default()
        };
        let mix = ui.global::<Mix>();
        let names = [tr!("Game"), tr!("Voice chat"), tr!("Microphone")];
        mix.set_names(strings(&names));
        mix.set_tracks(3);
        mix.set_lanes(model(vec![
            lane(names[0], 0, 100.0, false),
            lane(names[1], 1, 60.0, false),
            lane(names[2], 2, 100.0, true),
        ]));
    }

    fn player(&self) {
        let ui = &self.o.ui;
        let app = ui.global::<App>();
        let player = ui.global::<crate::gui::Player>();
        player.set_clip(ClipItem {
            paired: true,
            progress: -1.0,
            ..clip(0)
        });
        app.set_can_share(true);
        player.set_details(model(
            [
                (tr!("Length"), "0:30"),
                (tr!("Picture"), "1920×1080"),
                (tr!("Codec"), "H264"),
                (tr!("Size"), "123 MB"),
            ]
            .map(|(label, value)| Detail {
                label: label.into(),
                value: value.into(),
            })
            .to_vec(),
        ));
        player.set_duration(30.0);
        player.set_position(12.0);
        app.set_view("clip".into());
        self.show("player-empty");
        player.set_error(tr!("The file is damaged or missing.").into());
        self.show("player-error");
        player.set_error("".into());
        player.set_frame(picture(3));
        player.set_has_frame(true);
        self.lanes();
        let marks = ui.global::<Marks>();
        let kinds = [
            MarkKind::Hand,
            MarkKind::Kill,
            MarkKind::Kill,
            MarkKind::Death,
            MarkKind::Match,
            MarkKind::Goal,
        ];
        marks.set_looks(model(kinds.map(|k| super::marks::look(k).into()).to_vec()));
        marks.set_names(model(
            kinds.map(|k| super::events::mark_name(k).into()).to_vec(),
        ));
        marks.set_at(model(vec![6.0, 9.0, 10.5, 14.0, 18.0, 21.0]));
        self.show("player");
        app.set_fullscreen(true);
        self.show("player-full");
        app.set_fullscreen(false);
    }

    fn editor(&self) {
        let ui = &self.o.ui;
        let (app, edit) = (ui.global::<App>(), ui.global::<Edit>());
        app.set_view("editor".into());
        self.show("editor-picker");
        edit.set_open(true);
        edit.set_title(GAMES[0].into());
        edit.set_duration(30.0);
        edit.set_start(4.0);
        edit.set_end(25.0);
        edit.set_dirty(true);
        edit.set_can_undo(true);
        edit.set_strip(picture(3));
        edit.set_summary("0:21".into());
        edit.set_share_text(tr!("Copy file").into());
        edit.set_texts(model(vec![TextItem {
            text: "GG".into(),
            x: 50.0,
            y: 80.0,
            size: 9.0,
            color: slint::Color::from_rgb_u8(255, 255, 255),
            style: 0,
            start: 6.0,
            end: 12.0,
        }]));
        edit.set_parts(model(vec![VolumeItem {
            lane: 0,
            member: -1,
            start: 8.0,
            end: 14.0,
            volume: 30.0,
        }]));
        for tool in ["trim", "crop", "text", "sound", "filter"] {
            edit.set_tool(tool.into());
            edit.set_ratio(i32::from(tool == "crop") * 2);
            edit.set_selected(if tool == "text" { 0 } else { -1 });
            self.show(&format!("editor-{tool}"));
        }
        edit.set_tool("crop".into());
        edit.set_ratio(6);
        edit.set_crop_w(60.0);
        edit.set_crop_h(70.0);
        edit.set_pan_y(30.0);
        self.show("editor-crop-free");
        edit.set_ratio(0);
        edit.set_tool("trim".into());
        edit.set_cuts(model(vec![CutItem {
            start: 10.0,
            end: 16.0,
        }]));
        let piece = |start, end, removed| PieceItem {
            start,
            end,
            removed,
        };
        edit.set_pieces(model(vec![
            piece(4.0, 10.0, false),
            piece(10.0, 16.0, true),
            piece(16.0, 20.0, false),
            piece(20.0, 25.0, false),
        ]));
        edit.set_piece(18.0);
        edit.set_piece_state(1);
        self.show("editor-cuts");
        edit.set_piece(13.0);
        edit.set_piece_state(2);
        self.show("editor-cut-chosen");
        if self.wants("dialog-new-clip") {
            edit.set_sizes(strings(&[tr!("As in the clip"), "1080p", "720p", "480p"]));
            edit.set_rates(strings(&[tr!("As in the clip"), "30 fps"]));
            app.set_dialog("copy-sound".into());
            self.show("dialog-new-clip");
            app.set_dialog("".into());
            self.o.press_nothing();
        }
        edit.set_overwrites(true);
        self.show("editor-overwrite");
        edit.set_overwrites(false);
        edit.set_open(false);
        let player = ui.global::<crate::gui::Player>();
        player.set_overwriting(true);
        let clip = player.get_clip();
        player.set_clip(ClipItem {
            progress: 0.42,
            ..clip.clone()
        });
        self.show("editor-working");
        app.set_view("clip".into());
        player.set_has_frame(false);
        self.show("player-working");
        player.set_has_frame(true);
        player.set_clip(clip);
        player.set_overwriting(false);
    }

    fn settings(&self) {
        let ui = &self.o.ui;
        let (app, form) = (ui.global::<App>(), ui.global::<Form>());
        app.set_view("settings".into());
        form.set_encoders(strings(&[tr!("Automatic"), "NVIDIA NVENC"]));
        form.set_displays(strings(&["DISPLAY1 (2560×1440)"]));
        super::length::show(ui, 90, 120);
        form.set_kept_model(strings(&["30 s", "1 min", "2 min"]));
        form.set_limits(strings(&["10 GB", "100 GB"]));
        form.set_trash_days_model(strings(&["7", "30"]));
        form.set_languages(model(lang::NAMES.map(Into::into).to_vec()));
        form.set_overlay_ready(true);
        form.set_overlay(true);
        form.set_autostart_ready(true);
        form.set_av1_missing(true);
        form.set_av1_note(super::settings::av1_note(&[]).into());
        form.set_probe("H.264 NVENC: OK\nHEVC NVENC: OK".into());
        form.set_config_path("C:\\MedalCraft\\config.toml".into());
        form.set_clip_dir("D:\\Clips\\MedalCraft".into());
        let games = |list: &[(&str, &str)]| {
            let entry = |(name, file): &(&str, &str)| GameEntry {
                name: (*name).into(),
                file: (*file).into(),
            };
            model(list.iter().map(entry).collect())
        };
        form.set_unsure_games(games(&[(GAMES[4], "ships.exe")]));
        form.set_added_games(games(&[(GAMES[0], "valley.exe"), (GAMES[2], "racer.exe")]));
        form.set_ignored_games(games(&[("editor.exe", "editor.exe")]));
        form.set_voice_programs(strings(&["Discord.exe"]));
        let mut events = EventSettings::default();
        for (game, clips) in [
            (EventGame::Cs2, vec![AutoClip::Ace, AutoClip::FourKills]),
            (EventGame::Dota2, vec![]),
            (EventGame::Osu, vec![]),
        ] {
            *events.of_mut(game) = EventChoice {
                enabled: true,
                clips,
            };
        }
        let links = [
            (EventGame::Cs2, Link::Heard),
            (EventGame::Dota2, Link::NotFound),
        ];
        super::events::show(ui, &events, &links.into());
        let share = |name: &str, part| Share {
            name: name.into(),
            size: "12 GB".into(),
            part,
        };
        form.set_shares(model(vec![
            share(tr!("Clips"), 0.3),
            share(tr!("Long recordings"), 0.2),
            share(tr!("Screenshots"), 0.05),
            share(tr!("Trash"), 0.1),
            share(tr!("Work files"), 0.05),
        ]));
        form.set_disk_text(tr!("The clip folder takes {size}.", size = "37 GB").into());
        form.set_largest(model(vec![SpaceRow {
            name: "Clip 1".into(),
            game: GAMES[0].into(),
            detail: GAMES[0].into(),
            size: "1,2 GB".into(),
            ..SpaceRow::default()
        }]));
        form.set_second_source(1);
        form.set_second_used(true);
        form.set_second_monitors(model(vec![
            MonitorItem {
                id: "1".into(),
                name: "DISPLAY1".into(),
                detail: "2560×1440".into(),
                picture: picture(1),
                has_picture: true,
                selected: true,
                connected: true,
            },
            MonitorItem {
                id: "2".into(),
                name: "DISPLAY2".into(),
                detail: "1920×1080".into(),
                connected: false,
                ..MonitorItem::default()
            },
        ]));
        super::look::show_page(ui, &look(), false);
        let page = ui.global::<super::Look>();
        page.on_code(|c| format!("#{:06X}", c.as_argb_encoded() & 0xff_ffff).into());
        page.set_families(strings(&[
            "Arial",
            "Bahnschrift",
            "Calibri",
            "Cambria",
            "Consolas",
        ]));
        form.set_section("look".into());
        self.show("settings-look-top");
        self.size(2100);
        self.show("settings-look");
        page.set_advanced(true);
        page.set_font(4);
        page.set_contrast("2.3".into());
        self.size(3300);
        self.show("settings-look-advanced");
        self.size(1500);
        for section in [
            "record", "second", "games", "audio", "keys", "storage", "app", "probe", "help",
        ] {
            form.set_section(section.into());
            if section == "keys" {
                super::hotkeys::show(ui, &super::hotkeys::many());
            }
            form.set_dirty(section == "record");
            form.set_error(if section == "keys" {
                tr!(
                    "The shortcut {hotkey} is set for two actions.",
                    hotkey = "F8"
                )
                .into()
            } else {
                SharedString::default()
            });
            self.show(&format!("settings-{section}"));
        }
        form.set_section("record".into());
        form.set_target(2);
        form.set_part_display(0);
        self.show("settings-part-missing");
        form.set_part("1280×720 pixels, 320 from the left and 180 from the top".into());
        self.show("settings-part");
        form.set_target(0);
        form.set_rates(strings(&["30", "60", "90", "120", "144", "240", "360"]));
        form.set_rate(1);
        form.set_rate_note(
            "This encoder makes up to 410 pictures in a second at this size.".into(),
        );
        form.set_blend_ready(true);
        form.set_hz(165);
        form.set_blend(1);
        form.set_blend_load("It takes about 2% of the processor.".into());
        form.set_hdr_ready(true);
        form.set_codec(1);
        self.show("settings-smooth-hdr");
        form.set_section("audio".into());
        form.set_microphone(1);
        form.set_mix(true);
        let meters = ui.global::<Meters>();
        meters.set_game(0.7);
        meters.set_microphone(0.3);
        self.show("settings-audio-limiter");
        form.set_target(0);
        form.set_section("help".into());
        let report = ui.global::<Report>();
        report.set_state("ready".into());
        report.set_files(model(vec![ReportFile {
            name: "system.txt".into(),
            about: tr!("Diagnostics").into(),
            size: "2 KB".into(),
        }]));
        report.set_shown("system.txt".into());
        report.set_lines(strings(&["Windows 11", "", "GPU: test"]));
        self.show("settings-help-preview");
        report.set_shown("".into());
        report.set_file("MedalCraft-report-2026-12-24-1530.zip".into());
        self.show("settings-help-saved");
        report.set_file("".into());
        form.set_more(true);
        super::length::show(ui, 600, 0);
        form.set_section("record".into());
        self.show("settings-record-more");
        self.size(800);
        if self.wants("menu-select") {
            form.set_section("app".into());
            self.o.press_nothing();
            self.o.click(self.o.width as f32 - 180.0, 220.0);
            self.show("menu-select");
            self.o.press(Key::Escape);
        }
    }

    fn news(&self) {
        let ui = &self.o.ui;
        let news = ui.global::<crate::gui::News>();
        news.set_unread(true);
        self.show("news-mark");
        news.set_unread(false);
        super::news::show_next(ui);
        ui.global::<App>().set_view("news".into());
        self.show("news");
        for i in 0..slint::Model::row_count(&news.get_releases()) {
            let mut release = slint::Model::row_data(&news.get_releases(), i).unwrap();
            release.open = true;
            slint::Model::set_row_data(&news.get_releases(), i, release);
        }
        self.size(2100);
        self.show("news-all");
        self.size(800);
    }

    fn community(&self) {
        let ui = &self.o.ui;
        let app = ui.global::<App>();
        app.set_online(true);
        app.set_community(true);
        let community = demo::Community::new(ui);
        app.set_view("home".into());
        self.show("community-home");
        app.set_view("profile".into());
        self.show("community-profile");
        let title = ui.global::<crate::gui::Demo>().get_feed();
        if let Some(post) = slint::Model::row_data(&title, 0) {
            community.open(ui, &post.title);
        }
        app.set_view("post".into());
        self.show("community-post");
        let friends = ui.global::<Friends>();
        app.set_view("friends".into());
        friends.set_state("off".into());
        self.show("community-friends-off");
        friends.set_state("ready".into());
        friends.set_count_all(2);
        let person = |nick: &str, state: &str, online| Friend {
            id: nick.into(),
            nick: nick.into(),
            initial: nick[..1].to_uppercase().into(),
            state: state.into(),
            online,
            note: tr!("Online").into(),
        };
        friends.set_people(model(vec![
            person("green", "friend", true),
            person("night", "received", false),
        ]));
        self.show("community-friends");
        let account = ui.global::<Account>();
        account.set_state("active".into());
        account.set_initial("Z".into());
        account.set_nick("green".into());
        ui.global::<Form>().set_section("account".into());
        app.set_view("settings".into());
        self.size(1200);
        self.show("community-account");
        self.size(800);
        app.set_community(false);
        app.set_online(false);
    }

    fn welcome(&self) {
        let ui = &self.o.ui;
        let (app, welcome) = (ui.global::<App>(), ui.global::<Welcome>());
        app.set_view("welcome".into());
        welcome.set_can_back(true);
        welcome.set_progress("2 / 5".into());
        welcome.set_encoder("found".into());
        welcome.set_encoder_name("NVIDIA NVENC".into());
        welcome.set_test("recording".into());
        welcome.set_recorded(0.6);
        for step in [
            "ffmpeg",
            "folder",
            "hotkey",
            "microphone",
            "encoder",
            "test",
        ] {
            welcome.set_step(step.into());
            self.show(&format!("welcome-{step}"));
        }
        app.set_view("library".into());
    }

    fn dialogs(&self) {
        let ui = &self.o.ui;
        let app = ui.global::<App>();
        app.set_view("library".into());
        app.set_dialog_subject(
            tr!(
                "“{title}” will be deleted from the disk. This cannot be undone.",
                title = GAMES[1]
            )
            .into(),
        );
        app.set_dialog_albums(model(vec![
            CheckItem {
                name: "Best".into(),
                on: true,
            },
            CheckItem {
                name: "To cut out".into(),
                on: false,
            },
        ]));
        ui.global::<Fit>().set_can_remember(true);
        ui.global::<Fit>().set_limit(2);
        ui.global::<Gif>().set_note("0:03 – 0:08".into());
        ui.global::<super::Look>()
            .set_proposal(super::look::event_name(Event::Winter).into());
        self.show("season-offer");
        ui.global::<super::Look>().set_proposal("".into());
        for dialog in [
            "rename",
            "delete-skin",
            "albums",
            "purge",
            "tray",
            "fit",
            "gif",
        ] {
            if self.wants(&format!("dialog-{dialog}")) {
                app.set_dialog_text(GAMES[0].into());
                app.set_dialog(dialog.into());
                self.show(&format!("dialog-{dialog}"));
                app.set_dialog("".into());
                self.o.press_nothing();
            }
        }
        if self.wants("dialog-overwrite") {
            let text = [
                tr!("The edited version takes the place of this clip."),
                tr!(
                    "The old version goes to the trash. You can restore it until you empty the trash."
                ),
            ];
            app.set_dialog_subject(text.join(" ").into());
            app.set_dialog("overwrite".into());
            self.show("dialog-overwrite");
            app.set_dialog("".into());
            self.o.press_nothing();
        }
    }

    pub fn draw(&self) {
        self.shell();
        super::layers::tests::fill(&self.o.ui);
        self.library();
        self.player();
        self.editor();
        self.settings();
        self.news();
        self.welcome();
        self.dialogs();
        self.community();
    }
}

fn wave() -> Image {
    let mut pixels = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(600, 42);
    for (i, p) in pixels.make_mut_slice().iter_mut().enumerate() {
        let (x, y) = (i % 600, i / 600);
        let high = 4 + (x * 37 % 17);
        if y.abs_diff(21) <= high {
            *p = slint::Rgba8Pixel::new(140, 140, 160, 255);
        }
    }
    Image::from_rgba8(pixels)
}

/// `MEDALCRAFT_GALLERY_LOOK` = a settings file with a look.
/// `MEDALCRAFT_GALLERY_SMALL` = the smallest window.
/// `MEDALCRAFT_GALLERY` = languages, then beginnings of the names: `pl,de library player`.
#[test]
fn every_view_can_be_drawn() {
    let wish = std::env::var("MEDALCRAFT_GALLERY").unwrap_or_default();
    let mut words = wish.split_whitespace();
    let codes: Vec<String> = words
        .next()
        .unwrap_or("en")
        .split(',')
        .map(Into::into)
        .collect();
    let only: Vec<String> = words.map(Into::into).collect();
    for code in codes {
        let only = only.clone();
        std::thread::spawn(move || {
            let small = std::env::var_os("MEDALCRAFT_GALLERY_SMALL").is_some();
            let (width, height) = if small { (960, 620) } else { (1280, 800) };
            let o = Offscreen::new(width, height);
            lang::use_language(&code);
            lang::show();
            super::look::dress(&o.ui, &look());
            let prefix = format!("{code}-");
            Gallery {
                o: &o,
                prefix,
                only,
            }
            .draw();
        })
        .join()
        .unwrap();
    }
}
