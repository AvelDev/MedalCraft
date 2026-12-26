//! Tracks of sound as the user sees them, in the editor and next to the player. The short view
//! puts programs of one kind together, but each browser stays apart; the other one shows
//! every program. A lane changes all of its tracks.
use super::{AudioLane, Gui, Mix, VolumeItem, lang::tr, model, post, text, with};
use medalcraft_core::{
    edit::{ClipEdit, VolumePart},
    library::{ClipPatch, SCREEN, icon_path, program_icon_key},
    media::Sound,
    programs::{Category, Program},
};
use medalcraft_engine::config as settings_io;
use slint::{ComponentHandle, Image, Model, SharedString};
use std::collections::{HashMap, HashSet};

/// Also the number of the fallback icon in `editor.slint` and of the color of the wave.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Game,
    Voice,
    Microphone,
    Music,
    Browser,
    Other,
}

const WAVE_COLORS: [u32; 6] = [
    0x9b_7b_f0, 0x6f_a8_f5, 0x5f_c9_a4, 0xe8_8f_c0, 0xe5_b5_5b, 0x9d_a5_b8,
];

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::Game => text::sound(Sound::Game),
            Self::Voice => text::sound(Sound::Voice),
            Self::Microphone => text::sound(Sound::Microphone),
            Self::Music => tr!("Music"),
            Self::Browser => tr!("Browser"),
            Self::Other => tr!("Other programs"),
        }
    }
}

/// What the tracks of a file are.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tracks {
    pub sounds: Vec<Sound>,
    /// `Sound::Program(n)` is the n-th of them.
    pub programs: Vec<Program>,
    /// Somebody knows what they are. A single track of an unknown file is just the sound.
    pub named: bool,
}

impl Tracks {
    fn program(&self, sound: Sound) -> Option<&Program> {
        let Sound::Program(n) = sound else {
            return None;
        };
        self.programs.get(usize::from(n))
    }

    pub fn kind(&self, sound: Sound) -> Kind {
        match sound {
            Sound::Game => Kind::Game,
            Sound::Voice => Kind::Voice,
            Sound::Microphone => Kind::Microphone,
            Sound::Program(_) => match self.program(sound).map(|p| p.category) {
                Some(Category::Game) => Kind::Game,
                Some(Category::Voice) => Kind::Voice,
                Some(Category::Music) => Kind::Music,
                Some(Category::Browser) => Kind::Browser,
                Some(Category::Other) | None => Kind::Other,
            },
        }
    }

    pub fn color(&self, sound: Sound) -> u32 {
        WAVE_COLORS[self.kind(sound) as usize]
    }

    fn has_programs(&self) -> bool {
        self.sounds.iter().any(|s| matches!(s, Sound::Program(_)))
    }

    fn full_name(&self, sound: Sound) -> String {
        match self.program(sound) {
            Some(p) if p.is_shared() => tr!("Several programs").into(),
            Some(p) => match p.slot() {
                Some(n) => tr!("Program {number}", number = u32::from(n) + 1),
                None => p.name.clone(),
            },
            None => self.kind(sound).name().into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub name: String,
    /// The programs behind a short name.
    pub detail: String,
    pub kind: Kind,
    pub members: Vec<Sound>,
    /// Whose icon; none for several unlike programs.
    file: Option<String>,
}

/// Lanes in the order of the tracks.
pub fn arrange(tracks: &Tracks, every_program: bool) -> Vec<Shown> {
    let mut shown: Vec<Shown> = Vec::new();
    for &sound in &tracks.sounds {
        let kind = tracks.kind(sound);
        let known = tracks
            .program(sound)
            .filter(|p| !p.is_shared() && p.slot().is_none());
        let file = known.map(|p| p.file.clone());
        let joins = !every_program && kind != Kind::Browser;
        if joins && let Some(lane) = shown.iter_mut().find(|l| l.kind == kind) {
            lane.members.push(sound);
            lane.detail = format!("{}, {}", lane.detail, tracks.full_name(sound));
            if kind == Kind::Other {
                lane.file = None;
            }
            continue;
        }
        let full = tracks.full_name(sound);
        shown.push(Shown {
            name: match tracks.sounds.len() {
                1 if !tracks.named => tr!("Audio").into(),
                _ if every_program => full.clone(),
                _ => kind.name().into(),
            },
            detail: if tracks.program(sound).is_some() {
                full
            } else {
                String::new()
            },
            kind,
            members: vec![sound],
            file,
        });
    }
    let browsers = shown
        .iter_mut()
        .filter(|l| !every_program && l.kind == Kind::Browser);
    let browsers: Vec<&mut Shown> = browsers.collect();
    if browsers.len() > 1 {
        for (i, lane) in browsers.into_iter().enumerate() {
            lane.name = tr!("Browser #{number}", number = i + 1);
        }
    }
    shown
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct State {
    pub volume: u16,
    pub muted: bool,
    /// Exactly these tracks are heard alone.
    pub only: bool,
    pub quiet: bool,
}

/// One look of a lane for all of its tracks. Of different volumes the loudest is shown.
pub fn state(edit: &ClipEdit, members: &[Sound]) -> State {
    let alone: Vec<Sound> = edit.alone().collect();
    let heard = |s: &Sound| match alone.is_empty() {
        true => !edit.muted(*s),
        false => alone.contains(s),
    };
    State {
        volume: members.iter().map(|s| edit.volume(*s)).max().unwrap_or(100),
        muted: members.iter().all(|s| edit.muted(*s)),
        only: alone.len() == members.len() && members.iter().all(|s| alone.contains(s)),
        quiet: !members.iter().any(heard),
    }
}

/// A new volume is for every track of the lane; one that was not moved keeps its differences.
pub fn set_volume(edit: &mut ClipEdit, members: &[Sound], volume: u16) {
    if state(edit, members).volume != volume {
        for s in members {
            edit.set_volume(*s, volume);
        }
    }
}

/// With one lane chosen alone the others come back: what is seen is what is heard.
fn mute(edit: &mut ClipEdit, members: &[Sound]) {
    if edit.solo.is_some() {
        return edit.hear_only(&[]);
    }
    let muted = !state(edit, members).muted;
    for s in members {
        edit.set_muted(*s, muted);
    }
}

fn only(edit: &mut ClipEdit, members: &[Sound]) {
    let on = !state(edit, members).only;
    edit.hear_only(if on { members } else { &[] });
}

/// Another volume in a part of a lane, or of one track of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Part {
    pub lane: usize,
    pub member: Option<usize>,
    pub start_ms: u64,
    pub end_ms: u64,
    pub volume: u16,
}

pub fn parts(edit: &ClipEdit, shown: &[Shown]) -> Vec<Part> {
    let place = |sound: Sound| {
        shown.iter().enumerate().find_map(|(lane, l)| {
            let member = l.members.iter().position(|m| *m == sound)?;
            Some((lane, member))
        })
    };
    let all = &edit.volume_parts;
    let list = |together: bool| {
        let mut used = vec![false; all.len()];
        let mut parts = Vec::new();
        for (i, p) in all.iter().enumerate() {
            let Some((lane, member)) = place(p.sound).filter(|_| !used[i]) else {
                continue;
            };
            let same = |sound: &Sound| {
                let wanted = VolumePart {
                    sound: *sound,
                    ..p.clone()
                };
                (i..all.len()).find(|n| !used[*n] && all[*n] == wanted)
            };
            let members = &shown[lane].members;
            let found: Option<Vec<usize>> = members.iter().map(same).collect();
            let whole = found.filter(|_| together || members.len() == 1);
            for n in whole.iter().flatten() {
                used[*n] = true;
            }
            parts.push(Part {
                lane,
                member: whole.is_none().then_some(member),
                start_ms: p.start_ms,
                end_ms: p.end_ms,
                volume: p.volume,
            });
        }
        parts
    };
    // The last of overlapping parts wins, so each track must keep the order of its own.
    let together = list(true);
    let made = volume_parts(&together, shown, &[]);
    let of = |parts: &[VolumePart], s| -> Vec<VolumePart> {
        parts.iter().filter(|p| p.sound == s).cloned().collect()
    };
    let mut members = shown.iter().flat_map(|l| &l.members);
    if members.all(|s| of(&made, *s) == of(all, *s)) {
        together
    } else {
        list(false)
    }
}

/// `base` gives the parts of tracks that have no lane.
pub fn volume_parts(parts: &[Part], shown: &[Shown], base: &[VolumePart]) -> Vec<VolumePart> {
    let mut made = Vec::new();
    for p in parts {
        let Some(lane) = shown.get(p.lane) else {
            continue;
        };
        for (i, sound) in lane.members.iter().enumerate() {
            if p.member.is_none_or(|m| m == i) {
                made.push(VolumePart {
                    sound: *sound,
                    start_ms: p.start_ms,
                    end_ms: p.end_ms,
                    volume: p.volume,
                });
            }
        }
    }
    let shown = |s: &Sound| shown.iter().any(|l| l.members.contains(s));
    made.extend(base.iter().filter(|p| !shown(&p.sound)).cloned());
    made
}

impl VolumeItem {
    pub(super) fn of(p: &Part) -> Self {
        Self {
            lane: p.lane as i32,
            member: p.member.map_or(-1, |m| m as i32),
            start: super::editor::seconds(p.start_ms),
            end: super::editor::seconds(p.end_ms),
            volume: p.volume.into(),
        }
    }

    pub(super) fn part(&self) -> Option<Part> {
        Some(Part {
            lane: usize::try_from(self.lane).ok()?,
            member: usize::try_from(self.member).ok(),
            start_ms: super::editor::ms(self.start),
            end_ms: super::editor::ms(self.end),
            volume: super::editor::percent(self.volume),
        })
    }
}

/// The lanes of the clip that is open.
#[derive(Default)]
pub struct Lanes {
    pub tracks: Tracks,
    pub shown: Vec<Shown>,
    waves: HashMap<Sound, Image>,
    /// Icons of programs by their keys; those that were not found are looked for again.
    icons: HashMap<String, Image>,
    /// The game of the clip.
    game: Option<String>,
}

impl Lanes {
    fn icon(&self, lane: &Shown) -> Option<Image> {
        self.icons
            .get(&program_icon_key(lane.file.as_ref()?))
            .cloned()
    }

    /// Clips from before tracks of programs have no name of their own for the game.
    fn game_of(&self, lane: &Shown) -> Option<&str> {
        if lane.kind != Kind::Game || !self.tracks.named {
            return None;
        }
        let program = self.tracks.program(*lane.members.first()?);
        let game = self.game.as_deref().filter(|g| *g != SCREEN);
        program.map(|p| p.name.as_str()).or(game)
    }

    fn row(&self, lane: &Shown, edit: &ClipEdit) -> AudioLane {
        let state = state(edit, &lane.members);
        let icon = self.icon(lane);
        let waves = lane
            .members
            .iter()
            .filter_map(|s| self.waves.get(s).cloned());
        AudioLane {
            game: self.game_of(lane).unwrap_or_default().into(),
            name: lane.name.as_str().into(),
            detail: lane.detail.as_str().into(),
            kind: lane.kind as i32,
            has_icon: icon.is_some(),
            icon: icon.unwrap_or_default(),
            volume: state.volume.into(),
            muted: state.muted,
            only: state.only,
            quiet: state.quiet,
            waves: model(waves.collect()),
        }
    }
}

impl Gui {
    /// A clip was opened, or its file says more about its tracks.
    pub(super) fn set_tracks(&mut self, tracks: Tracks, edit: &ClipEdit) {
        if self.lanes.tracks != tracks {
            self.lanes.waves.clear();
        }
        self.lanes.tracks = tracks;
        self.lanes.game = self.clip(&self.place().clip).and_then(|c| c.game);
        self.arrange_lanes(edit);
        self.load_icons();
    }

    pub(super) fn arrange_lanes(&mut self, edit: &ClipEdit) {
        let mix = self.ui.global::<Mix>();
        let every = mix.get_every_program();
        let lanes = &mut self.lanes;
        lanes.shown = arrange(&lanes.tracks, every && lanes.tracks.has_programs());
        mix.set_has_programs(lanes.tracks.has_programs());
        mix.set_tracks(lanes.tracks.sounds.len() as i32);
        let names = lanes.shown.iter().map(|l| SharedString::from(&l.name));
        mix.set_names(model(names.collect()));
        mix.set_lanes(model(
            lanes.shown.iter().map(|l| lanes.row(l, edit)).collect(),
        ));
    }

    /// The same lanes after a change of the edit.
    pub(super) fn show_lanes(&self, edit: &ClipEdit) {
        let rows = self.ui.global::<Mix>().get_lanes();
        for (i, lane) in self.lanes.shown.iter().enumerate() {
            if rows.row_data(i).is_some() {
                rows.set_row_data(i, self.lanes.row(lane, edit));
            }
        }
    }

    pub(super) fn show_wave(&mut self, sound: Sound, wave: Image) {
        self.lanes.waves.insert(sound, wave);
        if let Some(edit) = self.live() {
            self.show_lanes(&edit);
        }
    }

    /// `edit` with the volumes that the sliders have now.
    pub(super) fn with_volumes(&self, mut edit: ClipEdit) -> ClipEdit {
        let rows = self.ui.global::<Mix>().get_lanes();
        for (lane, row) in self.lanes.shown.iter().zip(rows.iter()) {
            set_volume(&mut edit, &lane.members, super::editor::percent(row.volume));
        }
        edit
    }

    /// Icons are read from the disk, so not by the thread of the window.
    fn load_icons(&self) {
        let files = self.lanes.tracks.programs.iter().map(|p| p.file.as_str());
        let keys: HashSet<String> = files.map(program_icon_key).collect();
        let missing = keys
            .into_iter()
            .filter(|k| !self.lanes.icons.contains_key(k));
        let missing: Vec<String> = missing.collect();
        if missing.is_empty() {
            return;
        }
        let library = settings_io::clip_directory(&self.settings);
        std::thread::spawn(move || {
            let found = missing.into_iter().filter_map(|key| {
                let picture = super::decode(&icon_path(&library, &key))?;
                Some((key, picture))
            });
            let found: Vec<_> = found.collect();
            if found.is_empty() {
                return;
            }
            post(move |g| {
                for (key, picture) in found {
                    g.lanes.icons.insert(key, Image::from_rgba8(picture));
                }
                if let Some(edit) = g.heard_edit() {
                    g.show_lanes(&edit);
                }
            });
        });
    }

    /// The edit whose lanes are on the screen.
    fn heard_edit(&self) -> Option<ClipEdit> {
        if self.editing.is_some() {
            return self.live();
        }
        self.viewer
            .info()
            .map(|_| self.with_volumes(self.viewer.edit.clone()))
    }

    /// The file of the player has been read.
    pub(super) fn show_player_lanes(&mut self) {
        let Some(info) = self.viewer.info() else {
            return;
        };
        let tracks = Tracks {
            sounds: info.sounds.clone(),
            programs: info.programs.clone(),
            named: info.named,
        };
        let edit = self.viewer.edit.clone();
        self.set_tracks(tracks, &edit);
        let shared = self
            .clip(&self.place().clip)
            .is_some_and(|c| c.link.is_some());
        self.ui.global::<Mix>().set_locked(shared);
    }

    fn touch_lanes(&mut self) {
        if self.editing.is_some() {
            self.follow_edit();
        } else if let Some(edit) = self.heard_edit() {
            self.viewer.set_edit(edit);
        }
    }

    fn change_lanes(&mut self, change: impl FnOnce(&mut ClipEdit)) {
        let Some(mut edit) = self.heard_edit() else {
            return;
        };
        change(&mut edit);
        if self.editing.is_some() {
            self.commit(edit.clone());
        } else {
            self.viewer.set_edit(edit.clone());
            self.keep_sound(&edit);
        }
        self.show_lanes(&edit);
    }

    /// What is heard in the player is what is copied, so it stays with the clip. The file of
    /// the clip does not change.
    fn keep_sound(&mut self, heard: &ClipEdit) {
        let Some(c) = self.clip(&self.place().clip) else {
            return;
        };
        let whole = || ClipEdit::whole(c.duration_ms);
        let old = c.edit.clone().unwrap_or_else(whole);
        let new = old.with_sound_of(heard);
        if new == old || c.link.is_some() {
            return;
        }
        let edit = (!new.is_noop(c.duration_ms)).then_some(new);
        // The saved edit takes the place of a draft, but this change is not about the draft.
        let draft = c.draft.map(|d| d.with_sound_of(heard));
        self.patch(&c.id, ClipPatch::Edit(edit.clone()));
        if draft.is_some() {
            self.patch(&c.id, ClipPatch::Draft(draft.clone()));
        }
        self.change_file(&c.id, |c| (c.edit, c.draft) = (edit, draft));
    }

    fn change_lane(&mut self, lane: i32, change: fn(&mut ClipEdit, &[Sound])) {
        let lane = usize::try_from(lane)
            .ok()
            .and_then(|i| self.lanes.shown.get(i));
        if let Some(members) = lane.map(|l| l.members.clone()) {
            self.change_lanes(|edit| change(edit, &members));
        }
    }

    /// Between the short list and every program.
    fn switch_lanes(&mut self) {
        // The sliders are read with the old lanes, before a change becomes a new step.
        self.change_lanes(|_| ());
        let mix = self.ui.global::<Mix>();
        mix.set_every_program(!mix.get_every_program());
        let Some(edit) = self.heard_edit() else {
            return;
        };
        self.arrange_lanes(&edit);
        if self.editing.is_some() {
            self.lanes_changed(&edit);
        }
    }
}

pub fn connect(ui: &super::MainWindow) {
    let mix = ui.global::<Mix>();
    mix.on_touch(|| with(Gui::touch_lanes));
    mix.on_commit(|| with(|g| g.change_lanes(|_| ())));
    mix.on_mute(|i| with(|g| g.change_lane(i, mute)));
    mix.on_only(|i| with(|g| g.change_lane(i, only)));
    mix.on_switch_view(|| with(Gui::switch_lanes));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tracks() -> Tracks {
        let program = |category, name| Program::new(category, name, &format!("{name}.exe"));
        let programs = vec![
            program(Category::Game, "Hades II"),
            program(Category::Voice, "Discord"),
            program(Category::Music, "Spotify"),
            program(Category::Browser, "Google Chrome"),
            program(Category::Browser, "Microsoft Edge"),
            program(Category::Other, "OBS"),
            Program::default(),
        ];
        let mut sounds: Vec<Sound> = (0..7).map(Sound::Program).collect();
        sounds.push(Sound::Microphone);
        Tracks {
            sounds,
            programs,
            named: true,
        }
    }

    fn names(shown: &[Shown]) -> Vec<&str> {
        shown.iter().map(|l| l.name.as_str()).collect()
    }

    #[test]
    fn the_short_list_has_kinds_and_every_browser() {
        let short = arrange(&tracks(), false);
        assert_eq!(
            names(&short),
            [
                "Game",
                "Voice chat",
                "Music",
                "Browser #1",
                "Browser #2",
                "Other programs",
                "Microphone"
            ]
        );
        assert_eq!(short[3].detail, "Google Chrome");
        assert_eq!(short[5].members, [Sound::Program(5), Sound::Program(6)]);
        assert_eq!(short[5].file, None);
        assert_eq!(short[0].file.as_deref(), Some("Hades II.exe"));
        let named = |tracks, game: &str| Lanes {
            tracks,
            game: Some(game.into()),
            ..Lanes::default()
        };
        // The program of the game knows better than the clip; other kinds have no game.
        let lanes = named(tracks(), "Inna");
        assert_eq!(lanes.game_of(&short[0]), Some("Hades II"));
        assert_eq!(lanes.game_of(&short[1]), None);
        let mut old = Tracks {
            sounds: Sound::ALL.to_vec(),
            programs: Vec::new(),
            named: true,
        };
        let game = arrange(&old, false).remove(0);
        assert_eq!(named(old.clone(), "Stara").game_of(&game), Some("Stara"));
        old.named = false;
        assert_eq!(named(old, "Stara").game_of(&game), None);
        let all = arrange(&tracks(), true);
        assert_eq!(
            names(&all),
            [
                "Hades II",
                "Discord",
                "Spotify",
                "Google Chrome",
                "Microsoft Edge",
                "OBS",
                "Several programs",
                "Microphone"
            ]
        );
        let mut one = tracks();
        one.sounds.retain(|s| *s != Sound::Program(4));
        assert_eq!(arrange(&one, false)[3].name, "Browser");
    }

    #[test]
    fn old_clips_look_as_before() {
        let old = |sounds: &[Sound], named| Tracks {
            sounds: sounds.to_vec(),
            programs: Vec::new(),
            named,
        };
        let three = old(&Sound::ALL, true);
        assert!(!three.has_programs());
        assert_eq!(
            names(&arrange(&three, false)),
            ["Game", "Voice chat", "Microphone"]
        );
        assert_eq!(
            names(&arrange(&old(&[Sound::Game], false), false)),
            ["Audio"]
        );
        assert_eq!(names(&arrange(&old(&[Sound::Game], true), false)), ["Game"]);
    }

    #[test]
    fn a_lane_changes_all_of_its_tracks() {
        let lanes = arrange(&tracks(), false);
        let others = &lanes[5].members;
        let mut edit = ClipEdit::whole(9_000);
        edit.set_volume(others[0], 40);
        assert_eq!(state(&edit, others).volume, 100);
        // Not moved: the difference stays.
        set_volume(&mut edit, others, 100);
        assert_eq!(edit.volume(others[0]), 40);
        set_volume(&mut edit, others, 70);
        assert!(others.iter().all(|s| edit.volume(*s) == 70));

        edit.set_muted(others[0], true);
        assert!(!state(&edit, others).muted && !state(&edit, others).quiet);
        mute(&mut edit, others);
        assert!(others.iter().all(|s| edit.muted(*s)) && state(&edit, others).quiet);
        mute(&mut edit, others);
        assert!(!others.iter().any(|s| edit.muted(*s)));

        only(&mut edit, others);
        assert!(state(&edit, others).only && state(&edit, &lanes[0].members).quiet);
        assert!(edit.gain(others[1]) > 0.0 && edit.gain(Sound::Program(0)) == 0.0);
        // One program of the lane alone, chosen in the other view.
        only(&mut edit, &others[..1]);
        let now = state(&edit, others);
        assert!(!now.only && !now.quiet);
        // The speaker of a silenced lane brings everybody back.
        mute(&mut edit, &lanes[0].members);
        assert!(edit.solo.is_none() && !state(&edit, &lanes[0].members).quiet);
        only(&mut edit, &[Sound::Game]);
        only(&mut edit, &[Sound::Game]);
        assert!(edit.solo.is_none());
    }

    #[test]
    fn a_part_of_a_lane_is_one_part() {
        let (short, all) = (arrange(&tracks(), false), arrange(&tracks(), true));
        let part = |sound, start_ms, volume| VolumePart {
            sound: Sound::Program(sound),
            start_ms,
            end_ms: 5_000,
            volume,
        };
        let mut edit = ClipEdit::whole(9_000);
        edit.volume_parts = vec![
            part(5, 1_000, 0),
            part(6, 1_000, 0),
            part(6, 2_000, 30),
            part(0, 0, 50),
        ];
        let seen = parts(&edit, &short);
        let look = |p: &Part| (p.lane, p.member, p.start_ms);
        assert_eq!(
            seen.iter().map(look).collect::<Vec<_>>(),
            [(5, None, 1_000), (5, Some(1), 2_000), (0, None, 0)]
        );
        assert_eq!(volume_parts(&seen, &short, &[]), edit.volume_parts);
        assert_eq!(parts(&edit, &all).len(), 4);
        // Together it would change which part wins, so they stay apart.
        edit.volume_parts = vec![part(5, 1_000, 0), part(6, 2_000, 30), part(6, 1_000, 0)];
        let seen = parts(&edit, &short);
        assert_eq!(seen.len(), 3);
        assert_eq!(volume_parts(&seen, &short, &[]), edit.volume_parts);
        // A track without a lane keeps its parts.
        edit.volume_parts.push(part(9, 0, 10));
        let kept = volume_parts(&parts(&edit, &short), &short, &edit.volume_parts);
        assert_eq!(kept, edit.volume_parts);
    }

    fn picture(rgb: [u8; 3], width: u32, height: u32) -> Image {
        let mut pixels = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(width, height);
        let [r, g, b] = rgb;
        pixels
            .make_mut_slice()
            .fill(slint::Rgba8Pixel::new(r, g, b, 255));
        Image::from_rgba8(pixels)
    }

    /// The window alone, with the lanes of `tracks`.
    fn window(view: &str, every: bool, edit: &ClipEdit) -> crate::gui::offscreen::Offscreen {
        use crate::gui::{App, Edit};
        let o = crate::gui::offscreen::Offscreen::new(1280, 800);
        crate::gui::games::connect(&o.ui, "no such folder".into());
        let mut lanes = Lanes {
            tracks: tracks(),
            shown: arrange(&tracks(), every),
            ..Lanes::default()
        };
        for (i, file) in ["Discord.exe", "Spotify.exe", "Google Chrome.exe"]
            .iter()
            .enumerate()
        {
            let color = [40, 80 + 60 * i as u8, 220 - 70 * i as u8];
            lanes
                .icons
                .insert(program_icon_key(file), picture(color, 32, 32));
        }
        let mix = o.ui.global::<Mix>();
        mix.set_every_program(every);
        mix.set_has_programs(true);
        mix.set_tracks(8);
        mix.set_names(model(
            lanes.shown.iter().map(|l| l.name.as_str().into()).collect(),
        ));
        mix.set_lanes(model(
            lanes.shown.iter().map(|l| lanes.row(l, edit)).collect(),
        ));
        let e = o.ui.global::<Edit>();
        e.set_open(true);
        e.set_duration(30.0);
        e.set_end(30.0);
        e.set_tool("sound".into());
        e.set_parts(model(
            parts(edit, &lanes.shown)
                .iter()
                .map(VolumeItem::of)
                .collect(),
        ));
        o.ui.global::<App>().set_view(view.into());
        o.press_nothing();
        o
    }

    #[test]
    fn the_window_shows_both_lists() {
        use std::{cell::RefCell, rc::Rc};
        let mut edit = ClipEdit::whole(30_000);
        edit.set_muted(Sound::Program(2), true);
        edit.volume_parts = vec![VolumePart {
            sound: Sound::Program(0),
            start_ms: 4_000,
            end_ms: 9_000,
            volume: 30,
        }];
        for (every, name) in [(false, "short"), (true, "every")] {
            for view in ["editor", "clip"] {
                let edit = edit.clone();
                std::thread::spawn(move || {
                    window(view, every, &edit).picture(&format!("lanes-{view}-{name}"));
                })
                .join()
                .unwrap();
            }
        }
        // The rows answer with their own numbers.
        let o = window("clip", false, &edit);
        let asked = Rc::new(RefCell::new(Vec::new()));
        let mix = o.ui.global::<Mix>();
        let told = |what: &'static str| {
            let asked = Rc::clone(&asked);
            move |i| asked.borrow_mut().push((what, i))
        };
        mix.on_mute(told("mute"));
        mix.on_only(told("only"));
        let window = o.ui.window();
        for y in 0..80 {
            for x in [970.0, 1_235.0] {
                let position = slint::LogicalPosition::new(x, y as f32 * 10.0);
                let button = slint::platform::PointerEventButton::Left;
                use slint::platform::WindowEvent::{PointerMoved, PointerPressed, PointerReleased};
                window.dispatch_event(PointerMoved { position });
                window.dispatch_event(PointerPressed { position, button });
                window.dispatch_event(PointerReleased { position, button });
            }
        }
        for what in ["mute", "only"] {
            let mut rows: Vec<i32> = asked
                .borrow()
                .iter()
                .filter(|a| a.0 == what)
                .map(|a| a.1)
                .collect();
            rows.dedup();
            assert_eq!(rows, [0, 1, 2, 3, 4, 5, 6], "{what}");
        }
    }

    #[test]
    fn the_settings_say_what_is_recorded() {
        use crate::gui::{App, Form, ProgramChoice};
        let o = crate::gui::offscreen::Offscreen::new(1280, 1_500);
        let f = o.ui.global::<Form>();
        f.set_section("audio".into());
        f.set_own_rules(model(vec![ProgramChoice {
            file: "obs64.exe".into(),
            rule: 2,
        }]));
        o.ui.global::<App>().set_view("settings".into());
        o.press_nothing();
        o.picture("settings-audio");
        f.set_game_audio(1);
        o.press_nothing();
        o.picture("settings-audio-game-only");
    }
}
