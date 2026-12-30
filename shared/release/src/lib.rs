//! What a release of the agent is made of, signed by whoever publishes it. The server passes it
//! on, but only the publisher's key makes an agent accept it, so a broken-into server cannot put
//! its own program on the devices.

use std::{fmt, str::FromStr};

use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use ring::signature::{ED25519, UnparsedPublicKey};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _};

const FORMAT: u32 = 1;
const PRODUCT: &str = "midas-agent";
/// Keeps a signature from being taken for one of another kind.
const DOMAIN: &[u8] = b"midas agent release v1\0";
/// Bounds for whoever reads one from somebody else.
pub const MAX_DOCUMENT: usize = 64 << 10;
pub const MAX_PACKAGE: u64 = 512 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Not signed by a publisher this program knows, or changed since.
    Signature,
    /// Signed, but not a release this program understands.
    Contents,
    /// The release has nothing for this kind of device.
    Platform,
    /// It is not newer than what runs already.
    NotNewer,
    /// The publisher does not allow going back that far.
    TooOld,
}

impl fmt::Display for Error {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(match self {
            Self::Signature => "the release is not signed by a known publisher",
            Self::Contents => "the release is not in a known form",
            Self::Platform => "the release has no package for this device",
            Self::NotNewer => "the release is not newer",
            Self::TooOld => "the publisher does not allow this version any more",
        })
    }
}

impl std::error::Error for Error {}

/// Three numbers within what the Windows Installer compares.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version(pub u8, pub u8, pub u16);

impl FromStr for Version {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self, Error> {
        fn number<T: FromStr>(part: Option<&str>) -> Option<T> {
            let part = part?;
            let plain = part.bytes().all(|byte| byte.is_ascii_digit())
                && (part.len() == 1 || !part.starts_with('0'));
            plain.then(|| part.parse().ok())?
        }
        let mut parts = text.split('.');
        let version = (|| {
            Some(Self(
                number(parts.next())?,
                number(parts.next())?,
                number(parts.next())?,
            ))
        })();
        version
            .filter(|_| parts.next().is_none())
            .ok_or(Error::Contents)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "{}.{}.{}", self.0, self.1, self.2)
    }
}

impl Serialize for Version {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Version {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        String::deserialize(from)?.parse().map_err(D::Error::custom)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Platform {
    #[serde(rename = "windows-x64-msi")]
    Windows,
    #[serde(rename = "linux-x64-deb")]
    Debian,
    #[serde(rename = "linux-x64-rpm")]
    RedHat,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Package {
    pub platform: Platform,
    pub name: String,
    pub size: u64,
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Release {
    midas_release: u32,
    product: String,
    pub version: Version,
    /// The oldest version a device may return to when this one fails on it.
    pub rollback_to: Version,
    pub created_at: String,
    pub packages: Vec<Package>,
}

impl Release {
    pub fn new(
        version: Version,
        rollback_to: Version,
        created_at: String,
        packages: Vec<Package>,
    ) -> Result<Self, Error> {
        let release = Self {
            midas_release: FORMAT,
            product: PRODUCT.into(),
            version,
            rollback_to,
            created_at,
            packages,
        };
        release.valid().then_some(release).ok_or(Error::Contents)
    }

    fn valid(&self) -> bool {
        let plain = |name: &str| {
            (1..=128).contains(&name.len())
                && !name.starts_with('.')
                && name
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"._-+~".contains(&byte))
        };
        let once = |package: &Package| {
            let same =
                |other: &&Package| other.platform == package.platform || other.name == package.name;
            self.packages.iter().filter(same).count() == 1
        };
        self.midas_release == FORMAT
            && self.product == PRODUCT
            && self.rollback_to <= self.version
            && self.created_at.len() == 20
            && !self.packages.is_empty()
            && self.packages.iter().all(|package| {
                plain(&package.name)
                    && (1..=MAX_PACKAGE).contains(&package.size)
                    && package.sha256.len() == 64
                    && package
                        .sha256
                        .bytes()
                        .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
                    && once(package)
            })
    }

    pub fn package(&self, platform: Platform) -> Result<&Package, Error> {
        self.packages
            .iter()
            .find(|package| package.platform == platform)
            .ok_or(Error::Platform)
    }

    /// The package to go on to. Never an older one, or a stale release would undo a fix.
    pub fn step_from(&self, current: Version, platform: Platform) -> Result<&Package, Error> {
        match self.version > current {
            true => self.package(platform),
            false => Err(Error::NotNewer),
        }
    }

    /// Whether a device this release failed on may return to `previous`.
    pub fn allows_return_to(&self, previous: Version) -> Result<(), Error> {
        match previous >= self.rollback_to {
            true => Ok(()),
            false => Err(Error::TooOld),
        }
    }
}

/// A publisher's public key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Key([u8; 32]);

impl FromStr for Key {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self, Error> {
        let bytes = BASE64.decode(text.trim()).map_err(|_| Error::Signature)?;
        bytes.try_into().map(Self).map_err(|_| Error::Signature)
    }
}

/// The publishers this program was built for: none, unless whoever built it named one.
pub fn publishers() -> Vec<Key> {
    parse_keys(option_env!("MIDAS_RELEASE_KEYS").unwrap_or_default())
}

/// More than one, so that a new key can be known before the old one retires.
fn parse_keys(text: &str) -> Vec<Key> {
    text.split(',').filter_map(|key| key.parse().ok()).collect()
}

/// What travels: the exact signed text and its signature.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Signed {
    pub release: String,
    pub signature: String,
}

/// The bytes the publisher signs, wherever the key is kept.
pub fn to_sign(release: &str) -> Vec<u8> {
    [DOMAIN, release.as_bytes()].concat()
}

impl Signed {
    pub fn new(release: String, signature: &[u8]) -> Self {
        Self {
            release,
            signature: BASE64.encode(signature),
        }
    }

    pub fn parse(text: &[u8]) -> Result<Self, Error> {
        if text.len() > MAX_DOCUMENT {
            return Err(Error::Contents);
        }
        serde_json::from_slice(text).map_err(|_| Error::Contents)
    }

    /// Nothing in the text is looked at before the signature holds.
    pub fn open(&self, publishers: &[Key]) -> Result<Release, Error> {
        let signature = BASE64
            .decode(&self.signature)
            .map_err(|_| Error::Signature)?;
        let message = to_sign(&self.release);
        let known = publishers.iter().any(|key| {
            UnparsedPublicKey::new(&ED25519, &key.0)
                .verify(&message, &signature)
                .is_ok()
        });
        if !known {
            return Err(Error::Signature);
        }
        let release: Release = serde_json::from_str(&self.release).map_err(|_| Error::Contents)?;
        release.valid().then_some(release).ok_or(Error::Contents)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{Ed25519KeyPair, KeyPair};

    fn publisher(seed: u8) -> (Ed25519KeyPair, Key) {
        let pair = Ed25519KeyPair::from_seed_unchecked(&[seed; 32]).unwrap();
        let key = BASE64.encode(pair.public_key()).parse().unwrap();
        (pair, key)
    }

    fn package(platform: Platform, name: &str) -> Package {
        Package {
            platform,
            name: name.into(),
            size: 1000,
            sha256: "ab".repeat(32),
        }
    }

    fn release() -> Release {
        Release::new(
            Version(1, 2, 3),
            Version(1, 1, 0),
            "2026-12-31T10:00:00Z".into(),
            vec![
                package(Platform::Windows, "midas-agent-1.2.3.msi"),
                package(Platform::Debian, "midas-agent_1.2.3-1_amd64.deb"),
            ],
        )
        .unwrap()
    }

    fn signed(pair: &Ed25519KeyPair, text: String) -> Signed {
        let signature = pair.sign(&to_sign(&text));
        Signed::new(text, signature.as_ref())
    }

    #[test]
    fn versions_are_three_plain_numbers_the_windows_installer_can_compare() {
        assert_eq!("0.1.10".parse(), Ok(Version(0, 1, 10)));
        assert!(Version(0, 1, 10) > Version(0, 1, 9) && Version(1, 0, 0) > Version(0, 255, 65535));
        assert_eq!(Version(255, 255, 65535).to_string(), "255.255.65535");
        for text in [
            "",
            "1",
            "1.2",
            "1.2.3.4",
            "1.2.3-rc1",
            "01.2.3",
            "1.2.+3",
            "256.0.0",
            "1.2.65536",
            "1..3",
            " 1.2.3",
        ] {
            assert_eq!(text.parse::<Version>(), Err(Error::Contents), "{text:?}");
        }
    }

    #[test]
    fn only_a_known_publishers_unchanged_release_opens() {
        let ((ours, key), (theirs, other)) = (publisher(1), publisher(2));
        let text = serde_json::to_string(&release()).unwrap();
        let good = signed(&ours, text.clone());
        let sent = Signed::parse(&serde_json::to_vec(&good).unwrap()).unwrap();
        assert_eq!(sent.open(std::slice::from_ref(&key)), Ok(release()));
        assert_eq!(sent.open(&[other.clone(), key.clone()]), Ok(release()));
        assert_eq!(sent.open(&[other]), Err(Error::Signature));
        assert_eq!(sent.open(&[]), Err(Error::Signature), "built without a key");

        let foreign = signed(&theirs, text.clone());
        assert_eq!(
            foreign.open(std::slice::from_ref(&key)),
            Err(Error::Signature)
        );
        let mut changed = good.clone();
        changed.release = changed.release.replace("1.1.0", "0.0.1");
        assert_eq!(
            changed.open(std::slice::from_ref(&key)),
            Err(Error::Signature)
        );
        // The same key signs other things as well.
        let other_kind = Signed::new(text.clone(), ours.sign(text.as_bytes()).as_ref());
        assert_eq!(
            other_kind.open(std::slice::from_ref(&key)),
            Err(Error::Signature)
        );

        for (from, to) in [
            ("\"midas_release\":1", "\"midas_release\":2"),
            ("midas-agent\"", "midas-server\""),
            ("\"rollback_to\":\"1.1.0\"", "\"rollback_to\":\"1.2.4\""),
            ("midas-agent-1.2.3.msi", "../midas-agent.msi"),
            ("\"size\":1000", "\"size\":0"),
            ("linux-x64-deb", "windows-x64-msi"),
            ("linux-x64-deb", "plan9"),
            ("\"packages\"", "\"extra\":1,\"packages\""),
            (&"ab".repeat(32), &"AB".repeat(32)),
        ] {
            let strange = text.replacen(from, to, 1);
            assert_ne!(strange, text, "{from}");
            assert_eq!(
                signed(&ours, strange).open(std::slice::from_ref(&key)),
                Err(Error::Contents),
                "{to}"
            );
        }
        assert_eq!(
            Signed::parse(&vec![b' '; MAX_DOCUMENT + 1]),
            Err(Error::Contents)
        );
    }

    #[test]
    fn a_device_goes_forward_and_returns_only_as_far_as_allowed() {
        let release = release();
        let step = |current| release.step_from(current, Platform::Windows);
        assert_eq!(
            step(Version(1, 2, 2)).unwrap().name,
            "midas-agent-1.2.3.msi"
        );
        assert_eq!(step(Version(1, 2, 3)), Err(Error::NotNewer));
        assert_eq!(step(Version(1, 3, 0)), Err(Error::NotNewer));
        assert_eq!(
            release.step_from(Version(1, 0, 0), Platform::RedHat),
            Err(Error::Platform)
        );
        assert_eq!(release.allows_return_to(Version(1, 1, 0)), Ok(()));
        assert_eq!(
            release.allows_return_to(Version(1, 0, 9)),
            Err(Error::TooOld)
        );
    }

    #[test]
    fn a_damaged_list_of_keys_never_lets_more_in() {
        let (_, key) = publisher(1);
        let text = BASE64.encode(key.0);
        assert_eq!(parse_keys(&format!("{text}, {text}")).len(), 2);
        assert!(parse_keys("").is_empty());
        assert!(parse_keys("AAAA,not base64").is_empty());
    }
}
