//! The rows of the shortcuts in the settings. The rows themselves are what is being edited, so
//! the window changes them and everything here only reads them, adds and removes.
use super::{Form, Gui, HotkeyRow, model};
use crate::form::Hotkey as Edited;
use medalcraft_core::{
    config::HotkeyEntry,
    hotkey::{Hotkey, HotkeyAction},
};
use medalcraft_engine::EngineStatus;
use slint::{ComponentHandle, Model, ModelRc, SharedString};

/// Names of the actions in the window.
const NAMES: [(HotkeyAction, &str); 8] = [
    (HotkeyAction::SaveClip, "clip"),
    (HotkeyAction::ToggleRecording, "recording"),
    (HotkeyAction::AddMark, "mark"),
    (HotkeyAction::TakeScreenshot, "screenshot"),
    (HotkeyAction::SaveGame, "game"),
    (HotkeyAction::SaveSecond, "second"),
    (HotkeyAction::ToggleLive, "live"),
    (HotkeyAction::Overlay, "overlay"),
];

fn name(action: HotkeyAction) -> &'static str {
    let found = NAMES.iter().find(|(a, _)| *a == action);
    found.map_or("", |(_, name)| name)
}

fn row(h: &Edited) -> HotkeyRow {
    HotkeyRow {
        action: name(h.entry.action).into(),
        keys: h.entry.keys.as_str().into(),
        hold: h.entry.hold,
        seconds: h.entry.seconds.map_or(0, |s| s.try_into().unwrap_or(0)),
        added: h.added,
        ..HotkeyRow::default()
    }
}

fn edited(row: &HotkeyRow) -> Option<Edited> {
    let (action, _) = NAMES.iter().find(|(_, name)| row.action == *name)?;
    Some(Edited {
        entry: HotkeyEntry {
            action: *action,
            keys: row.keys.trim().into(),
            hold: row.hold,
            seconds: u32::try_from(row.seconds).ok().filter(|s| *s > 0),
        },
        added: row.added,
    })
}

/// Marks the rows that want the same keys in the same way.
fn mark_conflicts(rows: &mut [HotkeyRow]) {
    let wanted: Vec<_> = rows
        .iter()
        .map(|r| Some((Hotkey::parse(&r.keys).ok()?, r.hold)))
        .collect();
    for (row, keys) in rows.iter_mut().zip(&wanted) {
        row.conflict = keys.is_some() && wanted.iter().filter(|w| *w == keys).count() > 1;
    }
}

/// The keys that the desktop gave to each row. Two rows alike get them in their order.
fn show_assigned(rows: &mut [HotkeyRow], s: &EngineStatus) {
    let mut keys = s.keys.clone();
    for row in rows {
        let seconds = u32::try_from(row.seconds).ok().filter(|s| *s > 0);
        let found = keys.iter().position(|k| {
            row.action == name(k.shortcut.action)
                && (k.held, k.shortcut.seconds) == (row.hold, seconds)
        });
        row.assigned = found.map_or_else(SharedString::new, |i| keys.remove(i).keys.into());
    }
}

/// Changes only the rows that differ, because a new list would close what is open in them.
fn update(rows: &ModelRc<HotkeyRow>, change: impl FnOnce(&mut [HotkeyRow])) {
    let mut now: Vec<HotkeyRow> = rows.iter().collect();
    change(&mut now);
    for (i, row) in now.into_iter().enumerate() {
        if rows.row_data(i).as_ref() != Some(&row) {
            rows.set_row_data(i, row);
        }
    }
}

impl Gui {
    pub(super) fn show_hotkeys(&self, hotkeys: &[Edited]) {
        let f = self.ui.global::<Form>();
        let mut rows: Vec<HotkeyRow> = hotkeys.iter().map(row).collect();
        for (row, h) in rows.iter_mut().zip(hotkeys) {
            row.command = self.command_of(h.entry.action).into();
        }
        mark_conflicts(&mut rows);
        show_assigned(&mut rows, &self.status);
        f.set_hotkeys(model(rows));
    }

    pub(super) fn read_hotkeys(&self) -> Vec<Edited> {
        let rows = self.ui.global::<Form>().get_hotkeys();
        rows.iter().filter_map(|r| edited(&r)).collect()
    }

    pub(super) fn follow_assigned(&self, s: &EngineStatus) {
        let rows = self.ui.global::<Form>().get_hotkeys();
        update(&rows, |rows| show_assigned(rows, s));
    }

    pub(super) fn follow_conflicts(&self) {
        update(&self.ui.global::<Form>().get_hotkeys(), mark_conflicts);
    }

    /// A row of the same action below the last one.
    pub(super) fn add_hotkey(&self, action: &str) {
        let f = self.ui.global::<Form>();
        let mut rows: Vec<HotkeyRow> = f.get_hotkeys().iter().collect();
        let last = rows.iter().rposition(|r| r.action == action);
        rows.insert(
            last.map_or(rows.len(), |i| i + 1),
            HotkeyRow {
                action: action.into(),
                seconds: if action == "clip" {
                    f.get_clip_length()
                } else {
                    0
                },
                added: true,
                ..HotkeyRow::default()
            },
        );
        f.set_hotkeys(model(rows));
        self.form_changed();
    }

    pub(super) fn remove_hotkey(&self, at: i32) {
        let f = self.ui.global::<Form>();
        let rows = f.get_hotkeys();
        let left = rows
            .iter()
            .enumerate()
            .filter(|(i, r)| !r.added || usize::try_from(at) != Ok(*i));
        f.set_hotkeys(model(left.map(|(_, r)| r).collect()));
        self.form_changed();
    }
}

/// Several for one action, for pictures.
#[cfg(test)]
pub(super) fn many() -> medalcraft_core::config::Settings {
    let mut s = medalcraft_core::config::Settings::default();
    let more = |action, keys: &str, hold, seconds| HotkeyEntry {
        action,
        keys: keys.into(),
        hold,
        seconds,
    };
    s.hotkeys.overlay = "Alt+F10".into();
    s.hotkeys.more = vec![
        more(HotkeyAction::SaveClip, "F8", true, Some(120)),
        more(HotkeyAction::SaveClip, "Ctrl+Shift+F9", false, Some(95)),
        more(HotkeyAction::TakeScreenshot, "", false, None),
    ];
    s
}

/// The rows as they are in these settings, for pictures.
#[cfg(test)]
pub(super) fn show(ui: &super::MainWindow, s: &medalcraft_core::config::Settings) {
    let form = crate::form::from_settings(s, &[], 1);
    let mut rows: Vec<HotkeyRow> = form.hotkeys.iter().map(row).collect();
    for row in &mut rows {
        row.command = "medalcraft-desktop save-clip".into();
    }
    mark_conflicts(&mut rows);
    ui.global::<Form>().set_hotkeys(model(rows));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        form,
        gui::{App, T, lang, length, look, offscreen::Offscreen},
    };
    use medalcraft_core::{
        config::Settings,
        hotkey::Shortcut,
        look::{Mode, Skin},
    };
    use medalcraft_engine::WorkingKey;
    use slint::platform::Key;
    use std::{cell::RefCell, rc::Rc};

    #[test]
    fn rows_are_what_the_settings_have() {
        let s = many();
        let of = form::from_settings(&s, &[], 1);
        let rows: Vec<HotkeyRow> = of.hotkeys.iter().map(row).collect();
        let back: Vec<Edited> = rows.iter().filter_map(edited).collect();
        assert_eq!(back, of.hotkeys);
        assert_eq!(HotkeyAction::ALL.map(name).map(str::is_empty), [false; 8]);
    }

    #[test]
    fn rows_with_the_same_keys_are_marked_until_one_changes() {
        let of = form::from_settings(&many(), &[], 1);
        let mut rows: Vec<HotkeyRow> = of.hotkeys.iter().map(row).collect();
        mark_conflicts(&mut rows);
        assert!(rows.iter().all(|r| !r.conflict), "tapped and held F8");
        rows[1].hold = false;
        rows[2].keys = "f8".into();
        mark_conflicts(&mut rows);
        let marked: Vec<bool> = rows.iter().map(|r| r.conflict).collect();
        assert_eq!(marked[..4], [true, true, true, false]);
        rows[0].keys = "F7".into();
        rows[1].hold = true;
        mark_conflicts(&mut rows);
        assert!(rows.iter().all(|r| !r.conflict));
    }

    #[test]
    fn keys_of_the_desktop_go_to_their_rows() {
        let of = form::from_settings(&many(), &[], 1);
        let mut rows: Vec<HotkeyRow> = of.hotkeys.iter().map(row).collect();
        let key = |keys: &str, held, seconds| WorkingKey {
            keys: keys.into(),
            shortcut: Shortcut {
                action: HotkeyAction::SaveClip,
                seconds,
            },
            held,
        };
        let status = EngineStatus {
            keys: vec![key("Meta+2", true, Some(120)), key("Meta+1", false, None)],
            ..EngineStatus::default()
        };
        show_assigned(&mut rows, &status);
        let shown: Vec<&str> = rows.iter().map(|r| r.assigned.as_str()).collect();
        assert_eq!(shown[..4], ["Meta+1", "Meta+2", "", ""]);
    }

    fn page(o: &Offscreen, s: &Settings) {
        length::show(&o.ui, s.clips.clip_seconds, 120);
        show(&o.ui, s);
        o.ui.global::<Form>().set_section("keys".into());
        o.ui.global::<App>().set_view("settings".into());
        o.press_nothing();
    }

    #[test]
    fn the_page_looks_right() {
        for (code, light) in [("en", false), ("en", true), ("pl", false)] {
            let draw = move || {
                let o = Offscreen::new(1100, 760);
                lang::use_language(code);
                lang::show();
                let mode = if light { Mode::Light } else { Mode::Dark };
                let skin = Skin {
                    mode,
                    ..Skin::default()
                };
                look::paint(&o.ui.global::<T>(), &skin, false);
                let name = |what: &str| {
                    let tone = if light { "light" } else { "dark" };
                    format!("hotkeys-{what}-{code}-{tone}")
                };
                let mut s = many();
                page(&o, &s);
                o.picture(&name("page"));
                let f = o.ui.global::<Form>();
                f.set_second_used(true);
                s.hotkeys.more[1].keys = "Shift+F8".into();
                show(&o.ui, &s);
                o.picture(&name("conflict"));
                // The menus open to the left of the edge and below the header.
                o.click(980.0, 148.0);
                o.picture(&name("add"));
                o.press(Key::Escape);
                show(&o.ui, &Settings::default());
                for by in ["desktop", "nobody"] {
                    f.set_keys_by(by.into());
                    o.press_nothing();
                    o.picture(&name(by));
                }
            };
            std::thread::spawn(draw).join().unwrap();
        }
    }

    #[test]
    fn a_narrow_window_and_big_letters_have_room() {
        for (name, width, text_size) in [("narrow", 960, 100), ("big", 1100, 150)] {
            let draw = move || {
                let o = Offscreen::new(width, 760);
                lang::use_language("pl");
                lang::show();
                let skin = Skin {
                    text_size,
                    ..Skin::default()
                };
                look::paint(&o.ui.global::<T>(), &skin, false);
                page(&o, &many());
                o.picture(&format!("hotkeys-{name}"));
            };
            std::thread::spawn(draw).join().unwrap();
        }
    }

    /// The whole row works without a mouse, and the length can be written by hand.
    #[test]
    fn a_row_is_changed_with_the_keyboard() {
        let o = Offscreen::new(1100, 760);
        let mut s = Settings::default();
        s.hotkeys.more = vec![HotkeyEntry {
            action: HotkeyAction::SaveClip,
            keys: String::new(),
            hold: false,
            seconds: Some(120),
        }];
        page(&o, &s);
        let f = o.ui.global::<Form>();
        f.on_chord(|key, _, _, _, _| if key == "k" { "Ctrl+K" } else { "" }.into());
        let removed = Rc::new(RefCell::new(None));
        let to = Rc::clone(&removed);
        f.on_remove_hotkey(move |i| *to.borrow_mut() = Some(i));
        // To the box with the keys of the second row, which is the only one without any.
        let row = || f.get_hotkeys().row_data(1).unwrap();
        for _ in 0..60 {
            o.press(Key::Return);
            o.press("k");
            if row().keys == "Ctrl+K" {
                break;
            }
            o.press(Key::Escape);
            o.press(Key::Tab);
        }
        assert_eq!(row().keys, "Ctrl+K");
        // The length: "Custom…" is the last entry.
        o.press(Key::Tab);
        o.press(Key::Return);
        o.picture("hotkeys-length-menu");
        o.press(Key::UpArrow);
        o.press(Key::Return);
        o.picture("hotkeys-length-own");
        o.press("1");
        o.press(Key::Tab);
        o.press("5");
        o.press(Key::Return);
        assert_eq!(row().seconds, 65, "the fields begin selected");
        o.press(Key::Tab);
        o.press(Key::Return);
        o.press(Key::DownArrow);
        o.press(Key::Return);
        assert!(row().hold);
        o.press(Key::Tab);
        o.press(Key::Return);
        o.press(Key::DownArrow);
        o.picture("hotkeys-row-menu");
        o.press(Key::Return);
        assert_eq!(*removed.borrow(), Some(1));
    }
}
