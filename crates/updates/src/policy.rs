//! Whether to take a release, and when to install it.
use super::{
    Error, Result,
    manifest::{Channel, Manifest},
};
use semver::Version;
use std::path::{Path, PathBuf};

/// Never backwards: not below the running version, and not below one shown before, because
/// an old description keeps its good signature.
pub fn is_wanted(
    current: &Version,
    seen: Option<&Version>,
    channel: Channel,
    offered: &Manifest,
) -> Result<bool> {
    if offered.channel != channel {
        return Err(Error::Manifest("another channel".into()));
    }
    if seen.is_some_and(|s| offered.version < *s) {
        return Err(Error::Rollback);
    }
    Ok(offered.version > *current)
}

/// The newest release that this computer was shown.
pub struct Seen(PathBuf);

impl Seen {
    pub fn open(folder: &Path) -> Self {
        Self(folder.join("newest.txt"))
    }

    pub fn newest(&self) -> Option<Version> {
        let text = std::fs::read_to_string(&self.0).ok()?;
        Version::parse(text.trim()).ok()
    }

    pub fn remember(&self, version: &Version) -> Result<()> {
        if self.newest().is_some_and(|n| n >= *version) {
            return Ok(());
        }
        if let Some(folder) = self.0.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let new = self.0.with_extension("new");
        std::fs::write(&new, version.to_string())?;
        Ok(std::fs::rename(new, &self.0)?)
    }
}

/// What the application is doing now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Work {
    /// The replay buffer runs: a clip of the last seconds would be lost.
    pub capturing: bool,
    pub recording: bool,
    /// Files being written, made or sent.
    pub files: usize,
}

impl Work {
    /// Ending the application now takes nothing from the user.
    pub fn may_end(self) -> bool {
        self == Self::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::tests::text;

    #[test]
    fn compares_versions_with_names() {
        let offered = |v: &str| Manifest::parse(&text(v)).unwrap();
        let wanted = |current: &str, new: &str| {
            let current = Version::parse(current).unwrap();
            is_wanted(&current, None, Channel::Alpha, &offered(new)).unwrap()
        };
        // From the oldest.
        let order = [
            "0.1.0-alpha.2",
            "0.1.0-alpha.9",
            "0.1.0-alpha.10",
            "0.1.0-beta.1",
            "0.1.0-rc.1",
            "0.1.0",
            "0.1.1-alpha.1",
            "0.2.0",
        ];
        for (i, old) in order.iter().enumerate() {
            for (j, new) in order.iter().enumerate() {
                assert_eq!(wanted(old, new), j > i, "{old} -> {new}");
            }
        }
    }

    #[test]
    fn a_channel_takes_only_its_own_description() {
        let offered = Manifest::parse(&text("0.1.0-alpha.7")).unwrap();
        let current = Version::new(0, 0, 1);
        for channel in [Channel::Beta, Channel::Stable] {
            assert!(is_wanted(&current, None, channel, &offered).is_err());
        }
    }

    #[test]
    fn waits_for_the_end_of_the_work() {
        assert!(Work::default().may_end());
        for busy in [
            Work {
                capturing: true,
                ..Work::default()
            },
            Work {
                recording: true,
                ..Work::default()
            },
            Work {
                files: 1,
                ..Work::default()
            },
        ] {
            assert!(!busy.may_end());
        }
    }

    #[test]
    fn a_broken_memory_is_like_none() {
        let dir = tempfile::tempdir().unwrap();
        let seen = Seen::open(&dir.path().join("updates"));
        assert_eq!(seen.newest(), None);
        seen.remember(&Version::new(1, 0, 0)).unwrap();
        seen.remember(&Version::new(0, 9, 0)).unwrap();
        assert_eq!(seen.newest(), Some(Version::new(1, 0, 0)));
        std::fs::write(&seen.0, "x").unwrap();
        assert_eq!(seen.newest(), None);
    }
}
