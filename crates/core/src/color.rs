//! Colours of the interface: contrast as in WCAG 2, and every shade computed from the few
//! colours that somebody chose, so that any sane choice stays readable.
use std::fmt;

/// `0xRRGGBB`
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rgb(pub u32);

pub const WHITE: Rgb = Rgb(0xff_ffff);
pub const BLACK: Rgb = Rgb(0);
/// Of a text against what is behind it, WCAG AA.
pub const READABLE: f32 = 4.5;
/// Of a shape, such as the frame of the focus.
pub const VISIBLE: f32 = 3.0;

impl fmt::Display for Rgb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{:06x}", self.0)
    }
}

impl fmt::Debug for Rgb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl Rgb {
    /// `#a1b2c3`, `#abc`, also without the `#`.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let digits = text.strip_prefix('#').unwrap_or(text);
        if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let number = u32::from_str_radix(digits, 16).ok()?;
        match digits.len() {
            6 => Some(Self(number)),
            3 => {
                let [r, g, b] = [number >> 8 & 15, number >> 4 & 15, number & 15].map(|d| d * 17);
                Some(Self(r << 16 | g << 8 | b))
            }
            _ => None,
        }
    }

    pub fn parts(self) -> [u8; 3] {
        let [_, r, g, b] = self.0.to_be_bytes();
        [r, g, b]
    }

    fn of(parts: [f32; 3]) -> Self {
        let [r, g, b] = parts.map(|v| v.round().clamp(0.0, 255.0) as u8);
        Self(u32::from_be_bytes([0, r, g, b]))
    }

    /// `part` of `other`, 0..=1.
    pub fn mix(self, other: Self, part: f32) -> Self {
        let (a, b) = (self.parts(), other.parts());
        Self::of(std::array::from_fn(|i| {
            f32::from(a[i]) + (f32::from(b[i]) - f32::from(a[i])) * part
        }))
    }

    /// Relative luminance, 0..=1.
    pub fn luminance(self) -> f32 {
        let [r, g, b] = self.parts().map(|v| {
            let v = f32::from(v) / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    /// 1..=21
    pub fn contrast(self, other: Self) -> f32 {
        let (a, b) = (self.luminance(), other.luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// Dark text is easier to read on it than light text.
    pub fn is_light(self) -> bool {
        self.contrast(BLACK) > self.contrast(WHITE)
    }

    /// Hue in degrees, saturation and value 0..=1.
    pub fn hsv(self) -> (f32, f32, f32) {
        let [r, g, b] = self.parts().map(|v| f32::from(v) / 255.0);
        let (max, min) = (r.max(g).max(b), r.min(g).min(b));
        let range = max - min;
        let hue = if range == 0.0 {
            0.0
        } else if max == r {
            60.0 * ((g - b) / range).rem_euclid(6.0)
        } else if max == g {
            60.0 * ((b - r) / range + 2.0)
        } else {
            60.0 * ((r - g) / range + 4.0)
        };
        (hue, if max == 0.0 { 0.0 } else { range / max }, max)
    }

    pub fn from_hsv(hue: f32, saturation: f32, value: f32) -> Self {
        let (s, v) = (saturation.clamp(0.0, 1.0), value.clamp(0.0, 1.0));
        let part = |n: f32| {
            let k = (n + hue.rem_euclid(360.0) / 60.0).rem_euclid(6.0);
            255.0 * (v - v * s * k.min(4.0 - k).clamp(0.0, 1.0))
        };
        Self::of([part(5.0), part(3.0), part(1.0)])
    }

    /// Looks like the red that means recording and deleting.
    pub fn is_alarming(self) -> bool {
        let (hue, saturation, value) = self.hsv();
        !(12.0..=345.0).contains(&hue) && saturation > 0.55 && value > 0.45
    }

    fn worst(self, behind: &[Self]) -> f32 {
        behind
            .iter()
            .map(|b| self.contrast(*b))
            .fold(f32::INFINITY, f32::min)
    }

    /// The nearest colour that stands out from all of `behind`, or the best one there is.
    pub fn readable(self, behind: &[Self], wanted: f32) -> Self {
        if self.worst(behind) >= wanted {
            return self;
        }
        let to = if WHITE.worst(behind) >= BLACK.worst(behind) {
            WHITE
        } else {
            BLACK
        };
        let steps = (1..=50).map(|i| self.mix(to, i as f32 / 50.0));
        let mut steps = steps.skip_while(|c| c.worst(behind) < wanted);
        steps.next().unwrap_or(to)
    }
}

/// The colours that somebody chooses; the rest follows from them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Base {
    pub background: Rgb,
    pub panel: Rgb,
    pub text: Rgb,
    pub accent: Rgb,
    /// Lines that can be seen by everybody
    pub strong: bool,
}

/// Every colour of the interface that depends on the skin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Colors {
    pub light: bool,
    pub bg: Rgb,
    /// Around the view: the bars and the window
    pub shell: Rgb,
    /// The list next to a view
    pub panel: Rgb,
    pub card: Rgb,
    pub up: Rgb,
    pub up2: Rgb,
    /// Behind pictures of others that would not be seen on `bg`
    pub plate: Rgb,
    pub line: Rgb,
    pub line2: Rgb,
    pub tx: Rgb,
    pub tx2: Rgb,
    pub tx3: Rgb,
    /// On `tx`, next to a name in `bg`
    pub on_tx: Rgb,
    pub pri: Rgb,
    pub pri_h: Rgb,
    /// On `pri` and `pri_h`
    pub on_pri: Rgb,
    /// Longer texts there
    pub on_pri_tx: Rgb,
    pub pri_tx: Rgb,
    pub pri_bg: Rgb,
    /// Under `tx`, for blocks that are not chosen
    pub pri_dim: Rgb,
    pub focus: Rgb,
    /// Knobs of the sliders, and of a switch that is off
    pub knob: Rgb,
    pub knob_off: Rgb,
    /// Lines over the timeline
    pub head: Rgb,
    pub rec: Rgb,
    pub bad: Rgb,
    pub bad_bg: Rgb,
    pub bad_h: Rgb,
    pub bad_line: Rgb,
    pub ok: Rgb,
    pub warn: Rgb,
}

/// The look from before the skins. Whoever changes nothing keeps exactly these.
pub const DARK: Colors = Colors {
    light: false,
    bg: Rgb(0x0f0f12),
    shell: Rgb(0x131317),
    panel: Rgb(0x17171c),
    card: Rgb(0x18181d),
    up: Rgb(0x202027),
    up2: Rgb(0x2a2a33),
    plate: Rgb(0xdcdce4),
    line: Rgb(0x26262d),
    line2: Rgb(0x393943),
    tx: Rgb(0xf3f3f6),
    tx2: Rgb(0xb4b4c0),
    tx3: Rgb(0x92929f),
    on_tx: Rgb(0x4b4b57),
    pri: Rgb(0x6d28d9),
    pri_h: Rgb(0x7c3aed),
    on_pri: WHITE,
    on_pri_tx: Rgb(0xf3f3f6),
    pri_tx: Rgb(0xc4b0fb),
    pri_bg: Rgb(0x241a3d),
    pri_dim: Rgb(0x3b2a63),
    focus: Rgb(0xa78bfa),
    knob: WHITE,
    knob_off: WHITE,
    head: WHITE,
    rec: Rgb(0xef4444),
    bad: Rgb(0xff8f8f),
    bad_bg: Rgb(0x3a1b20),
    bad_h: Rgb(0x4a2229),
    bad_line: Rgb(0x6b2f37),
    ok: Rgb(0x4ade80),
    warn: Rgb(0xfbbf24),
};

/// The light counterpart, drawn by hand: white cards on a cool grey, with stronger lines
/// where the dark one tells the layers apart by their brightness.
pub const LIGHT: Colors = Colors {
    light: true,
    bg: Rgb(0xf6f6f9),
    shell: Rgb(0xeaeaf0),
    panel: Rgb(0xf0f0f5),
    card: Rgb(0xffffff),
    up: Rgb(0xe9e9ef),
    up2: Rgb(0xdadae3),
    plate: Rgb(0x2a2a33),
    line: Rgb(0xdcdce4),
    line2: Rgb(0xbdbdca),
    tx: Rgb(0x18181d),
    tx2: Rgb(0x474754),
    tx3: Rgb(0x565663),
    on_tx: Rgb(0xc4c4d0),
    pri: Rgb(0x6d28d9),
    pri_h: Rgb(0x5b21b6),
    on_pri: WHITE,
    on_pri_tx: WHITE,
    pri_tx: Rgb(0x5b21b6),
    pri_bg: Rgb(0xe6dcfb),
    pri_dim: Rgb(0xd3c2f7),
    focus: Rgb(0x7c3aed),
    knob: Rgb(0x6d28d9),
    knob_off: Rgb(0x6b6b79),
    head: Rgb(0x18181d),
    rec: Rgb(0xd92626),
    bad: Rgb(0xa8201a),
    bad_bg: Rgb(0xfbe1e1),
    bad_h: Rgb(0xf5cccc),
    bad_line: Rgb(0xdb9a9a),
    ok: Rgb(0x136a33),
    warn: Rgb(0x7d4b00),
};

impl Colors {
    /// What a text can lie on.
    fn surfaces(&self) -> [Rgb; 6] {
        [
            self.bg, self.shell, self.panel, self.card, self.up, self.up2,
        ]
    }

    /// Greys and the signs in one tone with the background; the accent comes later.
    fn neutral(b: &Base) -> Self {
        let light = b.background.is_light();
        let from = if light { LIGHT } else { DARK };
        let towards = |part| b.panel.mix(b.text, part);
        let mut c = Self {
            light,
            bg: b.background,
            shell: match light {
                false => b.background.mix(b.panel, 0.4),
                true => b.background.mix(b.text, 0.05),
            },
            panel: match light {
                false => b.background.mix(b.panel, 0.85),
                true => b.background.mix(b.text, 0.025),
            },
            card: b.panel,
            up: towards(if light { 0.1 } else { 0.037 }),
            up2: towards(if light { 0.16 } else { 0.082 }),
            line: towards(match (b.strong, light) {
                (true, _) => 0.45,
                (_, true) => 0.15,
                _ => 0.064,
            }),
            line2: towards(match (b.strong, light) {
                (true, _) => 0.75,
                (_, true) => 0.29,
                _ => 0.15,
            }),
            tx: b.text,
            head: if light { b.text } else { WHITE },
            ..from
        };
        let all = c.surfaces();
        let quiet = if b.strong { 0.0 } else { 0.29 };
        c.tx2 = b.text.mix(b.panel, quiet).readable(&all, READABLE);
        c.tx3 = (b.text.mix(b.panel, quiet * 1.45)).readable(&all, READABLE);
        c.on_tx = b.background.mix(b.text, 0.26).readable(&[b.text], READABLE);
        c.knob_off = from.knob_off.readable(&[c.up2, c.card], VISIBLE);
        let alarm = Rgb(0xef4444);
        c.bad_bg = c.card.mix(alarm, if light { 0.14 } else { 0.16 });
        c.bad_h = c.card.mix(alarm, 0.24);
        c.bad_line = c.card.mix(alarm, 0.4);
        let mut behind = all.to_vec();
        behind.extend([c.bad_bg, c.bad_h]);
        c.rec = from.rec.readable(&all, VISIBLE);
        c.bad = from.bad.readable(&behind, READABLE);
        c.ok = from.ok.readable(&all, READABLE);
        c.warn = from.warn.readable(&all, READABLE);
        c
    }

    fn with_accent(mut self, accent: Rgb) -> Self {
        // A button has to be seen, whatever colour it has.
        self.pri = accent.readable(&[self.bg, self.card, self.up], 1.7);
        let dark_text = Rgb(0x101014);
        self.on_pri = [WHITE, dark_text, BLACK]
            .into_iter()
            .find(|c| c.contrast(self.pri) >= READABLE)
            .unwrap_or(BLACK);
        self.on_pri_tx = self.on_pri;
        let shades = if self.light {
            [BLACK, WHITE]
        } else {
            [WHITE, BLACK]
        };
        self.pri_h = shades
            .into_iter()
            .map(|to| self.pri.mix(to, 0.14))
            .find(|c| self.on_pri.contrast(*c) >= READABLE)
            .unwrap_or(self.pri);
        // Less of a bright one, so that the texts on it stay readable.
        let most = if self.light { 0.14 } else { 0.22 };
        self.pri_bg = (0..8)
            .map(|i| self.bg.mix(self.pri, most * (1.0 - i as f32 / 8.0)))
            .find(|c| self.tx2.contrast(*c) >= READABLE)
            .unwrap_or(self.bg);
        let mut behind = self.surfaces().to_vec();
        behind.push(self.pri_bg);
        self.tx3 = self.tx3.readable(&behind, READABLE);
        let toned = if self.light {
            self.pri.mix(BLACK, 0.12)
        } else {
            self.pri.mix(WHITE, 0.55)
        };
        self.pri_tx = toned.readable(&behind, READABLE);
        let bright = if self.light {
            self.pri
        } else {
            self.pri.mix(WHITE, 0.35)
        };
        self.focus = bright.readable(&behind, VISIBLE);
        self.knob = if self.light { self.focus } else { WHITE };
        self.pri_dim = (0..=8)
            .map(|i| self.pri.mix(self.bg, 0.5 + i as f32 / 16.0))
            .find(|c| self.tx.contrast(*c) >= READABLE)
            .unwrap_or(self.bg);
        self
    }

    pub fn of(base: &Base) -> Self {
        // The two drawn by hand, exactly; another accent changes only what is violet.
        for own in [DARK, LIGHT] {
            if (base.background, base.panel, base.text) == (own.bg, own.card, own.tx)
                && !base.strong
            {
                return if base.accent == own.pri {
                    own
                } else {
                    own.with_accent(base.accent)
                };
            }
        }
        Self::neutral(base).with_accent(base.accent)
    }
}

impl Base {
    pub const fn from(c: &Colors) -> Self {
        Self {
            background: c.bg,
            panel: c.card,
            text: c.tx,
            accent: c.pri,
            strong: false,
        }
    }

    /// The worst contrast of the text with what is behind it.
    pub fn contrast(&self) -> f32 {
        self.text.worst(&[self.background, self.panel])
    }

    /// The same colours with the smallest change that makes the text readable. Between a
    /// dark and a light surface no text is, so the panel gives way.
    pub fn repaired(mut self) -> Self {
        let behind = |b: &Self| [b.background, b.panel];
        self.text = self.text.readable(&behind(&self), READABLE);
        if self.contrast() < READABLE {
            let to = if self.background.is_light() {
                WHITE
            } else {
                BLACK
            };
            let text = self
                .text
                .readable(&[self.background, self.background.mix(to, 0.1)], 7.0);
            let steps = (0..=20).map(|i| self.panel.mix(self.background, i as f32 / 20.0));
            self.panel = steps
                .into_iter()
                .find(|p| text.contrast(*p) >= READABLE)
                .unwrap_or(self.background);
            self.text = text;
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_colours_written_by_people() {
        for (text, wanted) in [
            ("#6d28d9", Some(0x6d28d9)),
            (" 6D28D9 ", Some(0x6d28d9)),
            ("#fa0", Some(0xffaa00)),
            ("", None),
            ("#", None),
            ("#12345", None),
            ("#1234567", None),
            ("+12345", None),
            ("#ggg", None),
            ("ąść", None),
        ] {
            assert_eq!(Rgb::parse(text), wanted.map(Rgb), "{text}");
        }
        assert_eq!(Rgb(0x0000ff).to_string(), "#0000ff");
    }

    #[test]
    fn contrast_as_in_wcag() {
        assert!((WHITE.contrast(BLACK) - 21.0).abs() < 0.01);
        assert!((Rgb(0x777777).contrast(WHITE) - 4.48).abs() < 0.01);
        assert!((Rgb(0x767676).contrast(WHITE) - 4.54).abs() < 0.01);
        assert_eq!(WHITE.contrast(WHITE), 1.0);
    }

    #[test]
    fn hue_there_and_back() {
        for c in [
            0x6d28d9, 0xff0000, 0x00ff00, 0x0000ff, 0x123456, 0xfbbf24, 0, 0xffffff, 0x808080,
        ] {
            let (h, s, v) = Rgb(c).hsv();
            assert_eq!(Rgb::from_hsv(h, s, v), Rgb(c));
        }
        assert!(Rgb(0xef4444).is_alarming() && Rgb(0xd00030).is_alarming());
        for calm in [0x6d28d9, 0xf97316, 0xdb2777, 0x3a1b20, 0xffd6d6] {
            assert!(!Rgb(calm).is_alarming(), "{calm:06x}");
        }
    }

    /// Everything that is written on something in the interface.
    pub(crate) fn check(c: &Colors, name: &str) {
        let mut behind = c.surfaces().to_vec();
        behind.push(c.pri_bg);
        for b in &behind {
            for (what, text) in [
                ("tx", c.tx),
                ("tx2", c.tx2),
                ("tx3", c.tx3),
                ("pri_tx", c.pri_tx),
            ] {
                let got = text.contrast(*b);
                assert!(got >= READABLE, "{name}: {what} {text} on {b}: {got}");
            }
        }
        for (what, text, b) in [
            ("on_pri", c.on_pri, c.pri),
            ("on_pri", c.on_pri, c.pri_h),
            ("bad", c.bad, c.bad_bg),
            ("bad", c.bad, c.bad_h),
            ("bad", c.bad, c.up),
            ("ok", c.ok, c.up),
            ("warn", c.warn, c.up),
            ("warn", c.warn, c.bg),
            ("tx", c.tx, c.pri_dim),
            ("on_tx", c.on_tx, c.tx),
            ("on_pri_tx", c.on_pri_tx, c.pri),
        ] {
            let got = text.contrast(b);
            assert!(got >= READABLE, "{name}: {what} {text} on {b}: {got}");
        }
        for (what, shape, b) in [
            ("focus", c.focus, c.bg),
            ("focus", c.focus, c.card),
            ("focus", c.focus, c.up),
            ("rec", c.rec, c.shell),
            ("rec", c.rec, c.up),
            ("knob", c.knob, c.bg),
            ("knob_off", c.knob_off, c.up2),
        ] {
            let got = shape.contrast(b);
            assert!(got >= VISIBLE, "{name}: {what} {shape} on {b}: {got}");
        }
    }

    #[test]
    fn both_looks_drawn_by_hand_are_readable() {
        check(&DARK, "dark");
        check(&LIGHT, "light");
        assert_eq!(Colors::of(&Base::from(&DARK)), DARK);
        assert_eq!(Colors::of(&Base::from(&LIGHT)), LIGHT);
    }

    #[test]
    fn any_accent_gives_readable_shades() {
        for of in [DARK, LIGHT] {
            for hue in 0..36 {
                for (s, v) in [(1.0, 1.0), (0.5, 0.9), (0.9, 0.4), (0.0, 0.5), (0.2, 0.1)] {
                    let accent = Rgb::from_hsv(hue as f32 * 10.0, s, v);
                    let base = Base {
                        accent,
                        ..Base::from(&of)
                    };
                    let c = Colors::of(&base);
                    check(&c, &format!("{accent}"));
                    assert_eq!((c.bg, c.rec), (of.bg, of.rec));
                }
            }
            for accent in [WHITE, BLACK, of.bg, of.card] {
                let base = Base {
                    accent,
                    ..Base::from(&of)
                };
                check(&Colors::of(&base), &format!("{accent}"));
            }
        }
    }

    #[test]
    fn any_background_with_a_readable_text_works() {
        for (background, panel, text) in [
            (0x001020, 0x0a2038, 0xe0f0ff),
            (0x1d1a12, 0x2a2519, 0xf6ecd0),
            (0xfdf6e3, 0xfffbf0, 0x40382a),
            (0xffffff, 0xffffff, 0x000000),
            (0x000000, 0x000000, 0xffffff),
            (0xc8e6c9, 0xe8f5e9, 0x102010),
            (0x203a20, 0x2c4a2c, 0xf0fff0),
        ] {
            for accent in [0x2563eb, 0xf59e0b, 0x10b981, 0xffffff] {
                for strong in [false, true] {
                    let base = Base {
                        background: Rgb(background),
                        panel: Rgb(panel),
                        text: Rgb(text),
                        accent: Rgb(accent),
                        strong,
                    };
                    assert!(base.contrast() >= READABLE);
                    let c = Colors::of(&base);
                    check(&c, &format!("{base:?}"));
                    // The red stays red.
                    assert!(c.rec.hsv().1 > 0.4, "{}", c.rec);
                }
            }
        }
    }

    #[test]
    fn an_unreadable_choice_is_repaired() {
        let base = |background, panel, text| Base {
            background: Rgb(background),
            panel: Rgb(panel),
            text: Rgb(text),
            ..Base::from(&DARK)
        };
        let grey = base(0x202020, 0x303030, 0x606060);
        assert!(grey.contrast() < READABLE);
        let fixed = grey.repaired();
        assert!(fixed.contrast() >= READABLE);
        assert_eq!(
            (fixed.background, fixed.panel),
            (grey.background, grey.panel)
        );
        for bad in [
            base(0x000000, 0xffffff, 0x777777),
            base(0xffffff, 0x000000, 0x000000),
            base(0x777777, 0x888888, 0x808080),
            base(0xff0000, 0x00ff00, 0x0000ff),
        ] {
            let fixed = bad.repaired();
            assert!(fixed.contrast() >= READABLE, "{bad:?} {fixed:?}");
            assert_eq!(fixed.background, bad.background);
        }
        assert_eq!(Base::from(&LIGHT).repaired(), Base::from(&LIGHT));
    }
}
