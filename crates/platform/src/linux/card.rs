//! The picture of a message on Linux: a small dark card that lets the game show through a
//! little. Drawn by the processor into memory, which X11 and Wayland both take.
use crate::overlay::{Message, Tone};
use cosmic_text::{
    Align, Attrs, Buffer, Color, Ellipsize, EllipsizeHeightLimit, Family, FontSystem, Metrics,
    Shaping, SwashCache, Weight, Wrap,
};
use std::path::Path;

/// Sizes on a monitor without scaling.
const PADDING: f32 = 12.0;
const LOGO: f32 = 40.0;
const PICTURE: (f32, f32) = (80.0, 45.0);
const GAP: f32 = 12.0;
const TITLE: f32 = 15.0;
const DETAIL: f32 = 13.0;
const KEY: f32 = 12.0;
const DOT: f32 = 8.0;
const MAX_TEXT: f32 = 360.0;
const CORNER: f32 = 12.0;

/// Red, green, blue and how much of it covers the game.
type Paint = [u8; 4];

const CARD: Paint = [0x14, 0x14, 0x18, 0xd9];
const LINE: Paint = [0xff, 0xff, 0xff, 0x24];
const TEXT: Paint = [0xf3, 0xf3, 0xf6, 0xff];
const TEXT_2: Paint = [0xc4, 0xc4, 0xce, 0xff];
const KEY_CARD: Paint = [0xff, 0xff, 0xff, 0x24];

fn dot(tone: Tone) -> Paint {
    match tone {
        Tone::Good => [0x4a, 0xde, 0x80, 0xff],
        Tone::Bad => [0xff, 0x8f, 0x8f, 0xff],
        Tone::Recording => [0xef, 0x44, 0x44, 0xff],
    }
}

/// Premultiplied BGRA from the top left corner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

#[derive(Clone, Copy)]
struct Area {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

impl Card {
    fn new(width: f32, height: f32) -> Self {
        let (width, height) = (width as u32, height as u32);
        Self {
            width,
            height,
            pixels: vec![0; (width * height * 4) as usize],
        }
    }

    /// Lays a colour over a pixel; `cover` is the part of the pixel that it takes.
    fn mix(&mut self, x: i32, y: i32, [r, g, b, a]: Paint, cover: f32) {
        let inside = (0..self.width as i32).contains(&x) && (0..self.height as i32).contains(&y);
        let part = f32::from(a) / 255.0 * cover;
        if !inside || part <= 0.0 {
            return;
        }
        let at = ((y as u32 * self.width + x as u32) * 4) as usize;
        for (old, new) in self.pixels[at..at + 4].iter_mut().zip([b, g, r, 255]) {
            *old = (f32::from(*old) * (1.0 - part) + f32::from(new) * part).round() as u8;
        }
    }

    /// `colour` gives the paint of every pixel of a rounded rectangle.
    fn fill(&mut self, a: Area, radius: f32, colour: impl Fn(i32, i32) -> Paint) {
        for y in a.y.floor() as i32..(a.y + a.height).ceil() as i32 {
            for x in a.x.floor() as i32..(a.x + a.width).ceil() as i32 {
                let cover = (0.5 - distance(x, y, a, radius)).clamp(0.0, 1.0);
                self.mix(x, y, colour(x, y), cover);
            }
        }
    }

    fn outline(&mut self, a: Area, radius: f32, width: f32, paint: Paint) {
        for y in 0..self.height as i32 {
            for x in 0..self.width as i32 {
                let far = (distance(x, y, a, radius) + width / 2.0).abs();
                let cover = (width / 2.0 + 0.5 - far).clamp(0.0, 1.0);
                self.mix(x, y, paint, cover);
            }
        }
    }

    /// Fills the area and cuts what does not fit.
    fn picture(&mut self, picture: &image::DynamicImage, a: Area, radius: f32) {
        let (width, height) = (a.width as u32, a.height as u32);
        let filter = image::imageops::FilterType::CatmullRom;
        let small = picture.resize_to_fill(width, height, filter).into_rgba8();
        let (left, top) = (a.x as i32, a.y as i32);
        self.fill(a, radius, |x, y| {
            let (x, y) = ((x - left) as u32, (y - top) as u32);
            small.get_pixel_checked(x, y).map_or([0; 4], |p| p.0)
        });
    }
}

/// From the middle of a pixel to the edge of a rounded rectangle; negative inside.
fn distance(x: i32, y: i32, a: Area, radius: f32) -> f32 {
    let half = (a.width / 2.0, a.height / 2.0);
    let dx = (x as f32 + 0.5 - a.x - half.0).abs() - half.0 + radius;
    let dy = (y as f32 + 0.5 - a.y - half.1).abs() - half.1 + radius;
    dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - radius
}

/// Fonts of the system. Reading their list takes a while, so there is one for all messages.
pub struct Painter {
    fonts: FontSystem,
    glyphs: SwashCache,
}

struct Line {
    text: Buffer,
    width: f32,
    height: f32,
}

impl Default for Painter {
    fn default() -> Self {
        Self {
            fonts: FontSystem::new(),
            glyphs: SwashCache::new(),
        }
    }
}

impl Painter {
    /// One line, with an ellipsis where the width ends.
    fn line(&mut self, text: &str, size: f32, strong: bool, room: f32) -> Line {
        let height = (size * 1.35).round();
        let mut buffer = Buffer::new(&mut self.fonts, Metrics::new(size, height));
        buffer.set_wrap(Wrap::None);
        buffer.set_ellipsize(Ellipsize::End(EllipsizeHeightLimit::Lines(1)));
        let weight = if strong { Weight::BOLD } else { Weight::NORMAL };
        let attributes = Attrs::new().family(Family::SansSerif).weight(weight);
        // A name of a game may have a line break.
        let text = text.replace(char::is_control, " ");
        // Without a width the text is only measured. A text written from right to left then
        // gets its own width, so that it starts where every other does.
        let mut width = 0.0f32;
        for given in [None, Some(())] {
            buffer.set_size(given.map(|()| width.min(room)), None);
            let (shaping, side) = (Shaping::Advanced, Some(Align::Left));
            buffer.set_text(&text, &attributes, shaping, side);
            buffer.shape_until_scroll(&mut self.fonts, false);
            if given.is_none() {
                let widths = buffer.layout_runs().map(|r| r.line_w);
                // A little more: an ellipsis must not come from rounding.
                width = widths.fold(0.0, f32::max).ceil() + 1.0;
            }
        }
        Line {
            text: buffer,
            width: width.min(room),
            height,
        }
    }

    /// In the middle of a row.
    fn write(&mut self, card: &mut Card, line: &mut Line, x: f32, row: (f32, f32), paint: Paint) {
        let (x, y) = (
            x as i32,
            (row.0 + (row.1 - line.height) / 2.0).round() as i32,
        );
        let [r, g, b, a] = paint;
        let color = Color::rgba(r, g, b, a);
        let draw = |px: i32, py: i32, w: u32, h: u32, c: Color| {
            for dy in 0..h as i32 {
                for dx in 0..w as i32 {
                    card.mix(x + px + dx, y + py + dy, c.as_rgba(), 1.0);
                }
            }
        };
        line.text
            .draw(&mut self.fonts, &mut self.glyphs, color, draw);
    }

    pub fn draw(&mut self, message: &Message, scale: f32) -> Card {
        let px = |v: f32| (v * scale).round();
        let room = px(MAX_TEXT);
        let mut title = self.line(&message.title, px(TITLE), true, room);
        let cap = message.key.as_deref();
        let mut cap = cap.map(|k| self.line(k, px(KEY), true, room / 2.0));
        let cap_width = cap.as_ref().map_or(0.0, |c| c.width + px(14.0));
        let gap = px(7.0);
        let before = px(DOT) + gap + cap.as_ref().map_or(0.0, |_| cap_width + gap);
        let mut detail = self.line(&message.detail, px(DETAIL), false, room - before);
        let text_width = title.width.max(before + detail.width);

        let picture = message.picture.as_deref().and_then(open);
        let mark = match picture {
            Some(_) => (px(PICTURE.0), px(PICTURE.1)),
            None => (px(LOGO), px(LOGO)),
        };
        let width = px(PADDING) + mark.0 + px(GAP) + text_width + px(PADDING + 4.0);
        let height = px(PICTURE.1) + 2.0 * px(PADDING);
        let mut card = Card::new(width, height);
        let whole = Area {
            x: 0.0,
            y: 0.0,
            width,
            height,
        };
        card.fill(whole, px(CORNER), |_, _| CARD);
        card.outline(whole, px(CORNER), scale.max(1.0), LINE);
        let place = Area {
            x: px(PADDING),
            y: ((height - mark.1) / 2.0).round(),
            width: mark.0,
            height: mark.1,
        };
        match &picture {
            Some(p) => card.picture(p, place, px(6.0)),
            None => {
                let logo = message.logo.draw(mark.0 as u32);
                let logo = image::RgbaImage::from_raw(logo.width, logo.height, logo.rgba);
                if let Some(logo) = logo {
                    card.picture(&logo.into(), place, 0.0);
                }
            }
        }

        // Two rows with the same distance to both edges.
        let left = px(PADDING) + mark.0 + px(GAP);
        let (first, second) = (
            (px(PADDING), px(22.0)),
            (height - px(PADDING + 22.0), px(22.0)),
        );
        self.write(&mut card, &mut title, left, first, TEXT);
        let round = Area {
            x: left,
            y: (second.0 + (second.1 - px(DOT)) / 2.0).round(),
            width: px(DOT),
            height: px(DOT),
        };
        card.fill(round, px(DOT) / 2.0, |_, _| dot(message.tone));
        if let Some(cap) = &mut cap {
            let frame = Area {
                x: left + px(DOT) + gap,
                y: second.0 + px(1.0),
                width: cap_width,
                height: px(20.0),
            };
            card.fill(frame, px(5.0), |_, _| KEY_CARD);
            self.write(&mut card, cap, frame.x + px(7.0), second, TEXT);
        }
        self.write(&mut card, &mut detail, left + before, second, TEXT_2);
        card
    }
}

fn open(file: &Path) -> Option<image::DynamicImage> {
    image::open(file)
        .inspect_err(|e| tracing::debug!(error = %e, "no picture for the message"))
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emblem::Emblem;
    use medalcraft_core::config::OverlayPlace;
    use std::time::Duration;

    fn message(title: &str, detail: &str) -> Message {
        Message {
            title: title.into(),
            detail: detail.into(),
            key: Some("F8".into()),
            tone: Tone::Recording,
            place: OverlayPlace::TopRight,
            logo: Emblem::default(),
            picture: None,
            shown: Duration::ZERO,
        }
    }

    fn pixel(card: &Card, x: u32, y: u32) -> [u8; 4] {
        let at = ((y * card.width + x) * 4) as usize;
        card.pixels[at..at + 4].try_into().unwrap()
    }

    #[test]
    fn lets_the_game_show_through() {
        let mut painter = Painter::default();
        let card = painter.draw(&message("Game detected", "saves the last 30 s"), 1.0);
        assert_eq!(card.pixels.len(), (card.width * card.height * 4) as usize);
        assert_eq!(pixel(&card, 0, 0), [0; 4], "a round corner");
        let middle = pixel(&card, card.width / 2, 4);
        assert_eq!(middle[3], CARD[3]);
        // Premultiplied: no colour is brighter than its cover.
        let mut all = card.pixels.as_chunks::<4>().0.iter();
        assert!(all.all(|p| p[..3].iter().all(|c| *c <= p[3])));
        if let Some(folder) = std::env::var_os("MEDALCRAFT_TEST_PICTURES") {
            let folder = std::path::PathBuf::from(folder);
            let texts = [
                ("Game detected: Żółw", "saves the last 30 s"),
                ("تم حفظ المقطع", "المدة 30 ثانية"),
                ("クリップを保存しました", "ゲーム"),
                (
                    "Recording: A game with a very long name that does not fit here",
                    "saves",
                ),
            ];
            for (i, (title, detail)) in texts.into_iter().enumerate() {
                let card = painter.draw(&message(title, detail), 2.0);
                let mut pixels = card.pixels.clone();
                pixels
                    .as_chunks_mut::<4>()
                    .0
                    .iter_mut()
                    .for_each(|p| p.swap(0, 2));
                let picture = image::RgbaImage::from_raw(card.width, card.height, pixels);
                picture
                    .unwrap()
                    .save(folder.join(format!("card{i}.png")))
                    .unwrap();
            }
        }
    }

    #[test]
    fn a_long_text_does_not_make_it_wider_than_the_screen() {
        let mut painter = Painter::default();
        let long = "a long name ".repeat(40);
        for scale in [1.0, 1.5, 2.0] {
            let card = painter.draw(&message(&long, &long), scale);
            assert!(card.width as f32 <= 460.0 * scale, "{}", card.width);
        }
    }
}
