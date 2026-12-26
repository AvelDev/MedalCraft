//! Drawing the part of a monitor that is recorded. A window covers the monitor and shows a
//! picture of it; everything here counts in the pixels of that monitor, so the scale of the
//! window and its place on the virtual screen do not matter.
use super::{RegionPicker, T, lang, with};
use medalcraft_core::{config::Region, video::Area};
use medalcraft_platform::displays::DisplayInfo;
use slint::{
    ComponentHandle, Image, PhysicalPosition, PhysicalSize, Rgba8Pixel, SharedPixelBuffer,
    platform::Key,
};
use std::time::Duration;

/// How far from a corner a press still takes it.
const REACH: f32 = 18.0;
const STEP: i32 = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Picked {
    Region(Region),
    Nothing,
}

/// A rectangle that may be smaller than what can be recorded.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Rect {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

impl Rect {
    fn between(a: (i32, i32), b: (i32, i32)) -> Self {
        Self {
            x: a.0.min(b.0),
            y: a.1.min(b.1),
            width: (a.0 - b.0).abs(),
            height: (a.1 - b.1).abs(),
        }
    }

    fn corners(self) -> [(i32, i32); 4] {
        let (right, bottom) = (self.x + self.width, self.y + self.height);
        [
            (self.x, self.y),
            (right, self.y),
            (self.x, bottom),
            (right, bottom),
        ]
    }

    fn has(self, (x, y): (i32, i32)) -> bool {
        (self.x..self.x + self.width).contains(&x) && (self.y..self.y + self.height).contains(&y)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Grip {
    /// The corner on the other side stays where it is.
    Corner { fixed: (i32, i32) },
    /// The whole region, held at this distance from its corner.
    Inside { from: (i32, i32) },
}

#[derive(Clone, Copy, Debug)]
struct Drawing {
    screen: (i32, i32),
    rect: Rect,
    grip: Grip,
}

impl Drawing {
    fn new(screen: (u32, u32), region: Region) -> Self {
        let rect = region.within(screen).map_or(Rect::default(), |r| Rect {
            x: r.x as i32,
            y: r.y as i32,
            width: r.width as i32,
            height: r.height as i32,
        });
        Self {
            screen: (screen.0 as i32, screen.1 as i32),
            rect,
            grip: Grip::Corner { fixed: (0, 0) },
        }
    }

    fn point(&self, x: f32, y: f32) -> (i32, i32) {
        (
            (x.round() as i32).clamp(0, self.screen.0),
            (y.round() as i32).clamp(0, self.screen.1),
        )
    }

    fn is_empty(&self) -> bool {
        self.rect.width == 0 || self.rect.height == 0
    }

    fn press(&mut self, x: f32, y: f32) {
        let at = self.point(x, y);
        if !self.is_empty() {
            let corners = self.rect.corners();
            let far = |c: (i32, i32)| ((c.0 - at.0) as f32).hypot((c.1 - at.1) as f32);
            if let Some(i) = (0..4).find(|i| far(corners[*i]) <= REACH) {
                // Places of opposite corners add up to three.
                let fixed = corners[3 - i];
                self.grip = Grip::Corner { fixed };
                return;
            }
            if self.rect.has(at) {
                let from = (at.0 - self.rect.x, at.1 - self.rect.y);
                self.grip = Grip::Inside { from };
                return;
            }
        }
        self.rect = Rect::between(at, at);
        self.grip = Grip::Corner { fixed: at };
    }

    fn drag(&mut self, x: f32, y: f32) {
        match self.grip {
            Grip::Corner { fixed } => self.rect = Rect::between(fixed, self.point(x, y)),
            Grip::Inside { from } => {
                self.put(x.round() as i32 - from.0, y.round() as i32 - from.1);
            }
        }
    }

    fn put(&mut self, x: i32, y: i32) {
        self.rect.x = x.clamp(0, self.screen.0 - self.rect.width);
        self.rect.y = y.clamp(0, self.screen.1 - self.rect.height);
    }

    /// Arrows without a mouse: they move the region or, with `resize`, its last corner.
    fn nudge(&mut self, dx: i32, dy: i32, resize: bool) {
        if self.is_empty() {
            // Something to start from: the middle of the screen.
            let (w, h) = self.screen;
            self.rect = Rect {
                x: w / 4,
                y: h / 4,
                width: w / 2,
                height: h / 2,
            };
        } else if resize {
            let side = |long: i32, by: i32, room: i32| {
                (long + by * STEP).clamp((Region::MIN_SIDE as i32).min(room), room)
            };
            let r = &mut self.rect;
            r.width = side(r.width, dx, self.screen.0 - r.x);
            r.height = side(r.height, dy, self.screen.1 - r.y);
        } else {
            self.put(self.rect.x + dx * STEP, self.rect.y + dy * STEP);
        }
    }

    fn region(&self) -> Option<Region> {
        let side = |v: i32| u32::try_from(v).unwrap_or(0);
        Region {
            x: side(self.rect.x),
            y: side(self.rect.y),
            width: side(self.rect.width),
            height: side(self.rect.height),
        }
        .within((side(self.screen.0), side(self.screen.1)))
    }
}

pub struct Picking {
    ui: RegionPicker,
    drawing: Drawing,
    /// The window of the application was put away for this.
    pub hidden: bool,
}

impl Drop for Picking {
    fn drop(&mut self) {
        let _ = self.ui.hide();
    }
}

impl Picking {
    fn show(&self) {
        let r = self.drawing.rect;
        self.ui.set_region_x(r.x);
        self.ui.set_region_y(r.y);
        self.ui.set_region_width(r.width);
        self.ui.set_region_height(r.height);
        let chosen = !self.drawing.is_empty();
        self.ui.set_chosen(chosen);
        let small = chosen && self.drawing.region().is_none();
        self.ui.set_too_small(small);
    }
}

/// Whether the window of the application covers a part of the monitor.
pub fn overlaps(at: PhysicalPosition, size: PhysicalSize, monitor: Area) -> bool {
    let crosses = |a: i32, long: u32, b: i32, wide: u32| {
        let (a, b) = (i64::from(a), i64::from(b));
        a < b + i64::from(wide) && b < a + i64::from(long)
    };
    crosses(at.x, size.width, monitor.x, monitor.width)
        && crosses(at.y, size.height, monitor.y, monitor.height)
}

fn change(f: impl FnOnce(&mut Drawing)) {
    with(|g| {
        if let Some(p) = &mut g.second.picking {
            f(&mut p.drawing);
            p.show();
        }
    });
}

fn accept() {
    with(|g| {
        let region = g.second.picking.as_ref().and_then(|p| p.drawing.region());
        if let Some(region) = region {
            g.region_picked(Picked::Region(region));
        }
    });
}

fn cancel() {
    with(|g| g.region_picked(Picked::Nothing));
}

/// Later: the window must not go in the middle of its own callback.
fn soon(f: fn()) {
    slint::Timer::single_shot(Duration::ZERO, f);
}

fn key(text: &str, shift: bool) -> bool {
    let is = |k: Key| slint::SharedString::from(k) == text;
    let arrows = [
        (Key::LeftArrow, (-1, 0)),
        (Key::RightArrow, (1, 0)),
        (Key::UpArrow, (0, -1)),
        (Key::DownArrow, (0, 1)),
    ];
    if let Some((_, (dx, dy))) = arrows.into_iter().find(|(k, _)| is(*k)) {
        change(|d| d.nudge(dx, dy, shift));
    } else if is(Key::Return) {
        soon(accept);
    } else if is(Key::Escape) {
        soon(cancel);
    } else {
        return false;
    }
    true
}

pub fn open(
    display: &DisplayInfo,
    picture: SharedPixelBuffer<Rgba8Pixel>,
    region: Region,
    dress: impl FnOnce(&T),
) -> Result<Picking, String> {
    let ui = RegionPicker::new().map_err(|e| e.to_string())?;
    dress(&ui.global::<T>());
    // A new component starts in the language of the system.
    lang::show();
    ui.set_picture(Image::from_rgba8(picture));
    ui.set_screen_width(display.width as i32);
    ui.set_screen_height(display.height as i32);
    ui.on_press(|x, y| change(|d| d.press(x, y)));
    ui.on_drag(|x, y| change(|d| d.drag(x, y)));
    ui.on_accept(|| soon(accept));
    ui.on_cancel(|| soon(cancel));
    ui.on_key(|text, shift| key(&text, shift));
    ui.window().on_close_requested(|| {
        soon(cancel);
        slint::CloseRequestResponse::KeepWindowShown
    });
    let at = PhysicalPosition::new(display.x, display.y);
    let size = PhysicalSize::new(display.width, display.height);
    let shared = medalcraft_core::session::is_wayland();
    let cover = move |ui: &RegionPicker| {
        if shared {
            // No window may choose its place there.
            return ui.window().set_fullscreen(true);
        }
        ui.window().set_position(at);
        ui.window().set_size(size);
    };
    cover(&ui);
    ui.show().map_err(|e| e.to_string())?;
    // Moving to a monitor with another scale changes the size, so once more after that.
    for ms in [30, 200] {
        let weak = ui.as_weak();
        slint::Timer::single_shot(Duration::from_millis(ms), move || {
            if let Some(ui) = weak.upgrade() {
                cover(&ui);
            }
        });
    }
    super::tray::to_front(ui.window());
    let picking = Picking {
        ui,
        drawing: Drawing::new((display.width, display.height), region),
        hidden: false,
    };
    picking.show();
    Ok(picking)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(d: &Drawing) -> (i32, i32, i32, i32) {
        (d.rect.x, d.rect.y, d.rect.width, d.rect.height)
    }

    #[test]
    fn drawing_moving_and_resizing() {
        let mut d = Drawing::new((1920, 1080), Region::default());
        assert!(d.is_empty() && d.region().is_none());
        // Up and to the left is as good as down and to the right.
        d.press(900.0, 700.0);
        d.drag(300.0, 100.4);
        assert_eq!(rect(&d), (300, 100, 600, 600));
        d.press(400.0, 400.0);
        d.drag(5000.0, -50.0);
        assert_eq!(rect(&d), (1320, 0, 600, 600), "stays on the monitor");
        // The corner at the bottom left; the opposite one does not move.
        d.press(1325.0, 595.0);
        d.drag(1000.0, 500.0);
        assert_eq!(rect(&d), (1000, 0, 920, 500));
        d.press(10.0, 1000.0);
        d.drag(60.0, 1040.0);
        assert_eq!(rect(&d), (10, 1000, 50, 40));
        assert_eq!(d.region(), None, "too small");
    }

    #[test]
    fn the_region_is_what_an_encoder_takes() {
        let mut d = Drawing::new((1921, 1081), Region::default());
        d.press(0.0, 0.0);
        d.drag(9999.0, 9999.0);
        let r = d.region().unwrap();
        assert_eq!((r.x, r.y, r.width, r.height), (0, 0, 1920, 1080));
        // One from a bigger monitor is cut to this one.
        let old = Region {
            x: 1000,
            y: 500,
            width: 2000,
            height: 1000,
        };
        let cut = Drawing::new((1920, 1080), old);
        assert_eq!(rect(&cut), (1000, 500, 920, 580));
    }

    #[test]
    fn arrows_do_all_of_it_without_a_mouse() {
        let mut d = Drawing::new((1920, 1080), Region::default());
        d.nudge(1, 0, false);
        assert_eq!(rect(&d), (480, 270, 960, 540));
        d.nudge(-1, 1, false);
        d.nudge(1, -1, true);
        assert_eq!(rect(&d), (470, 280, 970, 530));
        for _ in 0..200 {
            d.nudge(-1, -1, true);
        }
        assert!(d.region().is_some());
        assert_eq!((d.rect.width, d.rect.height), (160, 160));
        for _ in 0..200 {
            d.nudge(1, 1, false);
        }
        assert_eq!(rect(&d), (1760, 920, 160, 160));
    }

    #[test]
    fn the_window_is_put_away_only_from_its_own_monitor() {
        let left = Area {
            x: -1920,
            y: 351,
            width: 1920,
            height: 1080,
        };
        let size = PhysicalSize::new(1280, 800);
        assert!(!overlaps(PhysicalPosition::new(0, 400), size, left));
        assert!(overlaps(PhysicalPosition::new(-10, 400), size, left));
        assert!(!overlaps(PhysicalPosition::new(-1900, 1431), size, left));
    }
}
