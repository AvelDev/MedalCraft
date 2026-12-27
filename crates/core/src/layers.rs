//! What lies over the picture of a clip: the camera of the player and an own picture. They stay
//! files of their own next to the clip and are drawn when it is played, copied or sent, so
//! their place can still be changed afterwards. Not to be confused with the overlay of the
//! application over a running game.
use crate::{
    Error, Result,
    edit::{ClipEdit, TextOverlay},
};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Everything is measured in thousandths.
pub const WHOLE: u16 = 1000;

/// Where a layer lies and which part of it is seen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Place {
    /// The middle of the layer in the finished picture.
    pub x: u16,
    pub y: u16,
    /// Width against the square root of the area of the picture: a layer that looks right in
    /// 16:9 does so in 9:16, too.
    pub size: u16,
    /// Width against the height; 0 = the shape of the source.
    pub aspect: u16,
    /// Percent of the largest rounding: 100 makes a circle of a square.
    pub round: u8,
    pub mirror: bool,
    /// Percent; what does not fit into the shape or was enlarged is cut off.
    pub zoom: u16,
    /// Which part stays then: 0 = left or top, 100 = right or bottom.
    pub pan_x: u8,
    pub pan_y: u8,
}

impl Default for Place {
    fn default() -> Self {
        Self {
            x: 850,
            y: 800,
            size: 300,
            aspect: 0,
            round: 0,
            mirror: false,
            zoom: 100,
            pan_x: 50,
            pan_y: 50,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    #[default]
    BottomRight,
}

impl Corner {
    pub const ALL: [Self; 4] = [
        Self::TopLeft,
        Self::TopRight,
        Self::BottomLeft,
        Self::BottomRight,
    ];

    pub fn is_right(self) -> bool {
        matches!(self, Self::TopRight | Self::BottomRight)
    }

    pub fn is_bottom(self) -> bool {
        matches!(self, Self::BottomLeft | Self::BottomRight)
    }
}

fn even(v: f64) -> u32 {
    ((v / 2.0).round() as u32 * 2).max(2)
}

impl Place {
    pub const SIZES: std::ops::RangeInclusive<u16> = 40..=1400;

    /// Width and height in a picture of this size. `own`: the shape of the source, for a place
    /// without one.
    pub fn size_in(&self, picture: (u32, u32), own: f64) -> (u32, u32) {
        let unit = (f64::from(picture.0) * f64::from(picture.1)).sqrt();
        let width = unit * f64::from(self.size) / 1000.0;
        let aspect = match self.aspect {
            0 => own,
            a => f64::from(a) / 1000.0,
        };
        (even(width), even(width / aspect.max(0.01)))
    }

    pub fn middle_in(&self, picture: (u32, u32)) -> (u32, u32) {
        let at = |side: u32, v: u16| (u64::from(side) * u64::from(v) / 1000) as u32;
        (at(picture.0, self.x), at(picture.1, self.y))
    }

    /// Next to a corner of a picture of this size, with a small margin.
    pub fn to_corner(&mut self, corner: Corner, picture: (u32, u32), own: f64) {
        let (w, h) = self.size_in(picture, own);
        let margin = f64::from(picture.0.min(picture.1)) * 0.03;
        let near = |side: u32, size: u32| {
            let at = (margin + f64::from(size) / 2.0) / f64::from(side.max(1));
            (at.min(0.5) * 1000.0).round() as u16
        };
        let (x, y) = (near(picture.0, w), near(picture.1, h));
        self.x = if corner.is_right() { WHOLE - x } else { x };
        self.y = if corner.is_bottom() { WHOLE - y } else { y };
    }

    pub fn clamped(mut self) -> Self {
        self.x = self.x.min(WHOLE);
        self.y = self.y.min(WHOLE);
        self.size = self.size.clamp(*Self::SIZES.start(), *Self::SIZES.end());
        if self.aspect != 0 {
            self.aspect = self.aspect.clamp(200, 5000);
        }
        self.round = self.round.min(100);
        self.zoom = self.zoom.clamp(100, 400);
        self.pan_x = self.pan_x.min(100);
        self.pan_y = self.pan_y.min(100);
        self
    }
}

/// Pictures of the camera without a break. An unplugged camera leaves a gap between two.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Film {
    /// Name in the folder of the layers, see `folder`.
    pub file: String,
    /// How much later than the clip it begins.
    pub offset_ms: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Shown {
    Camera(Vec<Film>),
    /// Name in the folder of the layers.
    Picture(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Layer {
    pub what: Shown,
    #[serde(default)]
    pub place: Place,
    /// Turned off in this clip; it can be turned on again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
}

impl Layer {
    /// Names of its files.
    pub fn files(&self) -> impl Iterator<Item = &str> {
        let (films, picture) = match &self.what {
            Shown::Camera(films) => (films.as_slice(), None),
            Shown::Picture(file) => (&[][..], Some(file.as_str())),
        };
        films.iter().map(|f| f.file.as_str()).chain(picture)
    }

    pub fn is_camera(&self) -> bool {
        matches!(self.what, Shown::Camera(_))
    }
}

/// The files of the layers of all clips. `library`: the folder with the clips.
pub fn folder(library: &Path) -> PathBuf {
    library.join(".medalcraft").join("layers")
}

/// The same for a clip or a file made of it, wherever in the library it lies.
pub fn folder_of(clip: &Path) -> Option<PathBuf> {
    clip.ancestors().skip(1).map(folder).find(|f| f.is_dir())
}

/// Only a plain name: a description from another computer must not lead out of the folder.
pub fn is_plain_name(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('.') && !name.contains(['/', '\\', ':'])
}

/// The camera, off until the user turns it on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CameraSettings {
    pub enabled: bool,
    /// See `video::Camera::id`.
    pub device: String,
    /// Shown while it is not connected.
    pub name: String,
    pub fps: u32,
    /// Bounding box, like in `CaptureSettings`.
    pub width: u32,
    pub height: u32,
    pub bitrate: u32,
    pub place: Place,
}

impl Default for CameraSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            device: String::new(),
            name: String::new(),
            fps: 30,
            width: 1280,
            height: 720,
            bitrate: 3_000_000,
            // The lower right corner
            place: Place {
                x: 871,
                y: 857,
                aspect: 1778,
                round: 20,
                mirror: true,
                ..Place::default()
            },
        }
    }
}

/// An own picture over every new clip.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PictureSettings {
    pub enabled: bool,
    pub file: PathBuf,
    pub place: Place,
}

impl Default for PictureSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            file: PathBuf::new(),
            place: Place {
                x: 110,
                y: 120,
                size: 160,
                ..Place::default()
            },
        }
    }
}

/// A text over every new clip. Its times mean nothing here: it is there the whole time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TextSettings {
    pub enabled: bool,
    pub text: TextOverlay,
}

impl Default for TextSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            text: TextOverlay {
                y: 92,
                size: 5,
                ..TextOverlay::default()
            },
        }
    }
}

/// What new clips, recordings and screenshots get over their picture.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LayerSettings {
    pub camera: CameraSettings,
    pub picture: PictureSettings,
    pub text: TextSettings,
}

impl LayerSettings {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn validate(&self) -> Result<()> {
        let c = &self.camera;
        if c.enabled && c.device.trim().is_empty() {
            return Err(Error::config("layers.camera.device is not chosen"));
        }
        if !(1..=60).contains(&c.fps) {
            return Err(Error::config("layers.camera.fps must be in 1..=60"));
        }
        for (name, v) in [("width", c.width), ("height", c.height)] {
            if !(64..=4096).contains(&v) || !v.is_multiple_of(2) {
                return Err(Error::config(format!(
                    "layers.camera.{name} must be an even value in 64..=4096"
                )));
            }
        }
        if !(200_000..=30_000_000).contains(&c.bitrate) {
            return Err(Error::config(
                "layers.camera.bitrate must be in 0.2..=30 Mbit/s",
            ));
        }
        if self.picture.enabled && self.picture.file.as_os_str().is_empty() {
            return Err(Error::config("layers.picture.file is not chosen"));
        }
        Ok(())
    }

    fn text(&self) -> Option<TextOverlay> {
        let t = &self.text;
        let shown = t.enabled && !t.text.text.trim().is_empty();
        shown.then(|| TextOverlay {
            start_ms: 0,
            end_ms: 0,
            ..t.text.clone()
        })
    }

    /// The first edit of a new clip. `picture` is the name of the copy of the own one.
    pub fn edit(&self, films: Vec<Film>, picture: Option<String>) -> Option<ClipEdit> {
        let picture = picture.map(|file| Layer {
            what: Shown::Picture(file),
            place: self.picture.place.clamped(),
            hidden: false,
        });
        let camera = (!films.is_empty()).then(|| Layer {
            what: Shown::Camera(films),
            place: self.camera.place.clamped(),
            hidden: false,
        });
        let edit = ClipEdit {
            layers: camera.into_iter().chain(picture).collect(),
            texts: self.text().into_iter().collect(),
            ..ClipEdit::default()
        };
        (edit != ClipEdit::default()).then_some(edit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_layer_keeps_its_look_in_every_shape_of_the_picture() {
        let mut place = Place {
            size: 300,
            aspect: 1778,
            ..Place::default()
        };
        for picture in [(1920, 1080), (1080, 1920), (1000, 1000), (3440, 1440)] {
            let (w, h) = place.size_in(picture, 1.0);
            assert!(w % 2 == 0 && h % 2 == 0);
            assert!((f64::from(w) / f64::from(h) - 1.778).abs() < 0.03);
            for corner in Corner::ALL {
                place.to_corner(corner, picture, 1.0);
                let (x, y) = place.middle_in(picture);
                assert!(
                    x >= w / 2 && x + w / 2 <= picture.0,
                    "{corner:?} {picture:?}"
                );
                assert!(
                    y >= h / 2 && y + h / 2 <= picture.1,
                    "{corner:?} {picture:?}"
                );
                assert_eq!(x > picture.0 / 2, corner.is_right());
                assert_eq!(y > picture.1 / 2, corner.is_bottom());
            }
        }
        // Its own shape, when nobody chose another one.
        place.aspect = 0;
        let (w, h) = place.size_in((1920, 1080), 0.5);
        assert!(h.abs_diff(w * 2) <= 2);
    }

    #[test]
    fn everything_is_off_until_it_is_chosen() {
        let s = LayerSettings::default();
        assert!(s.validate().is_ok() && s.is_default());
        assert_eq!(s.edit(Vec::new(), None), None);
        let mut on = s.clone();
        on.camera.enabled = true;
        assert!(on.validate().is_err(), "no camera was chosen");
        on.camera.device = "camera".into();
        assert!(on.validate().is_ok());
        on.picture.enabled = true;
        assert!(on.validate().is_err(), "no picture was chosen");
    }

    #[test]
    fn a_new_clip_gets_what_was_set() {
        let mut s = LayerSettings::default();
        s.text.enabled = true;
        assert_eq!(s.edit(Vec::new(), None), None, "an empty text");
        s.text.text.text = "me".into();
        let film = Film {
            file: "a.mp4".into(),
            offset_ms: -40,
        };
        let edit = s.edit(vec![film], Some("logo.png".into())).unwrap();
        assert_eq!(edit.texts[0].text, "me");
        let files: Vec<_> = edit.layers.iter().flat_map(Layer::files).collect();
        assert_eq!(files, ["a.mp4", "logo.png"]);
        assert!(edit.layers[0].is_camera());
        // An older version reads the rest of such an edit.
        let text = serde_json::to_string(&edit).unwrap();
        assert_eq!(serde_json::from_str::<ClipEdit>(&text).unwrap(), edit);
    }

    #[test]
    fn a_name_never_leads_out_of_the_folder() {
        assert!(is_plain_name("camera-1.mp4"));
        for bad in ["", ".", "..", "../a", "a/b", r"a\b", "C:a", ".hidden"] {
            assert!(!is_plain_name(bad), "{bad}");
        }
    }
}
