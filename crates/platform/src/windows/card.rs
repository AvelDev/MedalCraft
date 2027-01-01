//! The picture of a message: a small card drawn into memory with GDI+, which every Windows
//! has. The corners are transparent, so the window that shows it needs no shape of its own.
use crate::{
    emblem::Emblem,
    overlay::{Message, Tone},
};
use ::windows::Win32::Graphics::GdiPlus::{self as gdip, *};
use ::windows::core::{HSTRING, PCWSTR, w};
use medalcraft_core::color::Rgb;
use std::{path::Path, ptr};

/// Sizes at 96 DPI.
const PADDING: f32 = 12.0;
const LOGO: f32 = 36.0;
const PICTURE: (f32, f32) = (78.0, 44.0);
const GAP: f32 = 13.0;
const TITLE: f32 = 15.0;
const DETAIL: f32 = 13.0;
const KEY: f32 = 12.0;
const DOT: f32 = 7.0;
const MAX_TEXT: f32 = 360.0;
const CORNER: f32 = 12.0;
/// How far the shadow goes, in steps of one pixel, and how dark it is next to the card.
const SHADOW: f32 = 10.0;
const SHADOW_DARK: f32 = 30.0;

/// The game shows through; the texts stay readable also above snow.
const CARD: u32 = 0xc813_1317;
const LINE: u32 = 0x2eff_ffff;
const TEXT: u32 = 0xffff_ffff;
const TEXT_2: u32 = 0xffd0_d0da;
const KEY_CARD: u32 = 0x24ff_ffff;

fn solid(color: Rgb) -> u32 {
    0xff00_0000 | color.0
}

fn dot(tone: Tone) -> u32 {
    match tone {
        Tone::Good => 0xff4a_de80,
        Tone::Bad => 0xffff_8f8f,
        Tone::Recording => 0xffef_4444,
    }
}

/// Premultiplied BGRA from the top left corner, as a layered window takes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    pub width: i32,
    pub height: i32,
    /// Around the card, on every side.
    pub shadow: i32,
    pub pixels: Vec<u32>,
}

/// GDI+ is there as long as this lives. Everything below needs it.
pub struct Library(usize);

impl Library {
    pub fn start() -> Option<Self> {
        let mut token = 0;
        let input = GdiplusStartupInput {
            GdiplusVersion: 1,
            ..Default::default()
        };
        // SAFETY: both structures are live; without a hook there is no output.
        let status = unsafe { GdiplusStartup(&mut token, &input, ptr::null_mut()) };
        (status == gdip::Ok).then_some(Self(token))
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        // SAFETY: the token comes from a successful start, and every object of the drawing
        // functions is gone before they return.
        unsafe { GdiplusShutdown(self.0) }
    }
}

/// Owner of one GDI+ object. A null one is harmless: the calls refuse it.
struct Object<T>(*mut T, unsafe fn(*mut T) -> Status);

impl<T> Object<T> {
    fn new(delete: unsafe fn(*mut T) -> Status, make: impl FnOnce(*mut *mut T) -> Status) -> Self {
        let mut object = ptr::null_mut();
        if make(&mut object) != gdip::Ok {
            object = ptr::null_mut();
        }
        Self(object, delete)
    }
}

impl<T> Drop for Object<T> {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: made by GDI+, owned only here and deleted by its own function.
            unsafe { (self.1)(self.0) };
        }
    }
}

type Corner = [(f32, f32); 3];
/// The logo (`apps/desktop/ui/logo.svg`, 32 x 32): rounded corners joined by lines.
const BADGE: [Corner; 6] = [
    [(6.0, 7.0), (6.0, 5.4), (7.37, 6.22)],
    [(15.04, 10.82), (16.0, 11.4), (16.96, 10.82)],
    [(24.63, 6.22), (26.0, 5.4), (26.0, 7.0)],
    [(26.0, 18.8), (26.0, 20.4), (24.63, 21.22)],
    [(17.37, 25.58), (16.0, 26.4), (14.63, 25.58)],
    [(7.37, 21.22), (6.0, 20.4), (6.0, 18.8)],
];
const PLAY: [Corner; 3] = [
    [(13.0, 13.5), (13.0, 12.3), (14.04, 12.91)],
    [(20.16, 16.49), (21.2, 17.1), (20.16, 17.71)],
    [(14.04, 21.29), (13.0, 21.9), (13.0, 20.7)],
];

/// Whether the first letter belongs to a script written from right to left.
fn right_to_left(text: &str) -> bool {
    let first = text.chars().find(|c| c.is_alphabetic());
    first.is_some_and(|c| matches!(c, '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{feff}'))
}

/// The font Windows itself uses for scripts that Segoe UI lacks. Left alone, GDI+ mixes
/// several fonts in one word.
fn font_of_script(text: &str) -> Option<PCWSTR> {
    let has = |from, to| text.chars().any(|c| (from..=to).contains(&c));
    if has('\u{e00}', '\u{e7f}') {
        Some(w!("Leelawadee UI"))
    } else if has('\u{3040}', '\u{30ff}') {
        Some(w!("Yu Gothic UI"))
    } else if has('\u{ac00}', '\u{d7a3}') {
        Some(w!("Malgun Gothic"))
    } else if has('\u{4e00}', '\u{9fff}') {
        Some(w!("Microsoft YaHei UI"))
    } else {
        None
    }
}

struct Font(Object<GpFont>);

impl Font {
    fn new(size: f32, name: PCWSTR, style: FontStyle) -> Self {
        // SAFETY: the names are static; the font keeps what it needs of its family.
        unsafe {
            let family = Object::new(GdipDeleteFontFamily, |f| {
                GdipCreateFontFamilyFromName(name, ptr::null_mut(), f)
            });
            Self(Object::new(GdipDeleteFont, |f| {
                GdipCreateFont(family.0, size, style.0, UnitPixel, f)
            }))
        }
    }

    /// The font of the script, or Segoe UI where Windows came without it.
    fn of(script: Option<PCWSTR>, size: f32, strong: bool) -> Self {
        let style = if strong {
            FontStyleBold
        } else {
            FontStyleRegular
        };
        let own = script.map(|name| Self::new(size, name, style));
        own.filter(|f| !f.0.0.is_null()).unwrap_or_else(|| {
            let name = if strong {
                w!("Segoe UI Semibold")
            } else {
                w!("Segoe UI")
            };
            Self::new(size, name, FontStyleRegular)
        })
    }
}

struct Canvas {
    graphics: Object<GpGraphics>,
    format: Object<GpStringFormat>,
    // Declared last: the graphics must go before the picture it draws on.
    _bitmap: Object<GpBitmap>,
}

unsafe fn dispose_bitmap(bitmap: *mut GpBitmap) -> Status {
    // SAFETY: a bitmap is an image; the caller owns it.
    unsafe { GdipDisposeImage(bitmap.cast()) }
}

/// PixelFormat32bppPARGB
const PREMULTIPLIED: i32 = 0xe200b;

impl Canvas {
    /// `pixels` must stay where they are until the canvas is dropped.
    fn new(pixels: &mut [u32], width: i32, height: i32) -> Self {
        assert_eq!(pixels.len(), (width * height) as usize);
        // SAFETY: the picture lies over `pixels`, whose size was checked above; the only
        // user, `draw`, keeps them longer than the canvas.
        unsafe {
            let bitmap = Object::new(dispose_bitmap, |b| {
                let start = Some(pixels.as_mut_ptr().cast_const().cast());
                GdipCreateBitmapFromScan0(width, height, width * 4, PREMULTIPLIED, start, b)
            });
            let graphics = Object::new(GdipDeleteGraphics, |g| {
                GdipGetImageGraphicsContext(bitmap.0.cast(), g)
            });
            GdipSetSmoothingMode(graphics.0, SmoothingModeAntiAlias);
            GdipSetPixelOffsetMode(graphics.0, PixelOffsetModeHighQuality);
            GdipSetInterpolationMode(graphics.0, InterpolationModeHighQualityBicubic);
            GdipSetTextRenderingHint(graphics.0, TextRenderingHintAntiAliasGridFit);
            let mut shared = ptr::null_mut();
            GdipStringFormatGetGenericTypographic(&mut shared);
            let format = Object::new(GdipDeleteStringFormat, |f| GdipCloneStringFormat(shared, f));
            GdipSetStringFormatTrimming(format.0, StringTrimmingEllipsisCharacter);
            Self {
                graphics,
                format,
                _bitmap: bitmap,
            }
        }
    }

    fn brush(color: u32) -> Object<GpBrush> {
        // SAFETY: a solid brush is a brush, and both are deleted by the same function.
        Object::new(GdipDeleteBrush, |b| unsafe {
            GdipCreateSolidFill(color, b.cast())
        })
    }

    fn path() -> Object<GpPath> {
        // SAFETY: only plain values are passed.
        Object::new(GdipDeletePath, |p| unsafe {
            GdipCreatePath(FillModeAlternate, p)
        })
    }

    fn rounded(x: f32, y: f32, width: f32, height: f32, radius: f32) -> Object<GpPath> {
        let path = Self::path();
        let d = radius * 2.0;
        let (right, bottom) = (x + width - d, y + height - d);
        // SAFETY: the path is live for all calls.
        unsafe {
            GdipAddPathArc(path.0, x, y, d, d, 180.0, 90.0);
            GdipAddPathArc(path.0, right, y, d, d, 270.0, 90.0);
            GdipAddPathArc(path.0, right, bottom, d, d, 0.0, 90.0);
            GdipAddPathArc(path.0, x, bottom, d, d, 90.0, 90.0);
            GdipClosePathFigure(path.0);
        }
        path
    }

    fn fill(&self, path: &Object<GpPath>, color: u32) {
        let brush = Self::brush(color);
        // SAFETY: all objects are live; null ones are refused.
        unsafe { GdipFillPath(self.graphics.0, brush.0, path.0) };
    }

    fn outline(&self, path: &Object<GpPath>, color: u32, width: f32) {
        // SAFETY: as in `fill`.
        unsafe {
            let pen = Object::new(GdipDeletePen, |p| {
                GdipCreatePen1(color, width, UnitPixel, p)
            });
            GdipDrawPath(self.graphics.0, pen.0, path.0);
        }
    }

    fn circle(&self, x: f32, y: f32, size: f32, color: u32) {
        let brush = Self::brush(color);
        // SAFETY: as in `fill`.
        unsafe { GdipFillEllipse(self.graphics.0, brush.0, x, y, size, size) };
    }

    fn logo(&self, logo: Emblem, x: f32, y: f32, size: f32) {
        self.fill(
            &Self::rounded(x, y, size, size, size / 4.0),
            solid(logo.tile),
        );
        let path = Self::path();
        let at = |(px, py): (f32, f32)| (x + px * size / 32.0, y + py * size / 32.0);
        for figure in [&BADGE[..], &PLAY[..]] {
            for corner in figure {
                let [from, bend, to] = corner.map(at);
                // The same curve with two control points instead of one.
                let towards = |end: (f32, f32)| {
                    (
                        end.0 + (bend.0 - end.0) * 2.0 / 3.0,
                        end.1 + (bend.1 - end.1) * 2.0 / 3.0,
                    )
                };
                let (a, b) = (towards(from), towards(to));
                // SAFETY: the path is live; GDI+ joins the pieces of a figure with lines.
                unsafe {
                    GdipAddPathBezier(path.0, from.0, from.1, a.0, a.1, b.0, b.1, to.0, to.1);
                }
            }
            // SAFETY: as above.
            unsafe { GdipClosePathFigure(path.0) };
        }
        self.fill(&path, solid(logo.sign));
    }

    /// Fills the area and cuts what does not fit. False when there is no such picture.
    fn picture(&self, file: &Path, x: f32, y: f32, (width, height): (f32, f32), r: f32) -> bool {
        let name = HSTRING::from(file);
        // SAFETY: the name outlives the call; every object is live while it is used.
        unsafe {
            let image = Object::new(GdipDisposeImage, |i| GdipLoadImageFromFile(&name, i));
            let (mut w, mut h) = (0, 0);
            GdipGetImageWidth(image.0, &mut w);
            GdipGetImageHeight(image.0, &mut h);
            if w == 0 || h == 0 {
                return false;
            }
            let (w, h) = (w as f32, h as f32);
            let scale = (width / w).max(height / h);
            let (cut_w, cut_h) = (width / scale, height / scale);
            let area = Self::rounded(x, y, width, height, r);
            GdipSetClipPath(self.graphics.0, area.0, CombineModeReplace);
            let status = GdipDrawImageRectRect(
                self.graphics.0,
                image.0,
                x,
                y,
                width,
                height,
                (w - cut_w) / 2.0,
                (h - cut_h) / 2.0,
                cut_w,
                cut_h,
                UnitPixel,
                ptr::null(),
                0,
                ptr::null_mut(),
            );
            GdipResetClip(self.graphics.0);
            status == gdip::Ok
        }
    }

    /// Arabic keeps its own order of words, but starts where every other text does:
    /// the far side of a line that runs to the left is the left one.
    fn direct(&self, text: &str) {
        let (flags, side) = if right_to_left(text) {
            let flags = StringFormatFlagsNoWrap.0 | StringFormatFlagsDirectionRightToLeft.0;
            (flags, StringAlignmentFar)
        } else {
            (StringFormatFlagsNoWrap.0, StringAlignmentNear)
        };
        // SAFETY: the format is live and only plain values are passed.
        unsafe {
            GdipSetStringFormatFlags(self.format.0, flags);
            GdipSetStringFormatAlign(self.format.0, side);
        }
    }

    /// Width and height of a line.
    fn measure(&self, text: &str, font: &Font) -> (f32, f32) {
        self.direct(text);
        let text = HSTRING::from(text);
        let mut size = RectF::default();
        let room = RectF::default();
        // SAFETY: the text and the structures outlive the call; nobody asks for the counts.
        unsafe {
            GdipMeasureString(
                self.graphics.0,
                &text,
                text.len() as i32,
                font.0.0,
                &room,
                self.format.0,
                &mut size,
                ptr::null_mut(),
                ptr::null_mut(),
            );
        }
        (size.Width.ceil(), size.Height)
    }

    /// One line in the middle of a row, with an ellipsis where the width ends.
    fn text(&self, text: &str, font: &Font, color: u32, row: RectF) {
        let height = self.measure(text, font).1;
        let area = RectF {
            Y: row.Y + (row.Height - height) / 2.0,
            Height: height + 1.0,
            ..row
        };
        let text = HSTRING::from(text);
        let brush = Self::brush(color);
        // SAFETY: as in `measure`.
        unsafe {
            GdipDrawString(
                self.graphics.0,
                &text,
                text.len() as i32,
                font.0.0,
                &area,
                self.format.0,
                brush.0,
            );
        }
    }
}

/// `_library` proves that GDI+ was started.
pub fn draw(_library: &Library, message: &Message, scale: f32) -> Card {
    let px = |v: f32| (v * scale).round();
    // One font for both lines: a line of the two may have no kana of its own.
    let script = font_of_script(&message.detail).or_else(|| font_of_script(&message.title));
    let title = Font::of(script, px(TITLE), true);
    let detail = Font::of(script, px(DETAIL), false);
    let key_font = Font::of(None, px(KEY), true);

    let mut one = [0u32];
    let ruler = Canvas::new(&mut one, 1, 1);
    // The key with its frame, then the gap after it.
    let cap = message.key.as_deref();
    let cap = cap.map(|k| (k, ruler.measure(k, &key_font).0 + px(14.0)));
    let before = px(DOT) + px(7.0) + cap.map_or(0.0, |(_, width)| width + px(7.0));
    let title_width = ruler.measure(&message.title, &title).0;
    let detail_width = before + ruler.measure(&message.detail, &detail).0;
    // A little more: an ellipsis must not come from rounding.
    let text_width = title_width.max(detail_width).min(px(MAX_TEXT)) + 2.0;
    drop(ruler);

    let picture = message.picture.as_deref().filter(|p| p.is_file());
    let mark = match picture {
        Some(_) => (px(PICTURE.0), px(PICTURE.1)),
        None => (px(LOGO), px(LOGO)),
    };
    let shadow = px(SHADOW);
    let inside = px(PADDING) + mark.0 + px(GAP) + text_width + px(PADDING + 4.0);
    let width = inside + 2.0 * shadow;
    let height = px(PICTURE.1) + 2.0 * (px(PADDING) + shadow);
    let mut card = Card {
        width: width as i32,
        height: height as i32,
        shadow: shadow as i32,
        pixels: vec![0; width as usize * height as usize],
    };
    let canvas = Canvas::new(&mut card.pixels, card.width, card.height);

    let line = px(1.0).max(1.0);
    let half = line / 2.0;
    // Rings around the card, never under it, where they would show through.
    for step in 0..shadow as i32 {
        let far = step as f32 + 0.5;
        let fades = 1.0 - (step as f32 + 0.5) / shadow;
        let alpha = (SHADOW_DARK * fades * fades).round() as u32;
        let from = shadow - far;
        let (wide, high) = (width - 2.0 * from, height - 2.0 * from);
        let ring = Canvas::rounded(from, from, wide, high, px(CORNER) + far);
        canvas.outline(&ring, alpha << 24, 1.0);
    }
    let around = 2.0 * shadow;
    let shape = Canvas::rounded(shadow, shadow, inside, height - around, px(CORNER));
    canvas.fill(&shape, CARD);
    // Inside the shape, so the edge is as light on every background.
    let edge = Canvas::rounded(
        shadow + half,
        shadow + half,
        inside - line,
        height - around - line,
        px(CORNER) - half,
    );
    canvas.outline(&edge, LINE, line);

    let left = shadow + px(PADDING);
    let top = ((height - mark.1) / 2.0).round();
    if !picture.is_some_and(|p| canvas.picture(p, left, top, mark, px(6.0))) {
        let size = px(LOGO);
        let middle = left + (mark.0 - size) / 2.0;
        canvas.logo(message.logo, middle, ((height - size) / 2.0).round(), size);
    }

    let x = left + mark.0 + px(GAP);
    let row = px(23.0);
    let area = |x: f32, y: f32, width: f32, height: f32| RectF {
        X: x,
        Y: y,
        Width: width,
        Height: height,
    };
    let first = ((height - 2.0 * row) / 2.0).round();
    canvas.text(
        &message.title,
        &title,
        TEXT,
        area(x, first, text_width, row),
    );
    let second = first + row;
    let size = px(DOT);
    canvas.circle(x, second + (row - size) / 2.0, size, dot(message.tone));
    if let Some((key, cap)) = cap {
        let tall = px(19.0);
        let (cap_x, cap_y) = (x + size + px(7.0), second + ((row - tall) / 2.0).round());
        let shape = Canvas::rounded(cap_x + 0.5, cap_y + 0.5, cap - 1.0, tall - 1.0, px(4.0));
        canvas.fill(&shape, KEY_CARD);
        canvas.text(
            key,
            &key_font,
            TEXT,
            area(cap_x + px(7.0), cap_y, cap, tall),
        );
    }
    let rest = area(x + before, second, text_width - before, row);
    canvas.text(&message.detail, &detail, TEXT_2, rest);
    drop(canvas);
    card
}

#[cfg(test)]
mod tests {
    use super::*;
    use medalcraft_core::config::OverlayPlace;
    use std::time::Duration;

    #[test]
    fn arabic_runs_to_the_left() {
        assert!(right_to_left("تم حفظ المقطع، 0:30"));
        assert!(!right_to_left("Clip saved, 0:30"));
        assert!(!right_to_left("ゲームを検出: Zone 9"));
        assert!(!right_to_left("0:30"));
    }

    fn message(title: &str, key: Option<&str>) -> Message {
        Message {
            title: title.into(),
            detail: "saves the last 30 s".into(),
            key: key.map(Into::into),
            tone: Tone::Recording,
            place: OverlayPlace::TopRight,
            logo: Emblem::default(),
            picture: None,
            shown: Duration::from_secs(3),
        }
    }

    fn count(card: &Card, color: u32) -> usize {
        card.pixels.iter().filter(|p| **p == color).count()
    }

    #[test]
    fn has_the_logo_the_dot_the_key_and_round_corners() {
        let library = Library::start().unwrap();
        let card = draw(&library, &message("Game detected: Żółw", Some("F8")), 1.0);
        assert_eq!(card.pixels.len(), (card.width * card.height) as usize);
        assert_eq!(card.pixels[0], 0);
        assert!(count(&card, solid(Emblem::default().tile)) > 500);
        assert!(count(&card, dot(Tone::Recording)) > 20);
        let light = card.pixels.iter().filter(|p| **p & 0xff > 0xd0).count();
        assert!(light > 200, "{light}");
        let without = draw(&library, &message("Game detected: Żółw", None), 1.0);
        assert!(without.width <= card.width);
    }

    /// Over a game with this colour.
    fn above(pixel: u32, game: [u8; 3]) -> [u8; 3] {
        let clear = 255 - (pixel >> 24);
        let mix = |shift: u32, game: u8| ((pixel >> shift) & 0xff) + u32::from(game) * clear / 255;
        let mixed = [mix(16, game[0]), mix(8, game[1]), mix(0, game[2])];
        mixed.map(|v| v.min(255) as u8)
    }

    #[test]
    fn the_game_shows_through_and_the_texts_can_still_be_read() {
        let light = |[r, g, b]: [u8; 3]| {
            let linear = |v: u8| (f32::from(v) / 255.0).powf(2.2);
            0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
        };
        let library = Library::start().unwrap();
        let card = draw(&library, &message("Game", None), 1.0);
        // Next to the right edge there is nothing but the card.
        let middle = card.width * card.height / 2 + card.width - card.shadow - 6;
        let body = card.pixels[middle as usize];
        assert_eq!(body >> 24, CARD >> 24);
        for game in [[255, 255, 255], [0, 0, 0], [240, 200, 90]] {
            let under = light(above(body, game));
            for text in [TEXT, TEXT_2] {
                let text = light(above(text, game));
                let contrast = (text + 0.05) / (under + 0.05);
                assert!(contrast > 5.0, "{game:?}: {contrast}");
            }
        }
        assert_ne!(above(body, [255; 3]), above(body, [0; 3]));
    }

    /// For people: files in the folder from `MEDALCRAFT_TEST_PICTURES`, if there is one.
    #[test]
    fn cards_for_people() {
        let Some(folder) = std::env::var_os("MEDALCRAFT_TEST_PICTURES") else {
            return;
        };
        let demo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/desktop/ui/demo");
        let library = Library::start().unwrap();
        let mut found = message("Game detected: Green Valley", Some("Ctrl+Shift+F8"));
        found.detail = "saves the last 30 s".into();
        let mut saved = message("Clip saved, 0:30", None);
        saved.detail = "Green Valley".into();
        saved.tone = Tone::Good;
        saved.picture = Some(demo.join("rdz-20.jpg"));
        let mut failed = message("The clip was not saved", None);
        failed.detail = "Details are in MedalCraft".into();
        failed.tone = Tone::Bad;
        for (name, file) in [("light", "rdz-08.jpg"), ("dark", "wie-02.jpg")] {
            for scale in [1.0, 1.4] {
                let game = image::open(demo.join(file)).unwrap();
                let (w, h) = ((560.0 * scale) as u32, (330.0 * scale) as u32);
                let mut game = game
                    .resize_to_fill(w, h, image::imageops::FilterType::Triangle)
                    .into_rgb8();
                if name == "light" {
                    game.pixels_mut()
                        .for_each(|p| p.0 = p.0.map(|v| 175 + v / 4));
                }
                let mut top = (14.0 * scale) as u32;
                for m in [&found, &saved, &failed] {
                    let card = draw(&library, m, scale);
                    let left = (w - card.width as u32) / 2;
                    for (i, pixel) in card.pixels.iter().enumerate() {
                        let (x, y) = (i as u32 % card.width as u32, i as u32 / card.width as u32);
                        let p = game.get_pixel_mut(left + x, top + y);
                        p.0 = above(*pixel, p.0);
                    }
                    top += card.height as u32 + (10.0 * scale) as u32;
                }
                let file = format!("messages-{name}-{}.png", (scale * 100.0) as u32);
                game.save(Path::new(&folder).join(file)).unwrap();
            }
        }
    }

    #[test]
    fn grows_with_the_scale_but_not_with_a_very_long_name() {
        let library = Library::start().unwrap();
        let short = draw(&library, &message("Game", None), 1.0);
        let large = draw(&library, &message("Game", None), 2.0);
        assert!((large.width - 2 * short.width).abs() < 12);
        assert_eq!(large.height, 2 * short.height);
        let long = "A very long name ".repeat(20);
        let long = draw(&library, &message(&long, None), 1.0);
        assert!(long.width < 480, "{}", long.width);
    }

    #[test]
    fn a_picture_of_the_clip_replaces_the_logo() {
        let library = Library::start().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("żółw.bmp");
        // 8 x 8 pixels in one colour.
        let mut bmp = b"BM".to_vec();
        for v in [
            54 + 256u32,
            0,
            54,
            40,
            8,
            8,
            1 | 32 << 16,
            0,
            256,
            0,
            0,
            0,
            0,
        ] {
            bmp.extend(v.to_le_bytes());
        }
        bmp.extend([0x10, 0xc0, 0x20, 0xff].repeat(64));
        std::fs::write(&file, bmp).unwrap();
        let mut m = message("Clip saved, 0:30", None);
        m.picture = Some(file.clone());
        let card = draw(&library, &m, 1.0);
        assert_eq!(count(&card, solid(Emblem::default().tile)), 0);
        // The resampling fades the edges of so small a picture.
        assert!(count(&card, 0xff20_c010) > 1500);
        // A file that is no picture, or is gone, leaves the logo.
        std::fs::write(&file, b"x").unwrap();
        assert!(count(&draw(&library, &m, 1.0), solid(Emblem::default().tile)) > 500);
        std::fs::remove_file(&file).unwrap();
        assert!(count(&draw(&library, &m, 1.0), solid(Emblem::default().tile)) > 500);
    }
}
