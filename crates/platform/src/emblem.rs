//! The logo in the colours of the skin, drawn here because no file could wait for every
//! accent: the icon of the windows, of the notification area, of the shortcuts and of the
//! messages above a game. The shape comes from `logo.svg`, the only place where it is written.
use medalcraft_core::{
    color::{Rgb, WHITE},
    library::Icon,
};
use std::f32::consts::{FRAC_PI_2, TAU};

const LOGO: &str = include_str!("../../../apps/desktop/ui/logo.svg");
/// Of `logo.svg`, and the corners of its tile.
const SIDE: f32 = 32.0;
const CORNER: f32 = 8.0;
const DARK: Rgb = Rgb(0x0f_0f12);
/// Lines of one pixel that are measured; across them the measure is exact.
const FINE: usize = 16;
/// The notification area gets one size, and the system makes the others.
const TRAY: u32 = 32;

type Point = (f32, f32);
type Shape = Vec<Point>;

/// The colours of the logo.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Emblem {
    pub tile: Rgb,
    pub sign: Rgb,
}

impl Default for Emblem {
    fn default() -> Self {
        Self {
            tile: Rgb(0x6d_28d9),
            sign: WHITE,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayState {
    Idle,
    Recording,
    Error,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayPaint {
    Color(Emblem),
    /// The sign alone, dark on a light panel and white on a dark one.
    Mono {
        light_panel: bool,
    },
}

/// Closed shapes of the path. Only what the logo uses: absolute M, L, Q and Z.
fn sign() -> Vec<Shape> {
    let path = LOGO.split_once(" d=\"").map_or("", |(_, rest)| rest);
    let path = path.split('"').next().unwrap_or_default();
    let mut shapes: Vec<Shape> = Vec::new();
    let mut rest = path;
    while let Some(command) = rest.chars().next() {
        rest = &rest[command.len_utf8()..];
        let end = rest.find(char::is_alphabetic).unwrap_or(rest.len());
        let numbers = rest[..end].split([' ', ',']).filter_map(|n| n.parse().ok());
        let numbers: Vec<f32> = numbers.collect();
        rest = &rest[end..];
        let points: Vec<Point> = numbers
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| (p[0], p[1]))
            .collect();
        if command == 'M' {
            shapes.push(Vec::new());
        }
        let Some(shape) = shapes.last_mut() else {
            break;
        };
        match command {
            'Q' => {
                for [bend, to] in points.as_chunks::<2>().0 {
                    let from = shape.last().copied().unwrap_or(*bend);
                    shape.extend((1..=12).map(|i| {
                        let t = i as f32 / 12.0;
                        let mix = |a: f32, b: f32, c: f32| {
                            (1.0 - t).powi(2) * a + 2.0 * t * (1.0 - t) * b + t * t * c
                        };
                        (mix(from.0, bend.0, to.0), mix(from.1, bend.1, to.1))
                    }));
                }
            }
            _ => shape.extend(points),
        }
    }
    shapes
}

fn rounded(x: f32, y: f32, width: f32, height: f32, radius: f32) -> Shape {
    let (right, bottom) = (x + width - radius, y + height - radius);
    let corners = [
        (right, bottom),
        (x + radius, bottom),
        (x + radius, y + radius),
        (right, y + radius),
    ];
    let mut shape = Vec::new();
    for (i, (cx, cy)) in corners.into_iter().enumerate() {
        shape.extend((0..=16).map(|step| {
            let angle = (i as f32 + step as f32 / 16.0) * FRAC_PI_2;
            (cx + radius * angle.cos(), cy + radius * angle.sin())
        }));
    }
    shape
}

fn disc((x, y): Point, radius: f32) -> Shape {
    let angles = (0..64).map(|i| i as f32 / 64.0 * TAU);
    angles
        .map(|a| (x + radius * a.cos(), y + radius * a.sin()))
        .collect()
}

fn scaled(shapes: &[Shape], change: impl Fn(Point) -> Point) -> Vec<Shape> {
    let all = shapes.iter();
    all.map(|s| s.iter().map(|p| change(*p)).collect())
        .collect()
}

/// Left and right edge.
fn width_of(shape: &Shape) -> (f32, f32) {
    let x = shape.iter().map(|p| p.0);
    (
        x.clone().fold(f32::MAX, f32::min),
        x.fold(f32::MIN, f32::max),
    )
}

/// Moves `x` so that the upright edges fall on whole pixels, and what is between them follows.
fn sharp(x: f32, edges: &[f32], unit: f32) -> f32 {
    for pair in edges.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if (a..=b).contains(&x) && a < b {
            let (to_a, to_b) = ((a * unit).round(), (b * unit).round());
            return (to_a + (x - a) / (b - a) * (to_b - to_a)) / unit;
        }
    }
    x
}

/// Pixels with colours multiplied by their cover.
struct Canvas {
    size: usize,
    /// Pixels for one unit of the shapes
    unit: f32,
    pixels: Vec<[f32; 4]>,
}

impl Canvas {
    fn new(size: u32) -> Self {
        let size = size as usize;
        Self {
            size,
            unit: size as f32 / SIDE,
            pixels: vec![[0.0; 4]; size * size],
        }
    }

    /// How much of every pixel lies inside; a shape inside another one is a hole.
    fn cover(&self, shapes: &[Shape]) -> Vec<f32> {
        let mut cover = vec![0.0; self.pixels.len()];
        let mut crossings: Vec<f32> = Vec::new();
        for line in 0..self.size * FINE {
            let y = (line as f32 + 0.5) / FINE as f32 / self.unit;
            crossings.clear();
            for shape in shapes {
                let next = shape.iter().cycle().skip(1);
                for (a, b) in shape.iter().zip(next) {
                    if (a.1 <= y) != (b.1 <= y) {
                        crossings.push((a.0 + (y - a.1) / (b.1 - a.1) * (b.0 - a.0)) * self.unit);
                    }
                }
            }
            crossings.sort_by(f32::total_cmp);
            let row = line / FINE * self.size;
            for [from, to] in crossings.as_chunks::<2>().0 {
                let (from, to) = (from.max(0.0), to.min(self.size as f32));
                for x in from as usize..(to.ceil().max(0.0) as usize).min(self.size) {
                    let part = to.min(x as f32 + 1.0) - from.max(x as f32);
                    cover[row + x] += part.max(0.0) / FINE as f32;
                }
            }
        }
        cover
    }

    fn fill(&mut self, shapes: &[Shape], color: Rgb) {
        let [r, g, b] = color.parts().map(|v| f32::from(v) / 255.0);
        let cover = self.cover(shapes);
        for (pixel, part) in self.pixels.iter_mut().zip(cover) {
            for (old, new) in pixel.iter_mut().zip([r, g, b, 1.0]) {
                *old = *old * (1.0 - part) + new * part;
            }
        }
    }

    fn clear(&mut self, shapes: &[Shape]) {
        let cover = self.cover(shapes);
        for (pixel, part) in self.pixels.iter_mut().zip(cover) {
            *pixel = pixel.map(|v| v * (1.0 - part));
        }
    }

    fn icon(self) -> Icon {
        let byte = |v: f32| (v * 255.0).round().clamp(0.0, 255.0) as u8;
        let straight = |[r, g, b, a]: [f32; 4]| {
            let whole = a.max(1.0 / 512.0);
            [byte(r / whole), byte(g / whole), byte(b / whole), byte(a)]
        };
        Icon {
            width: self.size as u32,
            height: self.size as u32,
            rgba: self.pixels.into_iter().flat_map(straight).collect(),
        }
    }
}

impl Emblem {
    /// The sign on its tile. Small sizes are made for their pixels, as in `make.py`.
    pub fn draw(self, size: u32) -> Icon {
        let mut canvas = Canvas::new(size.max(1));
        let mut shapes = sign();
        if let [outer, hole] = &mut shapes[..] {
            if size <= 20 {
                // Here the badge around the triangle would be thinner than a pixel.
                let (left, right) = width_of(hole);
                let turned: Shape = hole.iter().map(|p| (p.1, p.0)).collect();
                let (top, bottom) = width_of(&turned);
                let (x, y) = ((left + right) / 2.0, (top + bottom) / 2.0);
                for p in hole.iter_mut() {
                    *p = (x + (p.0 - x) * 0.88, y + (p.1 - y) * 0.88);
                }
            }
            if size <= 24 {
                let ((left, right), (from, _)) = (width_of(outer), width_of(hole));
                // The point of the triangle is no edge.
                let edges = [0.0, left, from, right, SIDE];
                shapes = scaled(&shapes, |(x, y)| (sharp(x, &edges, canvas.unit), y));
            }
        }
        canvas.fill(&[rounded(0.0, 0.0, SIDE, SIDE, CORNER)], self.tile);
        canvas.fill(&shapes, self.sign);
        canvas.icon()
    }

    pub fn svg(self) -> String {
        LOGO.replace("#6D28D9", &self.tile.to_string())
            .replace("#fff", &self.sign.to_string())
    }

    /// A file with every size that Windows asks for.
    pub fn ico(self) -> image::ImageResult<Vec<u8>> {
        use image::{ExtendedColorType, codecs::ico};
        let sizes = [16, 20, 24, 32, 40, 48, 64, 256];
        let frame = |size| {
            let icon = self.draw(size);
            ico::IcoFrame::as_png(&icon.rgba, size, size, ExtendedColorType::Rgba8)
        };
        let frames: Vec<_> = sizes.into_iter().map(frame).collect::<Result<_, _>>()?;
        let mut file = Vec::new();
        ico::IcoEncoder::new(&mut file).encode_images(&frames)?;
        Ok(file)
    }
}

/// Gives the logo of the shortcuts and of the menu of applications these colours. `folder` is
/// for files of the program. It takes a moment and needs a thread of its own; the last wish
/// of several wins.
pub fn dress_shortcuts(folder: &std::path::Path, emblem: Emblem) {
    use std::sync::{Mutex, PoisonError};
    static WISH: Mutex<Option<Emblem>> = Mutex::new(None);
    static WORK: Mutex<()> = Mutex::new(());
    *WISH.lock().unwrap_or_else(PoisonError::into_inner) = Some(emblem);
    let _work = WORK.lock().unwrap_or_else(PoisonError::into_inner);
    let wish = WISH.lock().unwrap_or_else(PoisonError::into_inner).take();
    let Some(emblem) = wish else { return };
    #[cfg(all(target_os = "windows", feature = "windows-native"))]
    let done = crate::windows::shortcut::set_icon(folder, emblem);
    #[cfg(all(target_os = "linux", feature = "linux-native"))]
    let done = crate::linux::menu::set_icon(emblem);
    #[cfg(not(any(
        all(target_os = "linux", feature = "linux-native"),
        all(target_os = "windows", feature = "windows-native")
    )))]
    let done = std::io::Result::Ok(());
    if let Err(e) = done {
        tracing::warn!(error = %e, "the shortcuts keep their icon");
    }
    let _ = (folder, emblem);
}

/// The icon of the notification area.
pub fn tray(state: TrayState, paint: TrayPaint) -> Icon {
    match paint {
        TrayPaint::Color(emblem) => tray_in_color(state, emblem),
        TrayPaint::Mono { light_panel } => tray_in_mono(state, light_panel),
    }
}

/// The badge without the triangle, which the mark of the state would cut in half.
fn tray_in_color(state: TrayState, emblem: Emblem) -> Icon {
    let mut canvas = Canvas::new(TRAY);
    canvas.fill(&[rounded(0.0, 0.0, SIDE, SIDE, CORNER)], emblem.tile);
    canvas.fill(&sign()[..1], emblem.sign);
    let middle = (22.75, 22.75);
    match state {
        TrayState::Error => {
            let corners: [Point; 3] = [(22.0, 11.5), (31.0, 31.0), (13.0, 31.0)];
            // A dark frame around the triangle
            for (i, from) in corners.into_iter().enumerate() {
                let to = corners[(i + 1) % 3];
                let length = (to.0 - from.0).hypot(to.1 - from.1);
                let side = (
                    (to.1 - from.1) / length * 2.0,
                    (from.0 - to.0) / length * 2.0,
                );
                let line = vec![
                    (from.0 + side.0, from.1 + side.1),
                    (to.0 + side.0, to.1 + side.1),
                    (to.0 - side.0, to.1 - side.1),
                    (from.0 - side.0, from.1 - side.1),
                ];
                canvas.fill(&[line], DARK);
                canvas.fill(&[disc(from, 2.0)], DARK);
            }
            canvas.fill(&[corners.to_vec()], Rgb(0xfb_bf24));
            canvas.fill(&[rounded(21.0, 18.0, 2.0, 7.0, 1.0)], DARK);
            canvas.fill(&[disc((22.0, 27.8), 1.2)], DARK);
        }
        TrayState::Recording => {
            canvas.fill(&[disc(middle, 10.5)], DARK);
            canvas.fill(&[disc(middle, 9.0)], Rgb(0xef_4444));
        }
        TrayState::Idle => {
            canvas.fill(&[disc(middle, 10.5)], DARK);
            canvas.fill(&[disc(middle, 9.0)], Rgb(0xd4_d4dc));
            canvas.fill(&[disc(middle, 5.0)], Rgb(0x3f_3f46));
        }
    }
    canvas.icon()
}

/// Without the tile the sign takes its place, and only the dot has a colour.
fn tray_in_mono(state: TrayState, light_panel: bool) -> Icon {
    let mut canvas = Canvas::new(TRAY);
    let middle = SIDE / 2.0;
    let mut shapes = sign();
    if state != TrayState::Idle {
        // The dot would cut the triangle in half.
        shapes.truncate(1);
    }
    let sign = scaled(&shapes, |(x, y)| {
        (middle + (x - middle) * 1.45, middle + (y - middle) * 1.45)
    });
    canvas.fill(&sign, if light_panel { DARK } else { WHITE });
    let place = (24.0, 24.0);
    let color = match state {
        TrayState::Idle => return canvas.icon(),
        TrayState::Recording => Rgb(0xef_4444),
        TrayState::Error if light_panel => Rgb(0xd9_7706),
        TrayState::Error => Rgb(0xfb_bf24),
    };
    canvas.clear(&[disc(place, 10.0)]);
    canvas.fill(&[disc(place, 8.0)], color);
    if state == TrayState::Error {
        canvas.fill(&[rounded(22.75, 18.5, 2.5, 6.5, 1.25)], DARK);
        canvas.fill(&[disc((24.0, 27.9), 1.4)], DARK);
    }
    canvas.icon()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixel(icon: &Icon, x: u32, y: u32) -> [u8; 4] {
        let at = ((y * icon.width + x) * 4) as usize;
        icon.rgba[at..at + 4].try_into().unwrap()
    }

    /// `MEDALCRAFT_TEST_PICTURES` = a folder for looking at them.
    fn keep(name: &str, icon: &Icon) {
        if let Some(folder) = std::env::var_os("MEDALCRAFT_TEST_PICTURES") {
            let picture = image::RgbaImage::from_raw(icon.width, icon.height, icon.rgba.clone());
            let file = std::path::PathBuf::from(folder).join(format!("{name}.png"));
            picture.unwrap().save(file).unwrap();
        }
    }

    #[test]
    fn draws_the_same_logo_as_the_files() {
        let file = include_bytes!("../../../assets/icon/medalcraft-512.png");
        let file = image::load_from_memory(file).unwrap().into_rgba8();
        let drawn = Emblem::default().draw(512);
        assert_eq!(drawn.rgba.len(), file.as_raw().len());
        let pairs = drawn.rgba.iter().zip(file.as_raw());
        let far = pairs.filter(|(a, b)| a.abs_diff(**b) > 40).count();
        assert!(far < 512, "{far}");
        for size in [16, 20, 24, 32, 48] {
            keep(&format!("logo-{size}"), &Emblem::default().draw(size));
        }
    }

    #[test]
    fn takes_the_colours_everywhere() {
        let emblem = Emblem {
            tile: Rgb(0xfa_cc15),
            sign: DARK,
        };
        let icon = emblem.draw(64);
        assert_eq!(pixel(&icon, 0, 0)[3], 0, "a round corner");
        assert_eq!(pixel(&icon, 4, 32), [0xfa, 0xcc, 0x15, 255]);
        assert_eq!(pixel(&icon, 16, 32), [0x0f, 0x0f, 0x12, 255]);
        let svg = emblem.svg();
        assert!(svg.contains("#facc15") && svg.contains("#0f0f12"), "{svg}");
        assert!(!svg.contains("#6D28D9") && !svg.contains("#fff"), "{svg}");
        let file = image::load_from_memory(&emblem.ico().unwrap()).unwrap();
        assert_eq!((file.width(), file.height()), (256, 256));
    }

    #[test]
    fn the_tray_tells_the_state_in_every_paint() {
        let paints = [
            ("color", TrayPaint::Color(Emblem::default())),
            ("dark", TrayPaint::Mono { light_panel: false }),
            ("light", TrayPaint::Mono { light_panel: true }),
        ];
        for (name, paint) in paints {
            let states = [TrayState::Idle, TrayState::Recording, TrayState::Error];
            let icons = states.map(|s| tray(s, paint));
            assert!(icons[0] != icons[1] && icons[1] != icons[2] && icons[0] != icons[2]);
            for (state, icon) in states.iter().zip(&icons) {
                keep(&format!("tray-{name}-{state:?}"), icon);
            }
        }
        for light_panel in [false, true] {
            let idle = tray(TrayState::Idle, TrayPaint::Mono { light_panel });
            let ink = if light_panel { DARK } else { WHITE }.parts();
            let seen = idle.rgba.as_chunks::<4>().0.iter().filter(|p| p[3] > 0);
            let near = |p: &[u8; 4]| p[..3].iter().zip(ink).all(|(a, b)| a.abs_diff(b) <= 2);
            assert!(seen.clone().count() > 300 && seen.clone().all(near));
        }
    }
}
