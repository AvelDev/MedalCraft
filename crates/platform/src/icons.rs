//! Icons of programs and games, kept as small pictures next to the clips. They stay when the
//! program is gone, and nothing is asked over the network.
use medalcraft_core::library::{Icon, IconStore, icon_path};
use std::{
    fs::File,
    io::BufWriter,
    path::{Path, PathBuf},
};

/// Large enough for a list on a screen scaled twice.
#[cfg(all(target_os = "windows", feature = "windows-native"))]
const SIZE: u32 = 64;

/// The icon of a program from its own file; `None` where the system keeps none there.
pub fn of_program(program: &Path) -> Option<Icon> {
    #[cfg(all(target_os = "windows", feature = "windows-native"))]
    return crate::windows::icon::of_program(program, SIZE);
    #[cfg(not(all(target_os = "windows", feature = "windows-native")))]
    {
        let _ = program;
        None
    }
}

pub struct LocalIcons {
    /// Folder with the clips.
    library: PathBuf,
}

impl LocalIcons {
    pub fn new(library: PathBuf) -> Self {
        Self { library }
    }

    fn write(to: &Path, icon: &Icon) -> Result<(), Box<dyn std::error::Error>> {
        if let Some(folder) = to.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let part = to.with_extension("tmp");
        let mut encoder = png::Encoder::new(
            BufWriter::new(File::create(&part)?),
            icon.width,
            icon.height,
        );
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(&icon.rgba)?;
        writer.finish()?;
        Ok(std::fs::rename(&part, to)?)
    }
}

impl IconStore for LocalIcons {
    fn keep(&self, key: &str, program: &Path) {
        let to = icon_path(&self.library, key);
        let made = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
        // A new version of a program may have a new icon.
        let fresh = match (made(&to), made(program)) {
            (Some(kept), Some(program)) => kept >= program,
            (kept, None) => kept.is_some(),
            (None, _) => false,
        };
        if fresh {
            return;
        }
        let Some(icon) = of_program(program) else {
            return;
        };
        if let Err(e) = Self::write(&to, &icon) {
            tracing::debug!(error = %e, "an icon was not kept");
        }
    }
}

#[cfg(all(test, target_os = "windows", feature = "windows-native"))]
mod tests {
    use super::*;
    use medalcraft_core::library::program_icon_key;

    #[test]
    fn an_icon_stays_without_its_program() {
        let dir = tempfile::tempdir().unwrap();
        let windows = std::env::var_os("SystemRoot").unwrap();
        let program = dir.path().join("Gra.exe");
        std::fs::copy(Path::new(&windows).join("explorer.exe"), &program).unwrap();
        let store = LocalIcons::new(dir.path().join("clips"));
        let key = program_icon_key("Gra.exe");
        store.keep(&key, &program);
        let kept = icon_path(&dir.path().join("clips"), &key);
        let mut reader = png::Decoder::new(std::io::BufReader::new(File::open(&kept).unwrap()))
            .read_info()
            .unwrap();
        let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut pixels).unwrap();
        assert_eq!((info.width, info.height), (SIZE, SIZE));
        assert_eq!(pixels, of_program(&program).unwrap().rgba);
        std::fs::remove_file(&program).unwrap();
        store.keep(&key, &program);
        assert!(kept.is_file());
        // Without an icon there is nothing, and no leftovers.
        store.keep(&program_icon_key("x.exe"), Path::new("C:/nothing/x.exe"));
        assert_eq!(
            std::fs::read_dir(kept.parent().unwrap()).unwrap().count(),
            1
        );
    }
}
