//! The description of a release, made by scripts/update-manifest.ps1.
use super::{Error, Result};
use minisign_verify::{PublicKey, Signature};
use semver::Version;
use serde::Deserialize;

/// A newer format means a release that this version cannot install by itself.
pub const FORMAT: u32 = 1;
/// The installer has some 60 MB.
const MAX_SIZE: u64 = 1 << 30;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    Alpha,
    Beta,
    Stable,
}

impl Channel {
    /// Everybody gets at least as finished a version as asked for.
    fn allows(self, version: &Version) -> bool {
        let kind = version.pre.split('.').next().unwrap_or_default();
        match self {
            Self::Alpha => ["", "alpha", "beta", "rc"].contains(&kind),
            Self::Beta => ["", "beta", "rc"].contains(&kind),
            Self::Stable => kind.is_empty(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Package {
    /// System and kind, see `TARGET`.
    pub target: String,
    pub url: String,
    /// In bytes.
    pub size: u64,
    /// 64 small hexadecimal digits.
    pub sha256: String,
}

/// Unknown keys are allowed: a later version may add some.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Manifest {
    pub format: u32,
    pub channel: Channel,
    pub version: Version,
    pub packages: Vec<Package>,
}

impl Manifest {
    /// Only for a text with a good signature.
    pub(crate) fn parse(text: &[u8]) -> Result<Self> {
        let wrong = |why: &str| Error::Manifest(why.into());
        let manifest: Self =
            serde_json::from_slice(text).map_err(|e| Error::Manifest(e.to_string()))?;
        if manifest.format != FORMAT {
            return Err(wrong("another format"));
        }
        // Such a part does not count in comparisons.
        if !manifest.version.build.is_empty() {
            return Err(wrong("a version with a build number"));
        }
        if !manifest.channel.allows(&manifest.version) {
            return Err(wrong("the version is not for this channel"));
        }
        for p in &manifest.packages {
            let hex = |c: u8| c.is_ascii_digit() || (b'a'..=b'f').contains(&c);
            if p.sha256.len() != 64 || !p.sha256.bytes().all(hex) {
                return Err(wrong("not a SHA-256"));
            }
            if p.size == 0 || p.size > MAX_SIZE {
                return Err(wrong("an odd size"));
            }
            if !p.url.starts_with("https://") {
                return Err(wrong("an address without https"));
            }
        }
        Ok(manifest)
    }
}

/// `signature` is the whole `.minisig` file. Only the newer kind, over the hash of the file.
pub fn verify(public_key: &str, text: &[u8], signature: &[u8]) -> Result<()> {
    let key = PublicKey::from_base64(public_key.trim());
    let signature = std::str::from_utf8(signature)
        .ok()
        .and_then(|s| Signature::decode(s).ok());
    match (key, signature) {
        (Ok(key), Some(signature)) => key
            .verify(text, &signature, false)
            .map_err(|_| Error::Signature),
        _ => Err(Error::Signature),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The example from the documentation of minisign-verify. Nobody here has its private key
    /// and none is needed: the signed file is the word “test”.
    pub const KEY: &str = "RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3";
    pub const SIGNATURE_OF_TEST: &str = "untrusted comment: signature from minisign secret key
RUQf6LRCGA9i559r3g7V1qNyJDApGip8MfqcadIgT9CuhV3EMhHoN1mGTkUidF/z7SrlQgXdy8ofjb7bNJJylDOocrCo8KLzZwo=
trusted comment: timestamp:1633700835\tfile:test\tprehashed
wLMDjy9FLAuxZ3q4NlEvkgtyhrr0gtTu6KC4KBJdITbbOeAi1zBIYo0v4iTgt8jJpIidRJnp94ABQkJAgAooBQ==";

    pub fn text(version: &str) -> Vec<u8> {
        format!(
            r#"{{"format": 1, "channel": "alpha", "version": "{version}", "later": true,
            "packages": [{{"target": "{}", "url": "https://example.invalid/setup.exe",
            "size": 5, "sha256": "{}"}}]}}"#,
            crate::TARGET,
            "0".repeat(64)
        )
        .into_bytes()
    }

    #[test]
    fn checks_the_signature() {
        let good = SIGNATURE_OF_TEST.as_bytes();
        verify(KEY, b"test", good).unwrap();
        let refused = |key: &str, text: &[u8], signature: &[u8]| {
            assert!(matches!(
                verify(key, text, signature),
                Err(Error::Signature)
            ));
        };
        refused(KEY, b"Test", good);
        refused(KEY, b"test", b"");
        refused("", b"test", good);
        // One letter of the key itself.
        refused(&KEY.replace("53mlY", "53mlZ"), b"test", good);
        // The comment is signed too.
        refused(
            KEY,
            b"test",
            SIGNATURE_OF_TEST
                .replace("file:test", "file:best")
                .as_bytes(),
        );
    }

    #[test]
    fn refuses_a_manifest_that_makes_no_sense() {
        let good = String::from_utf8(text("0.1.0-alpha.7")).unwrap();
        assert!(Manifest::parse(good.as_bytes()).is_ok());
        for (from, to) in [
            ("\"format\": 1", "\"format\": 2"),
            ("https://", "http://"),
            ("\"size\": 5", "\"size\": 0"),
            ("\"size\": 5", "\"size\": 99999999999"),
            ("\"sha256\": \"0", "\"sha256\": \"A"),
            ("\"sha256\": \"0", "\"sha256\": \""),
            ("alpha.7", "alpha.7+3"),
            ("alpha.7", "nightly.7"),
            ("\"alpha\"", "\"stable\""),
            ("\"alpha\"", "\"other\""),
            ("0.1.0-alpha.7", "0.1"),
        ] {
            let bad = good.replacen(from, to, 1);
            assert_ne!(bad, good);
            assert!(Manifest::parse(bad.as_bytes()).is_err(), "{from} -> {to}");
        }
    }
}
