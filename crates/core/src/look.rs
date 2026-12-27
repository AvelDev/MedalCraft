//! What the user chose about the look of the program. A damaged value never refuses the whole
//! settings file: it falls back to the default and leaves a note for the user.
use crate::{
    color::{Base, Colors, DARK, LIGHT, Rgb},
    season::{Event, Half},
};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::{collections::BTreeMap, ops::RangeInclusive};

/// Percent of the usual size of texts
pub const TEXT: RangeInclusive<u16> = 90..=140;
/// Width of the side bar
pub const RAIL: RangeInclusive<u16> = 56..=104;
/// Thickness of the playback bar
pub const BAR: RangeInclusive<u16> = 2..=12;
/// Percent of the usual height of the timeline
pub const TIMELINE: RangeInclusive<u16> = 80..=160;
/// Percent of the usual rounding of the corners
pub const ROUND: RangeInclusive<u16> = 0..=200;
pub const MOST_SKINS: usize = 50;
const LONGEST_NAME: usize = 40;
const LONGEST_FONT: usize = 64;
/// Seasons that somebody was asked about; older ones are forgotten.
const MOST_ASKED: usize = 24;

/// A choice from a list, written in the file by its name.
macro_rules! choice {
    ($(#[$about:meta])* $name:ident { $($(#[$note:meta])* $item:ident = $text:literal),+ $(,)? }) => {
        $(#[$about])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
        pub enum $name { $($(#[$note])* $item),+ }

        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$item),+];

            pub fn name(self) -> &'static str {
                match self { $(Self::$item => $text),+ }
            }

            pub fn parse(name: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|v| v.name() == name)
            }

            /// Place in `ALL`.
            pub fn index(self) -> usize {
                self as usize
            }
        }
    };
}

choice!(Mode {
    #[default]
    Dark = "dark",
    Light = "light",
    System = "system",
});

choice!(
    /// How much room there is between the lines
    Density {
        Compact = "compact",
        #[default]
        Normal = "normal",
        Roomy = "roomy",
    }
);

choice!(IconSet {
    #[default]
    Line = "line",
    Thin = "thin",
    Bold = "bold",
    Duotone = "duotone",
});

choice!(Palette {
    #[default]
    Violet = "violet",
    Ocean = "ocean",
    Turquoise = "turquoise",
    Forest = "forest",
    Ember = "ember",
    Rose = "rose",
    Graphite = "graphite",
    Midnight = "midnight",
    Contrast = "contrast",
});

choice!(Hemisphere {
    #[default]
    Auto = "auto",
    North = "north",
    South = "south",
});

impl Density {
    /// Of the heights of controls and rows
    pub fn factor(self) -> f32 {
        match self {
            Self::Compact => 0.86,
            Self::Normal => 1.0,
            Self::Roomy => 1.16,
        }
    }
}

impl Hemisphere {
    pub fn half(self, detected: Option<Half>) -> Option<Half> {
        match self {
            Self::Auto => detected,
            Self::North => Some(Half::North),
            Self::South => Some(Half::South),
        }
    }
}

impl Palette {
    pub fn base(self, light: bool) -> Base {
        let base = |background, panel, text, accent| Base {
            background: Rgb(background),
            panel: Rgb(panel),
            text: Rgb(text),
            accent: Rgb(accent),
            strong: false,
        };
        match (self, light) {
            (Self::Violet, false) => Base::from(&DARK),
            (Self::Violet, true) => Base::from(&LIGHT),
            (Self::Ocean, false) => base(0x0b1118, 0x131c27, 0xeef4fa, 0x1f6feb),
            (Self::Ocean, true) => base(0xf2f7fc, 0xffffff, 0x122033, 0x1a5fd0),
            (Self::Turquoise, false) => base(0x091312, 0x111e1d, 0xebf8f6, 0x14b8a6),
            (Self::Turquoise, true) => base(0xf0faf8, 0xffffff, 0x0f2624, 0x0f766e),
            (Self::Forest, false) => base(0x0c120e, 0x151e18, 0xeff6f0, 0x1f7a45),
            (Self::Forest, true) => base(0xf3f8f3, 0xffffff, 0x15241a, 0x1c6b3c),
            (Self::Ember, false) => base(0x14100d, 0x1f1915, 0xf8f1ea, 0xf08c2e),
            (Self::Ember, true) => base(0xfbf6f0, 0xffffff, 0x2a1d12, 0xa84f0b),
            (Self::Rose, false) => base(0x140f13, 0x1f171d, 0xf8eff4, 0xc2307c),
            (Self::Rose, true) => base(0xfcf4f8, 0xffffff, 0x2b1520, 0xb0266c),
            (Self::Graphite, false) => base(0x121212, 0x1c1c1c, 0xf2f2f2, 0xd6d6d6),
            (Self::Graphite, true) => base(0xf5f5f5, 0xffffff, 0x1a1a1a, 0x333333),
            (Self::Midnight, false) => base(0x000000, 0x0d0d12, 0xe9e9f2, 0x4f5bd5),
            (Self::Midnight, true) => base(0xf4f5fc, 0xffffff, 0x14162b, 0x3d49b8),
            (Self::Contrast, light) => Base {
                strong: true,
                ..if light {
                    base(0xffffff, 0xffffff, 0x000000, 0x0000c8)
                } else {
                    base(0x000000, 0x000000, 0xffffff, 0xffe600)
                }
            },
        }
    }
}

/// Colours that replace those of the palette, apart for the dark and the light look.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Own {
    pub background: Option<Rgb>,
    pub panel: Option<Rgb>,
    pub text: Option<Rgb>,
}

/// Fonts that come with the program; `Skin::font` holds their name or `system:<family>`.
pub const FONTS: [&str; 4] = ["inter", "atkinson", "nunito", "mono"];
pub const SYSTEM_FONT: &str = "system:";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Skin {
    pub mode: Mode,
    pub palette: Palette,
    pub accent: Option<Rgb>,
    pub dark: Own,
    pub light: Own,
    pub font: String,
    pub text_size: u16,
    pub side_bar: u16,
    pub playback_bar: u16,
    pub timeline: u16,
    pub rounding: u16,
    pub density: Density,
    pub icons: IconSet,
}

impl Default for Skin {
    fn default() -> Self {
        Self {
            mode: Mode::Dark,
            palette: Palette::Violet,
            accent: None,
            dark: Own::default(),
            light: Own::default(),
            font: FONTS[0].into(),
            text_size: 100,
            side_bar: 72,
            playback_bar: 4,
            timeline: 100,
            rounding: 100,
            density: Density::Normal,
            icons: IconSet::Line,
        }
    }
}

impl Skin {
    pub fn is_light(&self, system_light: bool) -> bool {
        match self.mode {
            Mode::Dark => false,
            Mode::Light => true,
            Mode::System => system_light,
        }
    }

    pub fn own(&self, light: bool) -> &Own {
        if light { &self.light } else { &self.dark }
    }

    pub fn own_mut(&mut self, light: bool) -> &mut Own {
        if light {
            &mut self.light
        } else {
            &mut self.dark
        }
    }

    pub fn base(&self, light: bool) -> Base {
        let from = self.palette.base(light);
        let own = self.own(light);
        let background = own.background.unwrap_or(from.background);
        // The panels of another background follow it, and so does the text.
        let panel = own.panel.unwrap_or(match own.background {
            Some(b) if b.is_light() => b.mix(crate::color::WHITE, 0.7),
            Some(b) => b.mix(crate::color::WHITE, 0.045),
            None => from.panel,
        });
        let text = own.text.unwrap_or_else(|| {
            let changed = own.background.is_some() || own.panel.is_some();
            if changed {
                from.text
                    .readable(&[background, panel], crate::color::READABLE)
            } else {
                from.text
            }
        });
        Base {
            background,
            panel,
            text,
            accent: self.accent.unwrap_or(from.accent),
            strong: from.strong,
        }
    }

    pub fn colors(&self, light: bool) -> Colors {
        Colors::of(&self.base(light))
    }

    /// Makes the text of one look readable, with as few own colours as possible.
    pub fn repair(&mut self, light: bool) {
        let (before, after) = (self.base(light), self.base(light).repaired());
        let own = self.own_mut(light);
        if after.panel != before.panel {
            own.panel = Some(after.panel);
        }
        if after.text != before.text {
            own.text = Some(after.text);
        }
    }

    /// The family when it is a font of the system.
    pub fn system_font(&self) -> Option<&str> {
        self.font.strip_prefix(SYSTEM_FONT)
    }

    fn table(&self) -> Table {
        let default = Self::default();
        let mut t = Table::new();
        let mut choice = |key: &str, changed: bool, value: Value| {
            if changed {
                t.insert(key.into(), value);
            }
        };
        let text = |t: &str| Value::Text(t.into());
        let number = |n: u16| Value::Whole(n.into());
        choice("mode", self.mode != default.mode, text(self.mode.name()));
        choice(
            "palette",
            self.palette != default.palette,
            text(self.palette.name()),
        );
        choice("font", self.font != default.font, text(&self.font));
        choice(
            "icons",
            self.icons != default.icons,
            text(self.icons.name()),
        );
        choice(
            "density",
            self.density != default.density,
            text(self.density.name()),
        );
        for (key, now, usual) in [
            ("text_size", self.text_size, default.text_size),
            ("side_bar", self.side_bar, default.side_bar),
            ("playback_bar", self.playback_bar, default.playback_bar),
            ("timeline", self.timeline, default.timeline),
            ("rounding", self.rounding, default.rounding),
        ] {
            choice(key, now != usual, number(now));
        }
        for (key, color) in [
            ("accent", self.accent),
            ("dark_background", self.dark.background),
            ("dark_panel", self.dark.panel),
            ("dark_text", self.dark.text),
            ("light_background", self.light.background),
            ("light_panel", self.light.panel),
            ("light_text", self.light.text),
        ] {
            if let Some(color) = color {
                choice(key, true, text(&color.to_string()));
            }
        }
        t
    }

    /// Takes the keys of a skin out of `t`; those with an unusable value go to `faults`.
    fn take(t: &mut Table, faults: &mut Vec<String>) -> Self {
        let mut s = Self::default();
        let mut read = Reader { t, faults };
        read.choice("mode", &mut s.mode, Mode::parse);
        read.choice("palette", &mut s.palette, Palette::parse);
        read.choice("density", &mut s.density, Density::parse);
        read.choice("icons", &mut s.icons, IconSet::parse);
        read.choice("font", &mut s.font, font);
        read.number("text_size", &mut s.text_size, TEXT);
        read.number("side_bar", &mut s.side_bar, RAIL);
        read.number("playback_bar", &mut s.playback_bar, BAR);
        read.number("timeline", &mut s.timeline, TIMELINE);
        read.number("rounding", &mut s.rounding, ROUND);
        for (key, color) in [
            ("accent", &mut s.accent),
            ("dark_background", &mut s.dark.background),
            ("dark_panel", &mut s.dark.panel),
            ("dark_text", &mut s.dark.text),
            ("light_background", &mut s.light.background),
            ("light_panel", &mut s.light.panel),
            ("light_text", &mut s.light.text),
        ] {
            read.choice(key, color, |t| Rgb::parse(t).map(Some));
        }
        s
    }

    /// Every value of a file with a skin has to be right, and nothing else may be there.
    /// The error is the key.
    pub fn strict(mut table: Table) -> Result<Self, String> {
        let mut faults = Vec::new();
        let skin = Self::take(&mut table, &mut faults);
        match faults.pop().or_else(|| table.into_keys().next()) {
            Some(key) => Err(key),
            None => Ok(skin),
        }
    }
}

/// A name of a font may come from a stranger; it is only ever looked up among the fonts.
fn font(text: &str) -> Option<String> {
    if FONTS.contains(&text) {
        return Some(text.into());
    }
    let family = text.strip_prefix(SYSTEM_FONT)?;
    let strange = |c: char| c.is_control() || "/\\:<>|\"*?".contains(c);
    let good = !family.trim().is_empty()
        && family.chars().count() <= LONGEST_FONT
        && !family.contains(strange);
    good.then(|| text.into())
}

/// A name for a skin as it will be shown; `None` when it cannot be used.
pub fn skin_name(text: &str) -> Option<String> {
    // Marks of direction could make one name look like another.
    let hidden = |c: char| {
        c.is_control()
            || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
    };
    let name = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let good = !name.is_empty() && name.chars().count() <= LONGEST_NAME && !name.contains(hidden);
    good.then_some(name)
}

/// A skin that the user keeps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Saved {
    pub name: String,
    pub skin: Skin,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Events {
    /// Chosen by hand
    pub theme: Option<Event>,
    /// Chosen when the program proposed it, so it goes away with its season
    pub for_season: bool,
    /// Switched on by itself in its season
    pub auto: bool,
    /// Proposed once in a season
    pub offer: bool,
    pub motion: bool,
    pub hemisphere: Hemisphere,
    /// `winter-2026`
    pub asked: Vec<String>,
}

impl Default for Events {
    fn default() -> Self {
        Self {
            theme: None,
            for_season: false,
            auto: false,
            offer: true,
            motion: true,
            hemisphere: Hemisphere::Auto,
            asked: Vec::new(),
        }
    }
}

impl Events {
    fn label((event, year): (Event, i32)) -> String {
        format!("{}-{year}", event.name())
    }

    /// What is on the screen, when it is `season` outside.
    pub fn current(&self, season: Option<(Event, i32)>) -> Option<Event> {
        let season = season.map(|(event, _)| event);
        let by_hand = self
            .theme
            .filter(|t| !self.for_season || Some(*t) == season);
        by_hand.or(season.filter(|_| self.auto))
    }

    /// The theme to propose now. A theme that is on already is not disturbed.
    pub fn to_offer(&self, season: Option<(Event, i32)>) -> Option<Event> {
        let season = season?;
        let asked = self.asked.contains(&Self::label(season));
        (self.offer && !asked && self.current(Some(season)).is_none()).then_some(season.0)
    }

    pub fn answer(&mut self, season: (Event, i32), yes: bool) {
        let label = Self::label(season);
        if !self.asked.contains(&label) {
            self.asked.push(label);
        }
        let old = self.asked.len().saturating_sub(MOST_ASKED);
        self.asked.drain(..old);
        if yes {
            (self.theme, self.for_season) = (Some(season.0), true);
        }
    }

    fn table(&self) -> Table {
        let default = Self::default();
        let mut t = Table::new();
        if let Some(theme) = self.theme {
            t.insert("event".into(), Value::Text(theme.name().into()));
        }
        for (key, now, usual) in [
            ("event_for_season", self.for_season, default.for_season),
            ("events_by_themselves", self.auto, default.auto),
            ("events_offered", self.offer, default.offer),
            ("events_move", self.motion, default.motion),
        ] {
            if now != usual {
                t.insert(key.into(), Value::Yes(now));
            }
        }
        if self.hemisphere != default.hemisphere {
            let name = self.hemisphere.name().into();
            t.insert("hemisphere".into(), Value::Text(name));
        }
        if !self.asked.is_empty() {
            let list = self.asked.iter().map(|a| Value::Text(a.clone()));
            t.insert("events_asked".into(), Value::List(list.collect()));
        }
        t
    }

    fn take(t: &mut Table, faults: &mut Vec<String>) -> Self {
        let mut e = Self::default();
        let mut read = Reader { t, faults };
        read.choice("event", &mut e.theme, |t| Event::parse(t).map(Some));
        read.switch("event_for_season", &mut e.for_season);
        read.switch("events_by_themselves", &mut e.auto);
        read.switch("events_offered", &mut e.offer);
        read.switch("events_move", &mut e.motion);
        read.choice("hemisphere", &mut e.hemisphere, Hemisphere::parse);
        if let Some(list) = read.list("events_asked") {
            for item in list {
                match item {
                    Value::Text(t) if t.len() < 24 => e.asked.push(t),
                    _ => read.faults.push("events_asked".into()),
                }
            }
            let old = e.asked.len().saturating_sub(MOST_ASKED);
            e.asked.drain(..old);
        }
        e
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Look {
    pub skin: Skin,
    pub saved: Vec<Saved>,
    pub events: Events,
    /// Keys of the file whose values could not be used; only until the next save
    pub faults: Vec<String>,
}

impl Look {
    pub fn is_default(&self) -> bool {
        self.table().is_empty()
    }

    /// Something else than the default is on the screen, or can come by itself.
    pub fn has_a_look(&self) -> bool {
        self.skin != Skin::default() || self.events.theme.is_some() || self.events.auto
    }

    /// Back to the default look. The saved skins stay.
    pub fn reset(&mut self) {
        self.skin = Skin::default();
        let e = &mut self.events;
        (e.theme, e.for_season, e.auto) = (None, false, false);
    }

    pub fn is_full(&self) -> bool {
        self.saved.len() >= MOST_SKINS
    }

    fn at(&self, name: &str) -> Option<usize> {
        let name = name.to_lowercase();
        self.saved
            .iter()
            .position(|s| s.name.to_lowercase() == name)
    }

    pub fn find(&self, name: &str) -> Option<&Skin> {
        Some(&self.saved[self.at(name)?].skin)
    }

    /// `name`, or the first free one with a number after it.
    pub fn free_name(&self, name: &str) -> String {
        if self.at(name).is_none() {
            return name.into();
        }
        (2..)
            .map(|n| {
                let end = format!(" {n}");
                let room = LONGEST_NAME - end.chars().count();
                name.chars()
                    .take(room)
                    .collect::<String>()
                    .trim_end()
                    .to_owned()
                    + &end
            })
            .find(|n| self.at(n).is_none())
            .unwrap_or_default()
    }

    /// Replaces the one of this name. False when there is no more room.
    pub fn keep(&mut self, name: &str, skin: Skin) -> bool {
        match self.at(name) {
            Some(i) => self.saved[i].skin = skin,
            None if self.is_full() => return false,
            None => self.saved.push(Saved {
                name: name.into(),
                skin,
            }),
        }
        true
    }

    /// False when another skin has this name.
    pub fn rename(&mut self, from: &str, to: &str) -> bool {
        let Some(i) = self.at(from) else { return false };
        if self.at(to).is_some_and(|other| other != i) {
            return false;
        }
        self.saved[i].name = to.into();
        true
    }

    pub fn delete(&mut self, name: &str) {
        if let Some(i) = self.at(name) {
            self.saved.remove(i);
        }
    }

    fn table(&self) -> Table {
        let mut t = self.skin.table();
        t.extend(self.events.table());
        if !self.saved.is_empty() {
            let saved = self.saved.iter().map(|s| {
                let mut t = s.skin.table();
                t.insert("name".into(), Value::Text(s.name.clone()));
                Value::Table(t)
            });
            t.insert("skins".into(), Value::List(saved.collect()));
        }
        t
    }

    fn read(mut t: Table) -> Self {
        let mut faults = Vec::new();
        let mut look = Self {
            skin: Skin::take(&mut t, &mut faults),
            events: Events::take(&mut t, &mut faults),
            ..Self::default()
        };
        let skins = Reader {
            t: &mut t,
            faults: &mut faults,
        }
        .list("skins");
        for skin in skins.into_iter().flatten() {
            let mut own = Vec::new();
            let saved = match skin {
                Value::Table(mut t) => {
                    let name = match t.remove("name") {
                        Some(Value::Text(name)) => skin_name(&name),
                        _ => None,
                    };
                    name.map(|name| (name, Skin::take(&mut t, &mut own)))
                }
                _ => None,
            };
            match saved {
                Some((name, skin)) if look.at(&name).is_none() => {
                    if !look.keep(&name, skin) {
                        own.push("skins".into());
                    }
                }
                _ => own.push("skins".into()),
            }
            if !own.is_empty() {
                faults.push("skins".into());
            }
        }
        // Keys of a newer version, or typing errors
        faults.extend(t.into_keys().take(20));
        faults.sort();
        faults.dedup();
        look.faults = faults;
        look
    }

    /// Every key that is in the file, with a value that says nothing about the user.
    pub fn disclosed(&self) -> Vec<(&'static str, String)> {
        const KEYS: [&str; 25] = [
            "look.accent",
            "look.dark_background",
            "look.dark_panel",
            "look.dark_text",
            "look.density",
            "look.event",
            "look.event_for_season",
            "look.events_asked",
            "look.events_by_themselves",
            "look.events_move",
            "look.events_offered",
            "look.font",
            "look.hemisphere",
            "look.icons",
            "look.light_background",
            "look.light_panel",
            "look.light_text",
            "look.mode",
            "look.palette",
            "look.playback_bar",
            "look.rounding",
            "look.side_bar",
            "look.skins",
            "look.text_size",
            "look.timeline",
        ];
        let table = self.table();
        KEYS.into_iter()
            .filter_map(|key| {
                let value = table.get(key.strip_prefix("look.")?)?;
                let shown = match value {
                    Value::Text(t) if t.starts_with(SYSTEM_FONT) => "of the system".into(),
                    Value::Text(t) => t.clone(),
                    Value::Whole(n) => n.to_string(),
                    Value::Yes(yes) => yes.to_string(),
                    Value::List(list) => format!("{} on the list", list.len()),
                    _ => "?".into(),
                };
                Some((key, shown))
            })
            .collect()
    }
}

impl Serialize for Look {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.table().serialize(s)
    }
}

impl<'de> Deserialize<'de> for Look {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(match Value::deserialize(d)? {
            Value::Table(t) => Self::read(t),
            _ => Self {
                faults: vec!["look".into()],
                ..Self::default()
            },
        })
    }
}

impl Serialize for Skin {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.table().serialize(s)
    }
}

pub type Table = BTreeMap<String, Value>;

/// Whatever stands in a file, before anybody checks it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Value {
    Yes(bool),
    Whole(i64),
    Part(f64),
    Text(String),
    List(Vec<Value>),
    Table(Table),
}

struct Reader<'a> {
    t: &'a mut Table,
    faults: &'a mut Vec<String>,
}

impl Reader<'_> {
    fn read<T>(&mut self, key: &str, to: &mut T, parse: impl FnOnce(Value) -> Option<T>) {
        if let Some(value) = self.t.remove(key) {
            match parse(value) {
                Some(value) => *to = value,
                None => self.faults.push(key.into()),
            }
        }
    }

    fn choice<T>(&mut self, key: &str, to: &mut T, parse: impl FnOnce(&str) -> Option<T>) {
        self.read(key, to, |v| match v {
            Value::Text(t) => parse(&t),
            _ => None,
        });
    }

    fn number(&mut self, key: &str, to: &mut u16, range: RangeInclusive<u16>) {
        self.read(key, to, |v| match v {
            Value::Whole(n) => u16::try_from(n).ok().filter(|n| range.contains(n)),
            _ => None,
        });
    }

    fn switch(&mut self, key: &str, to: &mut bool) {
        self.read(key, to, |v| match v {
            Value::Yes(yes) => Some(yes),
            _ => None,
        });
    }

    fn list(&mut self, key: &str) -> Option<Vec<Value>> {
        match self.t.remove(key)? {
            Value::List(list) => Some(list),
            _ => {
                self.faults.push(key.into());
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{color::READABLE, config::Settings};

    fn load(text: &str) -> Look {
        toml::from_str::<Settings>(text).unwrap().look
    }

    fn full() -> Look {
        let skin = Skin {
            mode: Mode::System,
            palette: Palette::Ocean,
            accent: Some(Rgb(0x123456)),
            dark: Own {
                background: Some(Rgb(1)),
                panel: Some(Rgb(2)),
                text: Some(Rgb(0xfffffe)),
            },
            light: Own {
                background: Some(Rgb(0xfffffd)),
                panel: Some(Rgb(0xfffffc)),
                text: Some(Rgb(3)),
            },
            font: "system:Segoe UI".into(),
            text_size: 120,
            side_bar: 90,
            playback_bar: 8,
            timeline: 130,
            rounding: 0,
            density: Density::Compact,
            icons: IconSet::Bold,
        };
        let mut look = Look {
            events: Events {
                theme: Some(Event::Winter),
                for_season: true,
                auto: true,
                offer: false,
                motion: false,
                hemisphere: Hemisphere::South,
                asked: vec!["winter-2026".into()],
            },
            ..Look::default()
        };
        assert!(look.keep("Mój \"skin\" 1", skin.clone()));
        assert!(look.keep("Zwykły", Skin::default()));
        look.skin = skin;
        look
    }

    #[test]
    fn nothing_changed_means_nothing_in_the_file() {
        let s = Settings::default();
        assert!(s.look.is_default());
        assert!(!toml::to_string_pretty(&s).unwrap().contains("look"));
        assert_eq!(load("[ui]\nlanguage = \"pl\"\n"), Look::default());
        assert_eq!(load("[look]\n"), Look::default());
    }

    #[test]
    fn everything_there_and_back() {
        let s = Settings {
            look: full(),
            ..Settings::default()
        };
        let text = toml::to_string_pretty(&s).unwrap();
        assert_eq!(toml::from_str::<Settings>(&text).unwrap(), s, "{text}");
    }

    #[test]
    fn a_damaged_value_gives_only_its_own_default() {
        let look = load(
            r##"
            [look]
            mode = "sideways"
            palette = "forest"
            accent = "violet"
            text_size = 1000
            side_bar = "wide"
            rounding = 1.5
            playback_bar = 6
            font = "system:../../x"
            events_move = "no"
            event = "winter"
            dark_text = 7
            strange = { a = 1 }
            "##,
        );
        assert_eq!(
            look.faults,
            [
                "accent",
                "dark_text",
                "events_move",
                "font",
                "mode",
                "rounding",
                "side_bar",
                "strange",
                "text_size",
            ]
        );
        let wanted = Skin {
            palette: Palette::Forest,
            playback_bar: 6,
            ..Skin::default()
        };
        assert_eq!(look.skin, wanted);
        assert_eq!(look.events.theme, Some(Event::Winter));
        assert!(look.events.motion);
        for text in ["look = 5", "look = []", "look = \"x\""] {
            let look = load(text);
            assert_eq!((look.skin, look.faults.len()), (Skin::default(), 1));
        }
    }

    #[test]
    fn a_damaged_saved_skin_does_not_take_the_others() {
        let look = load(
            r##"
            [[look.skins]]
            name = "Dobry"
            palette = "rose"
            [[look.skins]]
            palette = "rose"
            [[look.skins]]
            name = "Pół"
            palette = "?"
            mode = "light"
            [[look.skins]]
            name = "dobry"
            [[look.skins]]
            name = "   "
            "##,
        );
        let names: Vec<_> = look.saved.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["Dobry", "Pół"]);
        assert_eq!(look.saved[1].skin.mode, Mode::Light);
        assert_eq!(look.faults, ["skins"]);
        let many: String = (0..60)
            .map(|i| format!("[[look.skins]]\nname = \"n{i}\"\n"))
            .collect();
        let look = load(&many);
        assert_eq!((look.saved.len(), look.faults.len()), (MOST_SKINS, 1));
    }

    #[test]
    fn names_of_skins() {
        assert_eq!(skin_name("  Mój   skin\n"), Some("Mój skin".into()));
        for bad in ["", "  ", "a\u{202e}b", "a\u{0}b", &"x".repeat(41)] {
            assert_eq!(skin_name(bad), None, "{bad:?}");
        }
        let mut look = Look::default();
        look.keep("Noc", Skin::default());
        assert_eq!(look.free_name("Dzień"), "Dzień");
        assert_eq!(look.free_name("noc"), "noc 2");
        look.keep("noc 2", Skin::default());
        assert_eq!(look.free_name("Noc"), "Noc 3");
        let long = "x".repeat(40);
        look.keep(&long, Skin::default());
        assert_eq!(look.free_name(&long).chars().count(), 40);
        assert!(!look.rename("Noc", "NOC 2"));
        assert!(look.rename("Noc", "NOC"));
        assert!(!look.rename("not here", "x"));
        look.delete("noc");
        assert_eq!(look.saved.len(), 2);
    }

    #[test]
    fn every_palette_is_readable_in_both_modes() {
        for palette in Palette::ALL {
            for light in [false, true] {
                let base = palette.base(light);
                assert_eq!(base.background.is_light(), light, "{palette:?}");
                assert!(base.contrast() >= 12.0, "{palette:?} {light}");
                assert!(!base.accent.is_alarming(), "{palette:?} {light}");
                assert_eq!(base.repaired(), base);
            }
        }
    }

    #[test]
    fn a_background_alone_brings_its_panels_and_text() {
        for background in [0xfff0c0, 0x203040, 0x808080, 0x000000, 0xffffff] {
            let mut skin = Skin::default();
            skin.dark.background = Some(Rgb(background));
            let base = skin.base(false);
            assert!(base.contrast() >= READABLE, "{background:06x} {base:?}");
            assert_eq!(skin.base(true), Palette::Violet.base(true));
        }
    }

    #[test]
    fn a_repair_changes_only_what_it_has_to() {
        let mut skin = Skin::default();
        skin.dark.text = Some(Rgb(0x303030));
        assert!(skin.base(false).contrast() < READABLE);
        skin.repair(false);
        assert!(skin.base(false).contrast() >= READABLE);
        assert_eq!((skin.dark.background, skin.dark.panel), (None, None));
        let good = skin.clone();
        skin.repair(false);
        skin.repair(true);
        assert_eq!(skin, good);
    }

    #[test]
    fn a_strange_file_is_refused_with_the_key() {
        let strict = |text: &str| Skin::strict(toml::from_str(text).unwrap());
        assert_eq!(strict("").unwrap(), Skin::default());
        assert_eq!(strict("palette = \"rose\"").unwrap().palette, Palette::Rose);
        for (text, key) in [
            ("script = \"x\"", "script"),
            ("mode = 1", "mode"),
            ("side_bar = 5000", "side_bar"),
            ("side_bar = -1", "side_bar"),
            ("text_size = 99999999999", "text_size"),
            ("font = \"C:\\\\x.ttf\"", "font"),
            ("font = \"system:\\\\\\\\server\\\\x\"", "font"),
            ("accent = \"url(x)\"", "accent"),
            ("event = \"winter\"", "event"),
        ] {
            assert_eq!(strict(text), Err(key.into()), "{text}");
        }
    }

    #[test]
    fn a_theme_is_proposed_once_in_a_season() {
        let (winter, next) = ((Event::Winter, 2026), (Event::Winter, 2027));
        let new_year = (Event::NewYear, 2026);
        let mut e = Events::default();
        assert_eq!(e.current(Some(winter)), None, "never by itself");
        assert_eq!(e.to_offer(Some(winter)), Some(Event::Winter));
        assert_eq!(e.to_offer(None), None);
        e.answer(winter, false);
        assert_eq!((e.to_offer(Some(winter)), e.theme), (None, None));
        assert_eq!(e.to_offer(Some(new_year)), Some(Event::NewYear));
        assert_eq!(e.to_offer(Some(next)), Some(Event::Winter));
        // Accepted: only for this time.
        e.answer(next, true);
        assert_eq!(e.current(Some(next)), Some(Event::Winter));
        assert_eq!(e.current(Some((Event::Spring, 2028))), None);
        // Chosen by hand: until it is changed.
        let by_hand = Events {
            theme: Some(Event::Winter),
            ..Events::default()
        };
        assert_eq!(by_hand.current(None), Some(Event::Winter));
        assert_eq!(by_hand.to_offer(Some(new_year)), None);
        let auto = Events {
            auto: true,
            ..Events::default()
        };
        assert_eq!(auto.current(Some(winter)), Some(Event::Winter));
        assert_eq!(
            (auto.current(None), auto.to_offer(Some(winter))),
            (None, None)
        );
        let quiet = Events {
            offer: false,
            ..Events::default()
        };
        assert_eq!(quiet.to_offer(Some(winter)), None);
        for year in 0..100 {
            e.answer((Event::Summer, year), false);
        }
        assert_eq!(e.asked.len(), MOST_ASKED);
    }

    #[test]
    fn a_report_has_no_names() {
        let shown = full().disclosed();
        assert_eq!(shown.len(), full().table().len());
        let text = format!("{shown:?}");
        assert!(!text.contains("Segoe") && !text.contains("skin\\") && !text.contains("Zwyk"));
        assert!(shown.contains(&("look.skins", "2 on the list".into())));
        assert!(shown.contains(&("look.font", "of the system".into())));
        assert!(Look::default().disclosed().is_empty());
    }
}
