//! Non-destructive clip edits. The source file never changes; an edit is stored next to the
//! clip and applied when a finished file is rendered.
use crate::{Result, media::Clip};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::{path::PathBuf, sync::Arc};
use tokio_util::sync::CancellationToken;

/// Shortest clip the editor produces.
pub const MIN_LENGTH_MS: u64 = 500;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Ratio {
    #[default]
    Original,
    /// 9:16
    Vertical,
    /// 1:1
    Square,
    /// 4:5
    Portrait,
}

impl Ratio {
    pub fn parts(self) -> Option<(u32, u32)> {
        match self {
            Self::Original => None,
            Self::Vertical => Some((9, 16)),
            Self::Square => Some((1, 1)),
            Self::Portrait => Some((4, 5)),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TextStyle {
    #[default]
    Shadow,
    Box,
    Outline,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TextOverlay {
    pub text: String,
    /// Centre of the text in percent of the finished picture.
    pub x: u8,
    pub y: u8,
    /// Font size in percent of the picture height.
    pub size: u8,
    /// 0xRRGGBB
    pub color: u32,
    pub style: TextStyle,
    pub start_ms: u64,
    pub end_ms: u64,
}

impl Default for TextOverlay {
    fn default() -> Self {
        Self {
            text: String::new(),
            x: 50,
            y: 50,
            size: 9,
            color: 0xff_ff_ff,
            style: TextStyle::Shadow,
            start_ms: 0,
            end_ms: 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClipEdit {
    pub start_ms: u64,
    pub end_ms: u64,
    pub ratio: Ratio,
    /// Horizontal position of the crop: 0 = left edge, 100 = right edge.
    pub pan: u8,
    /// Percent, 100 = unchanged.
    pub brightness: u16,
    pub contrast: u16,
    pub saturation: u16,
    pub texts: Vec<TextOverlay>,
    pub game_volume: u16,
    pub mic_volume: u16,
    pub game_muted: bool,
    pub mic_muted: bool,
}

impl Default for ClipEdit {
    fn default() -> Self {
        Self {
            start_ms: 0,
            end_ms: 0,
            ratio: Ratio::Original,
            pan: 50,
            brightness: 100,
            contrast: 100,
            saturation: 100,
            texts: Vec::new(),
            game_volume: 100,
            mic_volume: 100,
            game_muted: false,
            mic_muted: false,
        }
    }
}

impl ClipEdit {
    pub fn whole(duration_ms: u64) -> Self {
        Self {
            end_ms: duration_ms,
            ..Self::default()
        }
    }

    /// Does nothing to a clip of this length.
    pub fn is_noop(&self, duration_ms: u64) -> bool {
        *self == Self::whole(duration_ms)
    }

    pub fn length_ms(&self) -> u64 {
        self.end_ms.saturating_sub(self.start_ms)
    }

    /// Force values read from disk or the UI into the range valid for this clip.
    pub fn clamped(mut self, duration_ms: u64) -> Self {
        if self.end_ms == 0 || self.end_ms > duration_ms {
            self.end_ms = duration_ms;
        }
        let min = MIN_LENGTH_MS.min(duration_ms);
        self.start_ms = self.start_ms.min(self.end_ms.saturating_sub(min));
        self.end_ms = self.end_ms.max(self.start_ms + min);
        self.pan = self.pan.min(100);
        self.brightness = self.brightness.clamp(50, 150);
        self.contrast = self.contrast.clamp(50, 150);
        self.saturation = self.saturation.min(200);
        self.game_volume = self.game_volume.min(150);
        self.mic_volume = self.mic_volume.min(150);
        for t in &mut self.texts {
            t.x = t.x.min(100);
            t.y = t.y.min(100);
            t.size = t.size.clamp(3, 20);
            t.color &= 0xff_ff_ff;
            if t.end_ms == 0 || t.end_ms > duration_ms {
                t.end_ms = duration_ms;
            }
            t.start_ms = t.start_ms.min(t.end_ms);
        }
        self
    }
}

/// Fraction in 0.0..=1.0.
pub type RenderProgress = Arc<dyn Fn(f32) + Send + Sync>;

/// Renders an edited clip into a new file. The destination appears only when complete.
#[async_trait]
pub trait ClipEditor: Send + Sync {
    async fn render(
        &self,
        source: PathBuf,
        edit: ClipEdit,
        destination: PathBuf,
        progress: RenderProgress,
        cancel: CancellationToken,
    ) -> Result<Clip>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamps_to_the_clip() {
        let e = ClipEdit {
            start_ms: 9_900,
            end_ms: 50_000,
            pan: 200,
            brightness: 900,
            ..ClipEdit::default()
        }
        .clamped(10_000);
        assert_eq!((e.start_ms, e.end_ms), (9_500, 10_000));
        assert_eq!((e.pan, e.brightness), (100, 150));
        let short = ClipEdit::default().clamped(200);
        assert_eq!((short.start_ms, short.end_ms), (0, 200));
    }

    #[test]
    fn noop_only_without_changes() {
        assert!(ClipEdit::whole(5_000).is_noop(5_000));
        let mut e = ClipEdit::whole(5_000);
        e.mic_muted = true;
        assert!(!e.is_noop(5_000));
    }
}
