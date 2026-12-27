//! What lies over new clips: the camera, an own picture and a text, placed on a small stage in
//! the settings. The place of the second picture in one film uses the same stage, and the
//! editor changes the layers of one clip. The choices wait until the form is saved.
use super::{
    ClipLayer, Form, Gui, LayerBox, Layers, MainWindow,
    lang::tr,
    model, post,
    second::{Pixels, pixels},
    text, with,
};
use medalcraft_capture::edit::compose::sketch;
use medalcraft_core::{
    config::{DISCORD, SecondSource, Settings, TargetMode, plain_name},
    edit::{ClipEdit, FilmSettings, Inset, Layout, TextOverlay, TextStyle},
    layers::{Corner, Layer, LayerSettings, Place, Shown, WHOLE},
    video::{Camera, Picture, Screens},
};
use medalcraft_engine::{CameraStatus, EngineStatus};
use medalcraft_platform::{detection::running_programs, screens::SystemScreens};
use slint::{Color, ComponentHandle, Image, Model, SharedString};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio_util::sync::CancellationToken;

/// The picture on the stage. Games are usually of this shape.
const STAGE: (u32, u32) = (1920, 1080);
/// Shapes of the camera, as in `Place::aspect`.
const SHAPES: [u16; 4] = [1778, 1333, 1000, 563];
const STYLES: [TextStyle; 3] = [TextStyle::Shadow, TextStyle::Box, TextStyle::Outline];
/// The colours of the editor.
const COLORS: [u32; 5] = [0xff_ff_ff, 0xff_d8_4a, 0xff_6b_57, 0x6f_e3_a1, 0xb7_9c_ff];
/// Sizes of a text in percent of the height.
const TEXT: (i32, i32) = (4, 18);
/// The frame around a text, against the size of its letters.
const LINE: f32 = 1.25;
/// A layer this near to the middle goes there, in thousandths.
const NEAR: u16 = 12;
/// Widest side of the camera on the stage.
const CAMERA: u32 = 320;

/// What the form shows and has not saved yet.
#[derive(Clone, Debug, Default, PartialEq)]
struct Draft {
    layers: LayerSettings,
    film: FilmSettings,
}

#[derive(Default)]
pub struct State {
    draft: RefCell<Draft>,
    cameras: RefCell<Vec<Camera>>,
    /// The newest picture of the open camera.
    seen: RefCell<Option<Pixels>>,
    /// The own picture and the file it comes from.
    logo: RefCell<Option<(PathBuf, Pixels)>>,
    /// The camera is open until this is cancelled.
    preview: RefCell<Option<CancellationToken>>,
    /// Shapes of the own pictures of clips.
    shapes: RefCell<HashMap<String, f64>>,
    /// Places and sizes that the editor showed before anybody changed them.
    written: RefCell<Vec<(i32, i32)>>,
    loading: Cell<bool>,
}

/// Left, top, width and height as parts of the stage.
type Area = [f32; 4];

fn area(place: &Place, own: f64) -> Area {
    let (w, h) = place.size_in(STAGE, own);
    let (w, h) = (w as f32 / STAGE.0 as f32, h as f32 / STAGE.1 as f32);
    let middle = |v: u16| f32::from(v) / f32::from(WHOLE);
    [middle(place.x) - w / 2.0, middle(place.y) - h / 2.0, w, h]
}

fn text_area(t: &TextOverlay) -> Area {
    let high = f32::from(t.size) / 100.0;
    let shape = STAGE.1 as f32 / STAGE.0 as f32;
    let letters = t.text.chars().count().max(1) as f32;
    let (w, h) = ((letters * 0.56 + 0.6) * high * shape, high * LINE);
    let middle = |v: u8| f32::from(v) / 100.0;
    [middle(t.x) - w / 2.0, middle(t.y) - h / 2.0, w, h]
}

/// `Place::size` of a layer that takes this part of the width.
fn size_of(width: f32, (w, h): (u32, u32)) -> u16 {
    let unit = (f64::from(w) * f64::from(h)).sqrt();
    let size = f64::from(width) * f64::from(w) / unit * 1000.0;
    let (least, most) = (*Place::SIZES.start(), *Place::SIZES.end());
    (size.round() as u16).clamp(least, most)
}

/// Six places as in `PlacePicker`: a corner, or the middle of the top or of the bottom.
fn put(place: &mut Place, index: i32, picture: (u32, u32), own: f64) {
    let corner = match index {
        0 | 1 => Corner::TopLeft,
        2 => Corner::TopRight,
        3 | 4 => Corner::BottomLeft,
        _ => Corner::BottomRight,
    };
    place.to_corner(corner, picture, own);
    if matches!(index, 1 | 4) {
        place.x = WHOLE / 2;
    }
}

/// Which of the six it is; -1 = none.
fn place_index(place: &Place, picture: (u32, u32), own: f64) -> i32 {
    let is = |i: &i32| {
        let mut other = *place;
        put(&mut other, *i, picture, own);
        other.x.abs_diff(place.x) <= 2 && other.y.abs_diff(place.y) <= 2
    };
    (0..6).find(is).unwrap_or(-1)
}

/// Thousandths, with the middle easy to hit.
fn thousandths(v: f32) -> u16 {
    let v = (v.clamp(0.0, 1.0) * 1000.0).round() as u16;
    if v.abs_diff(WHOLE / 2) <= NEAR {
        WHOLE / 2
    } else {
        v
    }
}

/// The new width when corner `i` is pulled to a point; the opposite corner stays, and so does
/// the shape. Also gives the corner that stays.
fn pulled([x, y, w, h]: Area, i: i32, (to_x, to_y): (f32, f32)) -> (f32, (f32, f32)) {
    let (right, low) = (i % 2 == 1, i > 1);
    let stays = (if right { x } else { x + w }, if low { y } else { y + h });
    let wide = if right {
        to_x - stays.0
    } else {
        stays.0 - to_x
    };
    let high = if low { to_y - stays.1 } else { stays.1 - to_y };
    (wide.max(high * w / h).max(0.01), stays)
}

/// The part of the camera that the settings choose, as the finished clip shows it.
fn cut(from: &Pixels, place: &Place) -> Pixels {
    let (w, h) = (from.width() as f32, from.height() as f32);
    let shape = match place.aspect {
        0 => w / h,
        a => f32::from(a) / 1000.0,
    };
    let zoom = f32::from(place.zoom.max(100)) / 100.0;
    let (cw, ch) = ((h * shape).min(w) / zoom, (w / shape).min(h) / zoom);
    let x = (w - cw) * f32::from(place.pan_x) / 100.0;
    let y = (h - ch) * f32::from(place.pan_y) / 100.0;
    let k = CAMERA as f32 / shape.max(1.0);
    let (tw, th) = (((k * shape) as u32).max(1), (k as u32).max(1));
    let mut out = Pixels::new(tw, th);
    let source = from.as_slice();
    for (i, p) in out.make_mut_slice().iter_mut().enumerate() {
        let (column, row) = (i as u32 % tw, i as u32 / tw);
        let column = if place.mirror {
            tw - 1 - column
        } else {
            column
        };
        let sx = (x + (column as f32 + 0.5) / tw as f32 * cw) as u32;
        let sy = (y + (row as f32 + 0.5) / th as f32 * ch) as u32;
        let (sx, sy) = (sx.min(from.width() - 1), sy.min(from.height() - 1));
        *p = source[(sy * from.width() + sx) as usize];
    }
    out
}

fn from_camera(picture: &Picture) -> Pixels {
    Pixels::clone_from_slice(&picture.data, picture.width, picture.height)
}

fn shape(p: &Pixels) -> f64 {
    f64::from(p.width()) / f64::from(p.height().max(1))
}

fn percent(v: f32) -> i32 {
    (v * 100.0).round() as i32
}

fn color(rgb: u32) -> Color {
    Color::from_argb_encoded(0xff00_0000 | rgb)
}

/// What still has to be chosen before the settings can be saved.
pub fn missing(s: &LayerSettings) -> Option<&'static str> {
    if s.camera.enabled && s.camera.device.is_empty() {
        return Some(tr!("Choose the camera first."));
    }
    let empty = s.picture.file.as_os_str().is_empty();
    (s.picture.enabled && empty).then_some(tr!("Choose the file with your picture first."))
}

/// Tests and trials never see the user.
fn is_trial(s: &Settings) -> bool {
    s.capture.target == TargetMode::TestPattern
}

pub fn is_discord(program: &str) -> bool {
    let name = plain_name(program);
    DISCORD.iter().any(|d| plain_name(d) == name)
}

/// The Discord that is open now; one of its versions is enough for most people.
fn find_discord() -> (String, bool) {
    let open = DISCORD
        .iter()
        .find(|d| SystemScreens.window_of(d).is_some());
    if let Some(program) = open {
        return ((*program).into(), true);
    }
    let running = running_programs();
    let hidden = running.into_iter().find(|p| is_discord(p));
    (hidden.unwrap_or_else(|| DISCORD[0].into()), false)
}

/// Draws what is chosen for new clips.
fn show(ui: &MainWindow, draft: &Draft, camera: Option<&Pixels>, logo: Option<&Pixels>) {
    let l = ui.global::<Layers>();
    let s = &draft.layers;
    let mut boxes = Vec::new();
    let picture = |p: Option<Pixels>| {
        let has = p.is_some();
        (p.map(Image::from_rgba8).unwrap_or_default(), has)
    };
    let add = |id: &str, name: &str, [x, y, width, height]: Area| LayerBox {
        id: id.into(),
        name: name.into(),
        x,
        y,
        width,
        height,
        ..LayerBox::default()
    };
    if s.camera.enabled {
        let mut b = add("camera", tr!("Camera"), area(&s.camera.place, 16.0 / 9.0));
        b.round = f32::from(s.camera.place.round) / 200.0;
        (b.picture, b.has_picture) = picture(camera.map(|c| cut(c, &s.camera.place)));
        boxes.push(b);
    }
    if s.picture.enabled {
        let own = logo.map_or(1.0, shape);
        let mut b = add("picture", tr!("Own picture"), area(&s.picture.place, own));
        (b.picture, b.has_picture) = picture(logo.cloned());
        boxes.push(b);
    }
    if s.text.enabled && !s.text.text.text.trim().is_empty() {
        let mut b = add("text", tr!("Text"), text_area(&s.text.text));
        b.text = s.text.text.text.as_str().into();
        b.color = color(s.text.text.color);
        boxes.push(b);
    }
    let selected = l.get_selected();
    if !boxes.iter().any(|b| b.id == selected) {
        l.set_selected(boxes.first().map(|b| b.id.clone()).unwrap_or_default());
    }
    let selected = l.get_selected();
    let own = logo.map_or(1.0, shape);
    let (place, size, sizes) = match selected.as_str() {
        "camera" => (Some(s.camera.place), 0, (4, 100)),
        "picture" => (Some(s.picture.place), 0, (4, 100)),
        "text" => (None, i32::from(s.text.text.size), TEXT),
        _ => (None, 0, (4, 100)),
    };
    let of_layer = |p: Place| (place_index(&p, STAGE, own), percent(area(&p, own)[2]));
    let (index, size) = place.map_or_else(|| (text_index(&s.text.text), size), of_layer);
    l.set_place(index);
    l.set_size(size);
    l.set_least(sizes.0);
    l.set_most(sizes.1);
    // The same rows stay, because one of them may be under the mouse.
    let old = l.get_boxes();
    let same = old.row_count() == boxes.len() && old.iter().zip(&boxes).all(|(a, b)| a.id == b.id);
    if same {
        for (i, b) in boxes.into_iter().enumerate() {
            old.set_row_data(i, b);
        }
    } else {
        l.set_boxes(model(boxes));
    }
}

/// Places of a text in percent, in the order of `PlacePicker`.
fn text_places(t: &TextOverlay) -> [(u8, u8); 6] {
    let [_, _, w, h] = text_area(t);
    let near = |v: f32| ((v / 2.0 + 0.03) * 100.0).round().clamp(0.0, 50.0) as u8;
    let (x, y) = (near(w), near(h));
    let row = |y: u8| [(x, y), (50, y), (100 - x, y)];
    let (top, bottom) = (row(y), row(100 - y));
    [top[0], top[1], top[2], bottom[0], bottom[1], bottom[2]]
}

fn text_index(t: &TextOverlay) -> i32 {
    let is = |p: &(u8, u8)| *p == (t.x, t.y);
    text_places(t).iter().position(is).map_or(-1, |i| i as i32)
}

fn show_film(ui: &MainWindow, film: &FilmSettings) {
    let l = ui.global::<Layers>();
    let at = Layout::ALL.iter().position(|x| *x == film.layout);
    l.set_film(at.unwrap_or(0) as i32);
    l.set_film_size(film.inset.size.into());
    let s = sketch(film.layout, film.inset);
    l.set_film_shape(s.shape);
    let moves = film.layout == Layout::Corner;
    let one = |id: &str, name: &str, [x, y, width, height]: Area, fixed| LayerBox {
        id: id.into(),
        name: name.into(),
        x,
        y,
        width,
        height,
        fixed,
        ..LayerBox::default()
    };
    let boxes = [
        one("game", tr!("Game"), s.game, true),
        one("friends", tr!("Second screen"), s.second, !moves),
    ];
    let old = l.get_film_boxes();
    if old.row_count() == boxes.len() {
        for (i, b) in boxes.into_iter().enumerate() {
            old.set_row_data(i, b);
        }
    } else {
        l.set_film_boxes(model(boxes.to_vec()));
    }
}

impl Gui {
    pub(super) fn load_layers(&self) {
        let s = &self.settings;
        self.layers.draft.replace(Draft {
            layers: s.layers.clone(),
            film: s.second.film,
        });
        let l = self.ui.global::<Layers>();
        let c = &s.layers;
        l.set_text_colors(model(COLORS.map(color).to_vec()));
        l.set_camera(c.camera.enabled);
        let place = &c.camera.place;
        let at = SHAPES.iter().position(|a| *a == place.aspect);
        l.set_shape(at.map_or(-1, |i| i as i32));
        l.set_round(place.round.into());
        l.set_mirror(place.mirror);
        l.set_zoom(place.zoom.into());
        l.set_pan_x(place.pan_x.into());
        l.set_pan_y(place.pan_y.into());
        l.set_picture(c.picture.enabled);
        l.set_text(c.text.enabled);
        l.set_words(c.text.text.text.as_str().into());
        let style = STYLES.iter().position(|x| *x == c.text.text.style);
        l.set_text_style(style.unwrap_or(0) as i32);
        l.set_text_color(color(c.text.text.color));
        if std::env::var_os("FLATPAK_ID").is_some() {
            let text = tr!("The Flatpak package has no access to cameras. The AppImage has.");
            l.set_camera_unsupported(text.into());
        }
        self.show_layers();
    }

    /// The choices of the form that are here, in the settings that it gives.
    pub(super) fn with_layers(&self, settings: &mut Settings) {
        let draft = self.layers.draft.borrow();
        settings.layers = draft.layers.clone();
        settings.second.film = draft.film;
    }

    fn show_layers(&self) {
        let draft = self.layers.draft.borrow();
        let l = self.ui.global::<Layers>();
        let c = &draft.layers.camera;
        let cameras = self.layers.cameras.borrow();
        let mut names: Vec<SharedString> = cameras.iter().map(|c| c.name.as_str().into()).collect();
        let mut chosen = cameras.iter().position(|x| x.id == c.device);
        if chosen.is_none() && !c.device.is_empty() {
            let name = if c.name.is_empty() {
                &c.device
            } else {
                &c.name
            };
            chosen = Some(names.len());
            names.push(tr!("{camera} (not connected)", camera = name).into());
        }
        // The list resets the choice, so the choice comes after it.
        l.set_cameras(model(names));
        l.set_camera_index(chosen.map_or(-1, |i| i as i32));
        l.set_picture_file(draft.layers.picture.file.display().to_string().into());
        let seen = self.layers.seen.borrow();
        let logo = self.layers.logo.borrow();
        let file = &draft.layers.picture.file;
        let logo = logo.as_ref().filter(|(from, _)| from == file);
        show(&self.ui, &draft, seen.as_ref(), logo.map(|(_, p)| p));
        show_film(&self.ui, &draft.film);
        let wanted = draft.layers.picture.enabled && !file.as_os_str().is_empty();
        if wanted && logo.is_none() && !self.layers.loading.replace(true) {
            self.load_logo(file.clone());
        }
        self.show_camera_status(&self.status);
    }

    fn load_logo(&self, file: PathBuf) {
        std::thread::spawn(move || {
            let read = std::fs::read(&file).ok().and_then(|data| pixels(&data));
            post(move |g| {
                g.layers.loading.set(false);
                let Some(read) = read else {
                    return tracing::warn!("the own picture cannot be read");
                };
                let own = shape(&read);
                let is_new = file != g.settings.layers.picture.file;
                g.layers.logo.replace(Some((file, read)));
                g.show_layers();
                // Its shape is known only now. One that was moved stays.
                let usual = LayerSettings::default().picture.place;
                if is_new && g.layers.draft.borrow().layers.picture.place == usual {
                    g.change_place("picture", |p, _| put(p, 0, STAGE, own));
                }
            });
        });
    }

    fn change_layers(&self, change: impl FnOnce(&mut Draft)) {
        change(&mut self.layers.draft.borrow_mut());
        self.show_layers();
        self.form_changed();
    }

    /// The controls of the card were changed.
    fn read_layers(&mut self) {
        let l = self.ui.global::<Layers>();
        let on = l.get_camera();
        let cameras = self.layers.cameras.borrow().clone();
        let index = usize::try_from(l.get_camera_index()).ok();
        self.change_layers(|d| {
            let c = &mut d.layers.camera;
            c.enabled = on;
            // The last row may be the chosen one that is not connected.
            if let Some(camera) = index.and_then(|i| cameras.get(i)) {
                (c.device, c.name) = (camera.id.clone(), camera.name.clone());
            }
            let place = &mut c.place;
            let at = place_index(place, STAGE, 1.0);
            let index = usize::try_from(l.get_shape()).ok();
            place.aspect = index
                .and_then(|i| SHAPES.get(i))
                .copied()
                .unwrap_or(place.aspect);
            place.round = u8::try_from(l.get_round()).unwrap_or(0);
            place.mirror = l.get_mirror();
            place.zoom = u16::try_from(l.get_zoom()).unwrap_or(100);
            place.pan_x = u8::try_from(l.get_pan_x()).unwrap_or(50);
            place.pan_y = u8::try_from(l.get_pan_y()).unwrap_or(50);
            if at >= 0 {
                put(place, at, STAGE, 1.0); // another shape stays in its corner
            }
            *place = place.clamped();
            d.layers.picture.enabled = l.get_picture();
            let t = &mut d.layers.text;
            t.enabled = l.get_text();
            t.text.text = l.get_words().into();
            let style = usize::try_from(l.get_text_style()).ok();
            t.text.style = style
                .and_then(|i| STYLES.get(i))
                .copied()
                .unwrap_or_default();
            t.text.color = l.get_text_color().as_argb_encoded() & 0xff_ff_ff;
        });
        if !on {
            self.close_camera();
        } else if cameras.is_empty() {
            self.find_cameras();
        }
    }

    /// Only asks the system what is connected; no camera is opened.
    fn find_cameras(&self) {
        if is_trial(&self.settings) {
            let pattern = Camera {
                id: Camera::PATTERN.into(),
                name: tr!("Test picture").into(),
            };
            return self.found_cameras(vec![pattern]);
        }
        let settings = self.settings.clone();
        std::thread::spawn(move || {
            let found = medalcraft_runtime::cameras(&settings).and_then(|c| c.list());
            post(move |g| match found {
                Ok(found) => g.found_cameras(found),
                Err(e) => tracing::warn!(error = %e, "no list of cameras"),
            });
        });
    }

    fn found_cameras(&self, found: Vec<Camera>) {
        let first = found.first().cloned();
        self.layers.cameras.replace(found);
        let open = {
            let draft = self.layers.draft.borrow();
            draft.layers.camera.enabled && draft.layers.camera.device.is_empty()
        };
        match first.filter(|_| open) {
            Some(first) => self.change_layers(|d| {
                (d.layers.camera.device, d.layers.camera.name) = (first.id, first.name);
            }),
            None => self.show_layers(),
        }
    }

    pub(super) fn show_camera_status(&self, s: &EngineStatus) {
        let l = self.ui.global::<Layers>();
        let (text, problem) = text::camera(&s.camera);
        let waits = s.camera == CameraStatus::Off && self.settings.layers.camera.enabled;
        l.set_camera_status(if waits {
            tr!("Waits for the recording of a game.").into()
        } else {
            text.into()
        });
        l.set_camera_problem(problem);
        l.set_camera_recorded(matches!(
            s.camera,
            CameraStatus::Starting | CameraStatus::Recording
        ));
        if s.camera != CameraStatus::Off {
            self.close_camera();
        }
    }

    fn open_camera(&mut self) {
        self.close_camera();
        let device = self.layers.draft.borrow().layers.camera.device.clone();
        if device.is_empty() {
            return;
        }
        let id = match is_trial(&self.settings) {
            true => Camera::PATTERN.to_owned(),
            false => device,
        };
        let cameras = match medalcraft_runtime::cameras(&self.settings) {
            Ok(cameras) => cameras,
            Err(e) => return self.problem(&text::translate(&e.to_string())),
        };
        let stop = CancellationToken::new();
        self.layers.preview.replace(Some(stop.clone()));
        self.ui.global::<Layers>().set_camera_shown(true);
        std::thread::spawn(move || {
            let drawn = Arc::new(AtomicBool::new(true));
            let mut look = |picture: Picture| {
                // A busy window gets fewer pictures, not a queue of old ones.
                if drawn.swap(false, Ordering::SeqCst) {
                    let (drawn, stop) = (Arc::clone(&drawn), stop.clone());
                    post(move |g| {
                        drawn.store(true, Ordering::SeqCst);
                        if !stop.is_cancelled() {
                            g.layers.seen.replace(Some(from_camera(&picture)));
                            g.draw_boxes();
                        }
                    });
                }
                true
            };
            let result = cameras.watch(&id, &stop, &mut look);
            post(move |g| {
                if stop.is_cancelled() {
                    return;
                }
                g.close_camera();
                if result.is_err() {
                    let text = tr!("The camera cannot be opened. Another program may be using it.");
                    g.toast("error", text, None);
                }
            });
        });
    }

    /// Only the stage: a picture of the camera changes nothing else.
    fn draw_boxes(&self) {
        let draft = self.layers.draft.borrow();
        let (seen, logo) = (self.layers.seen.borrow(), self.layers.logo.borrow());
        let file = &draft.layers.picture.file;
        let logo = logo.as_ref().filter(|(from, _)| from == file);
        show(&self.ui, &draft, seen.as_ref(), logo.map(|(_, p)| p));
    }

    /// Nobody looks at it any more, or it is needed for the recording.
    pub(super) fn close_camera(&self) {
        if let Some(open) = self.layers.preview.take() {
            open.cancel();
            self.ui.global::<Layers>().set_camera_shown(false);
            // The user does not stay in the memory longer than the preview is open.
            self.layers.seen.replace(None);
            self.draw_boxes();
        }
    }

    fn own_shape(&self) -> f64 {
        let logo = self.layers.logo.borrow();
        logo.as_ref().map_or(1.0, |(_, p)| shape(p))
    }

    fn change_place(&self, id: &str, change: impl FnOnce(&mut Place, f64)) {
        let own = self.own_shape();
        self.change_layers(|d| {
            let (place, own) = match id {
                "camera" => (&mut d.layers.camera.place, 16.0 / 9.0),
                _ => (&mut d.layers.picture.place, own),
            };
            change(place, own);
            *place = place.clamped();
        });
    }

    fn move_layer(&mut self, id: &str, x: f32, y: f32) {
        match id {
            "friends" => self.change_layers(|d| {
                d.film.inset.corner = match (x > 0.5, y > 0.5) {
                    (false, false) => Corner::TopLeft,
                    (true, false) => Corner::TopRight,
                    (false, true) => Corner::BottomLeft,
                    (true, true) => Corner::BottomRight,
                };
            }),
            "text" => self.change_layers(|d| {
                let t = &mut d.layers.text.text;
                let at = |v: f32| (thousandths(v) + 5) / 10;
                (t.x, t.y) = (at(x).clamp(4, 96) as u8, at(y).clamp(5, 95) as u8);
            }),
            _ => self.change_place(id, |p, _| (p.x, p.y) = (thousandths(x), thousandths(y))),
        }
    }

    fn pull_layer(&mut self, id: &str, corner: i32, to: (f32, f32)) {
        match id {
            "friends" => {
                let film = self.layers.draft.borrow().film;
                let (width, _) = pulled(sketch(film.layout, film.inset).second, corner, to);
                self.size_layer(id, width * 100.0);
            }
            "text" => {
                let area = text_area(&self.layers.draft.borrow().layers.text.text);
                let (width, _) = pulled(area, corner, to);
                self.size_layer(id, width / area[2] * area[3] / LINE * 100.0);
            }
            _ => self.change_place(id, |p, own| {
                let (width, stays) = pulled(area(p, own), corner, to);
                p.size = size_of(width, STAGE);
                let [_, _, w, h] = area(p, own);
                let side = |stays: f32, size: f32, far: bool| {
                    let middle = if far {
                        stays + size / 2.0
                    } else {
                        stays - size / 2.0
                    };
                    (middle.clamp(0.0, 1.0) * 1000.0).round() as u16
                };
                p.x = side(stays.0, w, corner % 2 == 1);
                p.y = side(stays.1, h, corner > 1);
            }),
        }
    }

    /// `size` in percent of the width, or of the height for a text. A layer in a corner stays
    /// there.
    fn size_layer(&mut self, id: &str, size: f32) {
        match id {
            "friends" => self.change_layers(|d| {
                let (least, most) = (*Inset::SIZES.start(), *Inset::SIZES.end());
                d.film.inset.size = (size.round() as u8).clamp(least, most);
            }),
            "text" => self.change_layers(|d| {
                let t = &mut d.layers.text.text;
                let at = text_index(t);
                t.size = (size.round() as i32).clamp(TEXT.0, TEXT.1) as u8;
                if let Some((x, y)) = usize::try_from(at).ok().map(|i| text_places(t)[i]) {
                    (t.x, t.y) = (x, y);
                }
            }),
            _ => self.change_place(id, |p, own| {
                let at = place_index(p, STAGE, own);
                p.size = size_of(size / 100.0, STAGE);
                if at >= 0 {
                    put(p, at, STAGE, own);
                }
            }),
        }
    }

    fn nudge_layer(&mut self, id: &str, right: i32, down: i32, larger: i32) {
        let draft = self.layers.draft.borrow().clone();
        let area = match id {
            "camera" => area(&draft.layers.camera.place, 16.0 / 9.0),
            "picture" => area(&draft.layers.picture.place, self.own_shape()),
            "text" => text_area(&draft.layers.text.text),
            _ => sketch(draft.film.layout, draft.film.inset).second,
        };
        if larger != 0 {
            let now = match id {
                "text" => f32::from(draft.layers.text.text.size),
                _ => area[2] * 100.0,
            };
            return self.size_layer(id, now + larger as f32);
        }
        // The friends jump from corner to corner; the others go past the middle, too.
        let step = if id == "friends" { 0.5 } else { 0.015 };
        let x = area[0] + area[2] / 2.0 + right as f32 * step;
        let y = area[1] + area[3] / 2.0 + down as f32 * step;
        self.move_layer(id, x, y);
    }

    fn pick_place(&mut self, id: &str, index: i32) {
        if id == "text" {
            return self.change_layers(|d| {
                let t = &mut d.layers.text.text;
                if let Some((x, y)) = usize::try_from(index)
                    .ok()
                    .map(|i| text_places(t)[i.min(5)])
                {
                    (t.x, t.y) = (x, y);
                }
            });
        }
        self.change_place(id, |p, own| put(p, index, STAGE, own));
    }

    /// One press for the most usual second picture.
    fn pick_friends(&self) {
        std::thread::spawn(|| {
            let (program, open) = find_discord();
            post(move |g| {
                g.record_program(&program);
                if !open {
                    let text = tr!(
                        "Discord is not open now. Its window is recorded as soon as you open it."
                    );
                    g.toast("info", text, None);
                }
            });
        });
    }

    pub(super) fn show_friends(&self, source: SecondSource, program: &str) {
        let chosen = source == SecondSource::Window && is_discord(program);
        self.ui.global::<Layers>().set_friends(chosen);
    }

    // ---- the layers of one clip in the editor ------------------------------------------

    fn shape_of(&self, layer: &Layer, folder: Option<&Path>) -> f64 {
        let Shown::Picture(file) = &layer.what else {
            return 16.0 / 9.0;
        };
        let read = || {
            let (w, h) = image::image_dimensions(folder?.join(file)).ok()?;
            Some(f64::from(w) / f64::from(h.max(1)))
        };
        let mut known = self.layers.shapes.borrow_mut();
        *known
            .entry(file.clone())
            .or_insert_with(|| read().unwrap_or(1.0))
    }

    /// The picture of the clip that is open, as it is cut.
    fn clip_picture(&self, edit: &ClipEdit) -> ((u32, u32), Option<PathBuf>) {
        match self.viewer.info() {
            Some(info) => {
                let (w, h, _, _) = medalcraft_capture::edit::crop_rect(edit, info);
                ((w, h), info.layers.clone())
            }
            None => (STAGE, None),
        }
    }

    pub(super) fn write_clip_layers(&self, edit: &ClipEdit) {
        let (picture, folder) = self.clip_picture(edit);
        let one = |l: &Layer| {
            let own = self.shape_of(l, folder.as_deref());
            let (w, _) = l.place.size_in(picture, own);
            ClipLayer {
                name: match l.is_camera() {
                    true => tr!("Camera").into(),
                    false => tr!("Own picture").into(),
                },
                on: !l.hidden,
                place: place_index(&l.place, picture, own),
                size: percent(w as f32 / picture.0 as f32),
            }
        };
        let items: Vec<ClipLayer> = edit.layers.iter().map(one).collect();
        let written = items.iter().map(|i| (i.place, i.size)).collect();
        self.layers.written.replace(written);
        self.ui.global::<Layers>().set_of_clip(model(items));
    }

    /// Only what was changed: the rest of a place is finer than the controls.
    pub(super) fn read_clip_layers(&self, edit: &mut ClipEdit) {
        let shown = self.ui.global::<Layers>().get_of_clip();
        if edit.layers.is_empty() || shown.row_count() != edit.layers.len() {
            return;
        }
        let (picture, folder) = self.clip_picture(edit);
        let written = self.layers.written.borrow();
        for ((l, item), old) in edit.layers.iter_mut().zip(shown.iter()).zip(&*written) {
            let own = self.shape_of(l, folder.as_deref());
            l.hidden = !item.on;
            let resized = item.size != old.1;
            if resized {
                l.place.size = size_of(item.size as f32 / 100.0, picture);
            }
            if item.place >= 0 && (resized || item.place != old.0) {
                put(&mut l.place, item.place, picture, own);
            }
        }
    }
}

fn choose_picture() {
    let task = async {
        let file = rfd::AsyncFileDialog::new()
            .set_title(tr!("Own picture"))
            .add_filter("PNG, JPG", &["png", "jpg", "jpeg"])
            .pick_file()
            .await;
        if let Some(file) = file {
            let path = file.path().to_path_buf();
            with(|g| {
                g.ui.global::<Layers>().set_picture(true);
                g.change_layers(|d| {
                    (d.layers.picture.file, d.layers.picture.enabled) = (path, true);
                });
            });
        }
    };
    if let Err(e) = slint::spawn_local(task) {
        tracing::warn!(error = %e, "no file dialog");
    }
}

pub fn connect(ui: &MainWindow) {
    let l = ui.global::<Layers>();
    // Called while the card is being made.
    l.on_opened(|| {
        slint::Timer::single_shot(Duration::ZERO, || {
            with(|g| {
                g.show_layers();
                let wanted = g.layers.draft.borrow().layers.camera.enabled;
                if wanted && g.ui.global::<Form>().get_section() == "record" {
                    g.find_cameras();
                }
            });
        });
    });
    l.on_closed(|| with(|g| g.close_camera()));
    l.on_changed(|| with(Gui::read_layers));
    l.on_find_cameras(|| with(|g| g.find_cameras()));
    l.on_show_camera(|on| {
        with(|g| {
            if on {
                g.open_camera();
            } else {
                g.close_camera();
            }
        });
    });
    l.on_choose_picture(choose_picture);
    l.on_put_at(|id, x, y| with(|g| g.move_layer(&id, x, y)));
    l.on_pull(|id, corner, x, y| with(|g| g.pull_layer(&id, corner, (x, y))));
    l.on_nudge(|id, right, down, larger| with(|g| g.nudge_layer(&id, right, down, larger)));
    l.on_pick_place(|id, i| with(|g| g.pick_place(&id, i)));
    l.on_set_size(|id, size| with(|g| g.size_layer(&id, size)));
    l.on_pick_film(|i| {
        with(|g| {
            let layout = usize::try_from(i).ok().and_then(|i| Layout::ALL.get(i));
            g.change_layers(|d| d.film.layout = layout.copied().unwrap_or_default());
        });
    });
    l.on_pick_friends(|| with(|g| g.pick_friends()));
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::gui::App;
    use slint::Rgba8Pixel;

    fn pixel(r: u8) -> Rgba8Pixel {
        Rgba8Pixel::new(r, 0, 0, 255)
    }

    /// Everything on, for the pictures of the views.
    pub fn fill(ui: &MainWindow) {
        let mut draft = Draft::default();
        draft.layers.camera.enabled = true;
        draft.layers.camera.place.aspect = 1000;
        draft.layers.camera.place.round = 100;
        put(&mut draft.layers.camera.place, 5, STAGE, 1.0);
        draft.layers.picture.enabled = true;
        draft.layers.text.enabled = true;
        draft.layers.text.text.text = "@Example".into();
        let mut camera = Pixels::new(320, 180);
        for (i, p) in camera.make_mut_slice().iter_mut().enumerate() {
            *p = Rgba8Pixel::new((i % 320 * 255 / 320) as u8, (i / 320) as u8, 160, 255);
        }
        let l = ui.global::<Layers>();
        l.set_camera(true);
        l.set_picture(true);
        l.set_picture_file("C:/Pictures/logo.png".into());
        l.set_text(true);
        l.set_words("@Example".into());
        l.set_text_colors(model(COLORS.map(color).to_vec()));
        l.set_cameras(model(vec!["HD Webcam".into()]));
        l.set_camera_index(0);
        l.set_shape(2);
        l.set_round(100);
        l.set_mirror(true);
        l.set_selected("camera".into());
        show(ui, &draft, Some(&camera), None);
        show_film(ui, &draft.film);
        let layer = |name: &str, on, place, size| ClipLayer {
            name: name.into(),
            on,
            place,
            size,
        };
        l.set_of_clip(model(vec![
            layer(tr!("Camera"), true, 5, 23),
            layer(tr!("Own picture"), false, 0, 12),
        ]));
    }

    #[test]
    fn a_layer_on_the_stage_follows_the_mouse_and_the_arrows() {
        use crate::gui::offscreen::Offscreen;
        use slint::platform::Key;
        let o = Offscreen::new(1280, 1700);
        fill(&o.ui);
        let mut draft = Draft::default();
        draft.layers.camera.enabled = true;
        draft.layers.camera.place.round = 0;
        let mut camera = Pixels::new(16, 9);
        let green = Rgba8Pixel::new(10, 240, 30, 255);
        camera.make_mut_slice().fill(green);
        show(&o.ui, &draft, Some(&camera), None);
        o.ui.global::<App>().set_view("settings".into());
        o.ui.global::<Form>().set_section("record".into());
        o.press_nothing();
        let seen = o.draw();
        let wide = seen.width();
        let of_camera = seen.as_slice().iter().enumerate();
        let of_camera = of_camera.filter(|(_, p)| (p.r, p.g, p.b) == (10, 240, 30));
        let places: Vec<(u32, u32)> = of_camera
            .map(|(i, _)| (i as u32 % wide, i as u32 / wide))
            .collect();
        let (left, right) = (
            places
                .iter()
                .map(|p| p.0)
                .min()
                .expect("the camera is seen"),
            places.iter().map(|p| p.0).max().unwrap(),
        );
        let (top, low) = (places[0].1, places[places.len() - 1].1);
        let [x, y, w, h] = area(&draft.layers.camera.place, 1.0);
        // The frame of the chosen one covers the edges.
        let stage = (right - left + 5) as f32 / w;
        let middle = ((left + right) as f32 / 2.0, (top + low) as f32 / 2.0);

        let events: std::rc::Rc<RefCell<Vec<(i32, f32, f32)>>> = std::rc::Rc::default();
        let l = o.ui.global::<Layers>();
        let log = std::rc::Rc::clone(&events);
        l.on_put_at(move |_, x, y| log.borrow_mut().push((-1, x, y)));
        let log = std::rc::Rc::clone(&events);
        l.on_pull(move |_, corner, x, y| log.borrow_mut().push((corner, x, y)));
        let log = std::rc::Rc::clone(&events);
        l.on_nudge(move |_, x, y, size| {
            log.borrow_mut().push((10 + size, x as f32, y as f32));
        });
        let last = || events.borrow_mut().drain(..).next_back().expect("an event");
        let near = |a: f32, b: f32| assert!((a - b).abs() < 0.015, "{a} {b}");
        o.drag(middle, (middle.0 - 100.0, middle.1 - 50.0));
        let (_, to_x, to_y) = last();
        near(to_x, x + w / 2.0 - 100.0 / stage);
        near(to_y, y + h / 2.0 - 50.0 / (stage * 9.0 / 16.0));
        // The upper left handle
        let corner = (left as f32 + 3.0, top as f32 + 3.0);
        o.drag(corner, (corner.0 - 40.0, corner.1 - 20.0));
        let (which, to_x, _) = last();
        assert_eq!(which, 0);
        near(to_x, x - 40.0 / stage);
        o.click(middle.0, middle.1);
        events.borrow_mut().clear();
        o.press(Key::LeftArrow);
        assert_eq!(last(), (10, -1.0, 0.0));
    }

    #[test]
    fn the_camera_begins_in_a_corner() {
        let place = LayerSettings::default().camera.place;
        assert_eq!(place_index(&place, STAGE, 1.0), 5);
    }

    #[test]
    fn a_layer_goes_where_it_is_dragged_and_keeps_its_shape() {
        let mut place = Place {
            size: 300,
            aspect: 1778,
            ..Place::default()
        };
        for i in 0..6 {
            put(&mut place, i, STAGE, 1.0);
            assert_eq!(place_index(&place, STAGE, 1.0), i);
        }
        place.x = 300;
        assert_eq!(place_index(&place, STAGE, 1.0), -1);
        assert_eq!([thousandths(0.505), thousandths(0.6)], [500, 600]);
        assert_eq!([thousandths(-3.0), thousandths(3.0)], [0, 1000]);
        // The lower right corner is pulled; the upper left one stays.
        let area = [0.2, 0.2, 0.2, 0.2];
        let (width, stays) = pulled(area, 3, (0.5, 0.3));
        assert!((width - 0.3).abs() < 0.001 && stays == (0.2, 0.2));
        let (width, stays) = pulled(area, 0, (0.3, 0.1));
        assert!((width - 0.3).abs() < 0.001 && (stays.0 - 0.4).abs() < 0.001);
        // There and back
        place.size = size_of(0.25, STAGE);
        assert!((super::area(&place, 1.0)[2] - 0.25).abs() < 0.002);
    }

    #[test]
    fn a_text_keeps_its_place_in_a_corner() {
        let mut t = TextOverlay {
            text: "Example".into(),
            size: 6,
            ..TextOverlay::default()
        };
        assert_eq!(text_index(&t), -1);
        for (i, (x, y)) in text_places(&t).into_iter().enumerate() {
            (t.x, t.y) = (x, y);
            assert_eq!(text_index(&t), i as i32);
            let [x, y, w, h] = text_area(&t);
            assert!(x >= 0.0 && y >= 0.0 && x + w <= 1.0 && y + h <= 1.0, "{i}");
        }
    }

    #[test]
    fn the_stage_shows_the_part_of_the_camera_that_the_clip_has() {
        let mut from = Pixels::new(16, 9);
        for (i, p) in from.make_mut_slice().iter_mut().enumerate() {
            *p = pixel((i % 16) as u8);
        }
        let mut place = Place {
            aspect: 1000,
            ..Place::default()
        };
        let row = |p: &Place| {
            let out = cut(&from, p);
            assert_eq!(out.width(), out.height());
            let line = &out.as_slice()[..out.width() as usize];
            (line[0].r, line[line.len() - 1].r)
        };
        assert_eq!(row(&place), (3, 12), "the middle of it");
        place.mirror = true;
        assert_eq!(row(&place), (12, 3));
        (place.mirror, place.pan_x) = (false, 0);
        assert_eq!(row(&place), (0, 8));
        (place.zoom, place.pan_x) = (300, 100);
        assert_eq!(row(&place), (13, 15));
    }

    #[test]
    fn an_unfinished_choice_says_what_is_missing() {
        let mut s = LayerSettings::default();
        assert_eq!(missing(&s), None);
        s.camera.enabled = true;
        assert!(missing(&s).unwrap().contains("camera"));
        s.camera.device = "x".into();
        assert_eq!(missing(&s), None);
        s.picture.enabled = true;
        assert!(missing(&s).unwrap().contains("picture"));
    }

    #[test]
    fn every_discord_is_known() {
        for name in ["Discord.exe", "discordcanary.exe", "DiscordPTB", "vesktop"] {
            assert!(is_discord(name), "{name}");
        }
        assert!(!is_discord("chrome.exe") && !is_discord(""));
    }
}
