//! Brings the installer to the disk and starts it.
use super::{Error, Package, Result, Source, Update};
use sha2::{Digest, Sha256};
use std::{
    ffi::OsString,
    fs::{File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
};

/// A downloaded installer. Whoever starts it checks it once more.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ready {
    pub update: Update,
    file: PathBuf,
}

fn hex(digest: &[u8]) -> String {
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// `folder` belongs to updates alone: files of older ones are removed from it.
pub async fn download(update: &Update, folder: &Path, source: &dyn Source) -> Result<Ready> {
    std::fs::create_dir_all(folder)?;
    let file = folder.join(format!("MedalCraft-{}-setup.exe", update.version));
    let ready = Ready {
        update: update.clone(),
        file: file.clone(),
    };
    if open(&ready.file, &update.package).is_ok() {
        return Ok(ready);
    }
    clean(folder);
    let part = file.with_extension("part");
    let result = bring(&update.package, &part, source).await;
    if result.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    result?;
    std::fs::rename(&part, &file)?;
    Ok(ready)
}

async fn bring(package: &Package, part: &Path, source: &dyn Source) -> Result<()> {
    let mut out = OpenOptions::new().write(true).create_new(true).open(part)?;
    let (mut size, mut hash) = (0, Sha256::new());
    let mut take = |piece: &[u8]| {
        size += piece.len() as u64;
        if size > package.size {
            return Err(Error::Damaged);
        }
        hash.update(piece);
        Ok(out.write_all(piece)?)
    };
    source.read(&package.url, &mut take).await?;
    if size != package.size || hex(&hash.finalize()) != package.sha256 {
        return Err(Error::Damaged);
    }
    out.sync_all()?;
    Ok(())
}

/// Removes installers that are not needed any more, also after an update.
pub fn clean(folder: &Path) {
    for file in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let name = file.file_name().to_string_lossy().into_owned();
        if name.starts_with("MedalCraft-") && (name.ends_with(".exe") || name.ends_with(".part")) {
            let _ = std::fs::remove_file(file.path());
        }
    }
}

/// The file with its content checked. Nobody can change it while it is open.
fn open(file: &Path, package: &Package) -> Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        const FILE_SHARE_READ: u32 = 1;
        std::os::windows::fs::OpenOptionsExt::share_mode(&mut options, FILE_SHARE_READ);
    }
    let mut opened = options.open(file)?;
    if opened.metadata()?.len() != package.size {
        return Err(Error::Damaged);
    }
    let (mut hash, mut piece) = (Sha256::new(), vec![0; 1 << 16]);
    loop {
        match opened.read(&mut piece)? {
            0 => break,
            n => hash.update(&piece[..n]),
        }
    }
    if hex(&hash.finalize()) != package.sha256 {
        return Err(Error::Damaged);
    }
    Ok(opened)
}

/// For installer/medalcraft.iss. It ends a copy of the application that still runs, and with
/// `start_again` starts the new one in the background.
fn arguments(start_again: bool) -> Vec<OsString> {
    let mut all = vec![
        "/VERYSILENT",
        "/SUPPRESSMSGBOXES",
        "/NORESTART",
        "/CURRENTUSER",
    ];
    if start_again {
        all.push("/startagain=1");
    }
    all.into_iter().map(Into::into).collect()
}

impl Ready {
    /// The last thing the application does: the engine has ended and every file is written,
    /// see `policy::Work`.
    pub fn start(&self, start_again: bool) -> Result<()> {
        self.start_with(|file| {
            let mut installer = std::process::Command::new(file);
            installer.args(arguments(start_again)).spawn().map(|_| ())
        })
    }

    fn start_with(&self, run: impl FnOnce(&Path) -> std::io::Result<()>) -> Result<()> {
        // Open until the system has read the program.
        let _same = open(&self.file, &self.update.package)?;
        Ok(run(&self.file)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use std::cell::Cell;

    struct One(&'static [u8]);

    #[async_trait]
    impl Source for One {
        async fn read(
            &self,
            _: &str,
            take: &mut (dyn for<'b> FnMut(&'b [u8]) -> Result<()> + Send),
        ) -> Result<()> {
            self.0.chunks(3).try_for_each(take)
        }
    }

    fn update(content: &[u8]) -> Update {
        Update {
            version: semver::Version::new(0, 2, 0),
            package: Package {
                target: crate::TARGET.into(),
                url: "https://example.invalid/setup.exe".into(),
                size: content.len() as u64,
                sha256: hex(&Sha256::digest(content)),
            },
        }
    }

    fn names(folder: &Path) -> Vec<String> {
        let files = std::fs::read_dir(folder).unwrap().flatten();
        let mut names: Vec<String> = files
            .map(|f| f.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[tokio::test]
    async fn keeps_only_the_right_file() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("updates");
        let wanted = update(b"installer");
        for wrong in [&b"installed"[..], b"installer and more", b"install", b""] {
            let result = download(&wanted, &folder, &One(wrong)).await;
            assert!(matches!(result, Err(Error::Damaged)));
            assert!(names(&folder).is_empty(), "nothing is left");
        }
        // An older one goes away, other files stay.
        std::fs::write(folder.join("MedalCraft-0.1.0-setup.exe"), "old").unwrap();
        std::fs::write(folder.join("newest.txt"), "0.2.0").unwrap();
        let ready = download(&wanted, &folder, &One(b"installer"))
            .await
            .unwrap();
        assert_eq!(names(&folder), ["MedalCraft-0.2.0-setup.exe", "newest.txt"]);
        // The second time nothing is downloaded.
        let again = download(&wanted, &folder, &One(b"")).await.unwrap();
        assert_eq!(again, ready);
    }

    #[tokio::test]
    async fn starts_only_what_was_checked() {
        let dir = tempfile::tempdir().unwrap();
        let ready = download(&update(b"installer"), dir.path(), &One(b"installer"))
            .await
            .unwrap();
        let ran = Cell::new(0);
        let run = |file: &Path| {
            ran.set(ran.get() + 1);
            // Another program may read it, but not change it.
            assert_eq!(std::fs::read(file).unwrap(), b"installer");
            #[cfg(windows)]
            assert!(std::fs::write(file, "other").is_err());
            Ok(())
        };
        ready.start_with(run).unwrap();
        std::fs::write(&ready.file, "malicious").unwrap();
        assert!(matches!(ready.start_with(run), Err(Error::Damaged)));
        std::fs::remove_file(&ready.file).unwrap();
        assert!(ready.start_with(run).is_err());
        assert_eq!(ran.get(), 1);
    }

    #[test]
    fn asks_nobody() {
        let words = |again| arguments(again).join(std::ffi::OsStr::new(" "));
        assert_eq!(
            words(false),
            "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /CURRENTUSER"
        );
        assert!(words(true).to_string_lossy().ends_with(" /startagain=1"));
    }
}
