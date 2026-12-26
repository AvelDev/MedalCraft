//! Updates of the installed application: a signed description of a release, the decision
//! whether to take it, the download and the start of the installer. Nothing here runs by
//! itself, and no package contains it: see docs/aktualizacje.md.
#[cfg(feature = "http")]
pub mod http;
pub mod install;
pub mod manifest;
pub mod place;
pub mod policy;

use async_trait::async_trait;
use manifest::{Channel, Manifest, Package};
use semver::Version;
use std::path::PathBuf;

/// The answer to a question about updates, or why there is none.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("the signature of the update is wrong")]
    Signature,
    #[error("the description of the update is wrong: {0}")]
    Manifest(String),
    /// Somebody shows an older release again.
    #[error("the update is older than one seen before")]
    Rollback,
    #[error("the file of the update differs from its description")]
    Damaged,
    #[error("no update: {0}")]
    Network(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, Error>;

/// Where the files come from.
#[async_trait]
pub trait Source: Send + Sync {
    /// Gives the pieces of a file until its end or until `take` refuses one.
    async fn read(
        &self,
        address: &str,
        take: &mut (dyn for<'b> FnMut(&'b [u8]) -> Result<()> + Send),
    ) -> Result<()>;
}

/// Longer than any honest description.
const MAX_TEXT: usize = 64 * 1024;

async fn small(source: &dyn Source, address: &str) -> Result<Vec<u8>> {
    let mut all = Vec::new();
    let mut take = |piece: &[u8]| {
        if all.len() + piece.len() > MAX_TEXT {
            return Err(Error::Manifest("too long".into()));
        }
        all.extend_from_slice(piece);
        Ok(())
    };
    source.read(address, &mut take).await?;
    Ok(all)
}

/// Everything fixed when the application is built.
#[derive(Clone, Debug)]
pub struct Config {
    /// Of minisign, the second line of its `.pub` file.
    pub public_key: String,
    /// The signature is under the same address with `.minisig` at the end.
    pub manifest: String,
    pub channel: Channel,
    pub current: Version,
    /// Private folder of the user for the download and for what was seen.
    pub folder: PathBuf,
}

/// A newer release for this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Update {
    pub version: Version,
    pub package: Package,
}

/// Ask once. `None`: there is nothing newer.
pub async fn check(config: &Config, source: &dyn Source) -> Result<Option<Update>> {
    if place::here().way() == place::Way::Store {
        return Ok(None);
    }
    ask(config, source).await
}

/// The part of `check` that does not depend on this computer.
async fn ask(config: &Config, source: &dyn Source) -> Result<Option<Update>> {
    let text = small(source, &config.manifest).await?;
    let signature = small(source, &format!("{}.minisig", config.manifest)).await?;
    manifest::verify(&config.public_key, &text, &signature)?;
    let manifest = Manifest::parse(&text)?;
    choose(config, &manifest)
}

/// The part of `ask` after the signature.
fn choose(config: &Config, manifest: &Manifest) -> Result<Option<Update>> {
    let seen = policy::Seen::open(&config.folder);
    if !policy::is_wanted(
        &config.current,
        seen.newest().as_ref(),
        config.channel,
        manifest,
    )? {
        return Ok(None);
    }
    seen.remember(&manifest.version)?;
    let package = manifest.packages.iter().find(|p| p.target == TARGET);
    Ok(package.map(|package| Update {
        version: manifest.version.clone(),
        package: package.clone(),
    }))
}

/// Name in the manifest of the package that this build can install.
pub const TARGET: &str = "windows-x86_64-setup";

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// Files of a server that does not exist.
    struct Files(HashMap<String, Vec<u8>>);

    #[async_trait]
    impl Source for Files {
        async fn read(
            &self,
            address: &str,
            take: &mut (dyn for<'b> FnMut(&'b [u8]) -> Result<()> + Send),
        ) -> Result<()> {
            let file = self.0.get(address);
            let file = file.ok_or_else(|| Error::Network("404".into()))?;
            file.chunks(1000).try_for_each(take)
        }
    }

    fn config(folder: &std::path::Path) -> Config {
        Config {
            public_key: manifest::tests::KEY.into(),
            manifest: "https://example.invalid/alpha.json".into(),
            channel: Channel::Alpha,
            current: Version::parse("0.1.0-alpha.6").unwrap(),
            folder: folder.into(),
        }
    }

    #[tokio::test]
    async fn nothing_is_read_before_the_signature_is_checked() {
        let dir = tempfile::tempdir().unwrap();
        let config = config(dir.path());
        let mut files = HashMap::new();
        files.insert(
            config.manifest.clone(),
            manifest::tests::text("0.1.0-alpha.7"),
        );
        let ask = async |files: &HashMap<_, _>| super::ask(&config, &Files(files.clone())).await;
        assert!(matches!(ask(&files).await, Err(Error::Network(_))));
        // A good signature, but of another file.
        let other = manifest::tests::SIGNATURE_OF_TEST.as_bytes().to_vec();
        files.insert(format!("{}.minisig", config.manifest), other);
        assert!(matches!(ask(&files).await, Err(Error::Signature)));
        // The right file for that signature is not a manifest.
        files.insert(config.manifest.clone(), b"test".to_vec());
        assert!(matches!(ask(&files).await, Err(Error::Manifest(_))));
        files.insert(config.manifest.clone(), vec![b' '; MAX_TEXT + 1]);
        assert!(matches!(ask(&files).await, Err(Error::Manifest(_))));
    }

    #[test]
    fn a_release_seen_once_is_the_oldest_accepted() {
        let dir = tempfile::tempdir().unwrap();
        let config = config(dir.path());
        let ask = |version: &str| {
            let manifest = Manifest::parse(&manifest::tests::text(version)).unwrap();
            choose(&config, &manifest)
        };
        assert_eq!(ask("0.1.0-alpha.6").unwrap(), None);
        let newer = ask("0.1.0-alpha.10").unwrap().unwrap();
        assert_eq!(newer.version.to_string(), "0.1.0-alpha.10");
        assert!(matches!(ask("0.1.0-alpha.9"), Err(Error::Rollback)));
        assert!(ask("0.1.0-alpha.10").unwrap().is_some());
    }
}
