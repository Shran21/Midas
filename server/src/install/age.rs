//! The age file format (https://c2sp.org/age) with X25519 keys, so that a backup also opens with
//! the ordinary age program. The cryptography itself is that of ring and OpenSSL.

use std::io::{self, BufRead, Read, Write};

use base64::{Engine, engine::general_purpose::STANDARD_NO_PAD as BASE64};
use openssl::{
    derive::Deriver,
    pkey::{Id, PKey, Private},
};
use ring::{
    aead::{Aad, CHACHA20_POLY1305, LessSafeKey, Nonce, UnboundKey},
    hkdf, hmac,
};
use zeroize::Zeroizing;

const VERSION: &[u8] = b"age-encryption.org/v1\n";
const LABEL: &[u8] = b"age-encryption.org/v1/X25519";
const RECIPIENT: &str = "age";
const IDENTITY: &str = "AGE-SECRET-KEY-";
const MAX_HEADER: u64 = 64 << 10;
const COLUMNS: usize = 64;
const CHUNK: usize = 64 << 10;
const TAG: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Not an age file, or a broken one.
    Header,
    /// Encrypted to somebody else.
    NoMatch,
    /// Somebody changed the list of keys.
    Mac,
    Key,
    Io,
}

impl std::fmt::Display for Error {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str(match self {
            Self::Header | Self::Mac => "it is no age file, or a damaged one",
            Self::NoMatch => "it is encrypted to another key",
            Self::Key => "the key is not usable",
            Self::Io => "it cannot be read",
        })
    }
}

impl std::error::Error for Error {}

type Result<T> = std::result::Result<T, Error>;

struct Length(usize);

impl hkdf::KeyType for Length {
    fn len(&self) -> usize {
        self.0
    }
}

fn derive(secret: &[u8], salt: &[u8], label: &[u8]) -> Result<Zeroizing<[u8; 32]>> {
    let mut key = Zeroizing::new([0; 32]);
    hkdf::Salt::new(hkdf::HKDF_SHA256, salt)
        .extract(secret)
        .expand(&[label], Length(32))
        .and_then(|output| output.fill(&mut *key))
        .map_err(|_| Error::Key)?;
    Ok(key)
}

fn cipher(key: &[u8; 32]) -> Result<LessSafeKey> {
    UnboundKey::new(&CHACHA20_POLY1305, key)
        .map(LessSafeKey::new)
        .map_err(|_| Error::Key)
}

fn agree(secret: &PKey<Private>, public: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    let shared = PKey::public_key_from_raw_bytes(public, Id::X25519).and_then(|public| {
        let mut deriver = Deriver::new(secret)?;
        deriver.set_peer(&public)?;
        deriver.derive_to_vec()
    });
    let shared = Zeroizing::new(shared.map_err(|_| Error::Header)?);
    // A public key of low order would make the result known to everybody.
    match shared.iter().any(|byte| *byte != 0) {
        true => Ok(shared),
        false => Err(Error::Header),
    }
}

/// Encrypts or decrypts the file's own key, which is used only once.
fn wrapping(shared: &[u8], share: &[u8], recipient: &[u8]) -> Result<LessSafeKey> {
    cipher(&*derive(shared, &[share, recipient].concat(), LABEL)?)
}

fn once() -> Nonce {
    Nonce::assume_unique_for_key([0; 12])
}

fn text(prefix: &str, bytes: &[u8]) -> Result<Zeroizing<String>> {
    let prefix = bech32::Hrp::parse(prefix).map_err(|_| Error::Key)?;
    bech32::encode::<bech32::Bech32>(prefix, bytes)
        .map(Zeroizing::new)
        .map_err(|_| Error::Key)
}

fn from_text(prefix: &str, text: &str) -> Result<Zeroizing<[u8; 32]>> {
    let parsed = bech32::primitives::decode::CheckedHrpstring::new::<bech32::Bech32>(text)
        .map_err(|_| Error::Key)?;
    if !parsed.hrp().as_str().eq_ignore_ascii_case(prefix) {
        return Err(Error::Key);
    }
    let bytes = Zeroizing::new(parsed.byte_iter().collect::<Vec<u8>>());
    let mut key = Zeroizing::new([0; 32]);
    if bytes.len() != key.len() {
        return Err(Error::Key);
    }
    key.copy_from_slice(&bytes);
    Ok(key)
}

pub struct Identity {
    secret: PKey<Private>,
    public: Vec<u8>,
}

impl Identity {
    fn new(secret: PKey<Private>) -> Result<Self> {
        let public = secret.raw_public_key().map_err(|_| Error::Key)?;
        Ok(Self { secret, public })
    }

    pub fn generate() -> Result<Self> {
        Self::new(PKey::generate_x25519().map_err(|_| Error::Key)?)
    }

    pub fn parse(text: &str) -> Result<Self> {
        let secret = from_text(IDENTITY, text)?;
        Self::new(PKey::private_key_from_raw_bytes(&*secret, Id::X25519).map_err(|_| Error::Key)?)
    }

    /// The form a person keeps, `AGE-SECRET-KEY-1...`.
    pub fn secret(&self) -> Result<Zeroizing<String>> {
        let secret = Zeroizing::new(self.secret.raw_private_key().map_err(|_| Error::Key)?);
        let mut kept = text(&IDENTITY.to_ascii_lowercase(), &secret)?;
        kept.make_ascii_uppercase();
        Ok(kept)
    }

    /// Whom to encrypt to, `age1...`.
    pub fn recipient(&self) -> Result<String> {
        text(RECIPIENT, &self.public).map(|text| text.to_string())
    }

    fn unwrap(&self, share: &[u8], body: &[u8]) -> Result<Option<Zeroizing<Vec<u8>>>> {
        let shared = agree(&self.secret, share)?;
        let mut key = Zeroizing::new(body.to_vec());
        let opened = wrapping(&shared, share, &self.public)?
            .open_in_place(once(), Aad::empty(), &mut key)
            .is_ok();
        key.truncate(16);
        Ok(opened.then_some(key))
    }
}

/// Encrypts everything written into it; without `finish` the file stays unusable.
pub struct Writer<W: Write> {
    out: W,
    key: LessSafeKey,
    counter: u64,
    buffer: Zeroizing<Vec<u8>>,
}

pub fn seal<W: Write>(mut out: W, recipient: &str) -> io::Result<Writer<W>> {
    let (header, key) = begin(recipient).map_err(io::Error::other)?;
    out.write_all(&header)?;
    Ok(Writer {
        out,
        key,
        counter: 0,
        buffer: Zeroizing::new(Vec::with_capacity(CHUNK + TAG)),
    })
}

fn begin(recipient: &str) -> Result<(Vec<u8>, LessSafeKey)> {
    let recipient = from_text(RECIPIENT, recipient)?;
    let mut file_key = Zeroizing::new([0; 16]);
    let mut nonce = [0; 16];
    getrandom::fill(&mut *file_key).map_err(|_| Error::Key)?;
    getrandom::fill(&mut nonce).map_err(|_| Error::Key)?;
    let once_only = Identity::generate()?;
    let shared = agree(&once_only.secret, &*recipient)?;
    let mut body = file_key.to_vec();
    wrapping(&shared, &once_only.public, &*recipient)?
        .seal_in_place_append_tag(once(), Aad::empty(), &mut body)
        .map_err(|_| Error::Key)?;
    let mut header = VERSION.to_vec();
    header.extend_from_slice(
        format!(
            "-> X25519 {}\n{}\n---",
            BASE64.encode(&once_only.public),
            BASE64.encode(&body)
        )
        .as_bytes(),
    );
    let mac = hmac::sign(&header_key(&*file_key)?, &header);
    header.extend_from_slice(format!(" {}\n", BASE64.encode(mac)).as_bytes());
    header.extend_from_slice(&nonce);
    Ok((header, cipher(&*derive(&*file_key, &nonce, b"payload")?)?))
}

fn header_key(file_key: &[u8]) -> Result<hmac::Key> {
    Ok(hmac::Key::new(
        hmac::HMAC_SHA256,
        &*derive(file_key, &[], b"header")?,
    ))
}

/// Eleven bytes count the chunks, the last one marks the end.
fn position(counter: u64, last: bool) -> Nonce {
    let mut nonce = [0; 12];
    nonce[3..11].copy_from_slice(&counter.to_be_bytes());
    nonce[11] = u8::from(last);
    Nonce::assume_unique_for_key(nonce)
}

impl<W: Write> Writer<W> {
    fn chunk(&mut self, last: bool) -> io::Result<()> {
        self.key
            .seal_in_place_append_tag(
                position(self.counter, last),
                Aad::empty(),
                &mut *self.buffer,
            )
            .map_err(|_| io::Error::other("encryption failed"))?;
        self.counter += 1;
        self.out.write_all(&self.buffer)?;
        self.buffer.clear();
        Ok(())
    }

    pub fn finish(mut self) -> io::Result<W> {
        self.chunk(true)?;
        Ok(self.out)
    }
}

impl<W: Write> Write for Writer<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        // A full chunk waits, because only the next byte shows that it is not the last one.
        if self.buffer.len() == CHUNK && !bytes.is_empty() {
            self.chunk(false)?;
        }
        let taken = bytes.len().min(CHUNK - self.buffer.len());
        self.buffer.extend_from_slice(&bytes[..taken]);
        Ok(taken)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}

/// Decrypts chunk by chunk; what it returns is authentic, and complete once it ends without error.
pub struct Reader<R: BufRead> {
    input: R,
    key: LessSafeKey,
    counter: u64,
    buffer: Zeroizing<Vec<u8>>,
    taken: usize,
    ended: bool,
}

struct Header {
    /// Everything the code at its end covers.
    covered: Vec<u8>,
    stanzas: Vec<(Vec<String>, Vec<u8>)>,
    mac: Vec<u8>,
}

fn line(input: &mut impl BufRead, covered: &mut Vec<u8>) -> Result<String> {
    let start = covered.len();
    let room = MAX_HEADER.saturating_sub(start as u64);
    input
        .take(room)
        .read_until(b'\n', covered)
        .map_err(|_| Error::Io)?;
    let line = covered[start..].strip_suffix(b"\n").ok_or(Error::Header)?;
    match line.iter().all(|byte| (0x20..0x7f).contains(byte)) {
        true => String::from_utf8(line.to_vec()).map_err(|_| Error::Header),
        false => Err(Error::Header),
    }
}

fn header(input: &mut impl BufRead) -> Result<Header> {
    let mut covered = Vec::new();
    line(input, &mut covered)?;
    if covered != VERSION {
        return Err(Error::Header);
    }
    let mut stanzas = Vec::new();
    loop {
        let start = covered.len();
        let first = line(input, &mut covered)?;
        if let Some(mac) = first.strip_prefix("--- ") {
            let mac = BASE64.decode(mac).map_err(|_| Error::Header)?;
            covered.truncate(start + 3);
            return match mac.len() == 32 && !stanzas.is_empty() {
                true => Ok(Header {
                    covered,
                    stanzas,
                    mac,
                }),
                false => Err(Error::Header),
            };
        }
        let arguments: Vec<String> = first
            .strip_prefix("-> ")
            .ok_or(Error::Header)?
            .split(' ')
            .map(Into::into)
            .collect();
        if arguments.iter().any(String::is_empty) {
            return Err(Error::Header);
        }
        let mut body = Vec::new();
        loop {
            let part = line(input, &mut covered)?;
            if part.len() > COLUMNS {
                return Err(Error::Header);
            }
            body.extend(BASE64.decode(&part).map_err(|_| Error::Header)?);
            if part.len() < COLUMNS {
                break;
            }
        }
        stanzas.push((arguments, body));
    }
}

pub fn open<R: BufRead>(mut input: R, identity: &Identity) -> Result<Reader<R>> {
    let header = header(&mut input)?;
    let mut file_key = None;
    for (arguments, body) in &header.stanzas {
        if arguments[0] != "X25519" {
            continue;
        }
        let [_, share] = &arguments[..] else {
            return Err(Error::Header);
        };
        let share = BASE64.decode(share).map_err(|_| Error::Header)?;
        if share.len() != 32 || body.len() != 16 + TAG {
            return Err(Error::Header);
        }
        if file_key.is_none() {
            file_key = identity.unwrap(&share, body)?;
        }
    }
    let file_key = file_key.ok_or(Error::NoMatch)?;
    hmac::verify(&header_key(&file_key)?, &header.covered, &header.mac).map_err(|_| Error::Mac)?;
    let mut nonce = [0; 16];
    input.read_exact(&mut nonce).map_err(|_| Error::Header)?;
    Ok(Reader {
        input,
        key: cipher(&*derive(&file_key, &nonce, b"payload")?)?,
        counter: 0,
        buffer: Zeroizing::new(Vec::with_capacity(CHUNK + TAG)),
        taken: 0,
        ended: false,
    })
}

impl<R: BufRead> Reader<R> {
    fn fill(&mut self) -> io::Result<()> {
        let broken = || io::Error::new(io::ErrorKind::InvalidData, "it is damaged or cut off");
        self.buffer.clear();
        self.taken = 0;
        let full = (CHUNK + TAG) as u64;
        let read = (&mut self.input).take(full).read_to_end(&mut self.buffer)?;
        let last = (read as u64) < full || self.input.fill_buf()?.is_empty();
        let length = self
            .key
            .open_in_place(position(self.counter, last), Aad::empty(), &mut self.buffer)
            .map_err(|_| broken())?
            .len();
        // Only an empty file may end with an empty chunk.
        if length == 0 && self.counter > 0 {
            return Err(broken());
        }
        self.buffer.truncate(length);
        self.counter += 1;
        self.ended = last;
        Ok(())
    }
}

impl<R: BufRead> Read for Reader<R> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        while self.taken == self.buffer.len() {
            if self.ended || out.is_empty() {
                return Ok(0);
            }
            self.fill()?;
        }
        let part = &self.buffer[self.taken..];
        let length = part.len().min(out.len());
        out[..length].copy_from_slice(&part[..length]);
        self.taken += length;
        Ok(length)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    /// The format's official vectors, https://github.com/C2SP/CCTV/tree/main/age, except those
    /// for passphrases, other keys and armor. They are binary, so the fixture holds them as text,
    /// with a long run of one byte as its length and the byte.
    const VECTORS: &str = include_str!("../../tests/age-vectors.json");

    fn outcome(file: &[u8], identities: &[Identity]) -> (&'static str, Vec<u8>) {
        let mut result = Err(Error::NoMatch);
        for identity in identities {
            result = open(file, identity);
            if !matches!(result, Err(Error::NoMatch)) {
                break;
            }
        }
        let mut plain = Vec::new();
        let name = match result {
            Ok(mut reader) => match reader.read_to_end(&mut plain) {
                Ok(_) => "success",
                Err(_) => "payload failure",
            },
            Err(Error::Header) => "header failure",
            Err(Error::NoMatch) => "no match",
            Err(Error::Mac) => "HMAC failure",
            Err(Error::Key | Error::Io) => "trouble",
        };
        (name, plain)
    }

    #[derive(serde::Deserialize)]
    struct Vectors {
        identities: Vec<String>,
        vectors: std::collections::BTreeMap<String, Vector>,
    }

    #[derive(serde::Deserialize)]
    struct Vector {
        expect: String,
        payload: Option<String>,
        /// Which of the keys above it.
        identities: Vec<usize>,
        file: Vec<Part>,
    }

    #[derive(serde::Deserialize)]
    #[serde(untagged)]
    enum Part {
        Text(String),
        Run(usize, u8),
    }

    #[test]
    fn the_official_vectors_open_or_fail_as_they_should() {
        let Vectors {
            identities: keys,
            vectors,
        } = serde_json::from_str(VECTORS).unwrap();
        assert_eq!(vectors.len(), 67);
        let mut wrong = Vec::new();
        for (name, vector) in vectors {
            let mut file = Vec::new();
            for part in vector.file {
                match part {
                    Part::Text(text) => file.extend(
                        base64::engine::general_purpose::STANDARD
                            .decode(text)
                            .unwrap(),
                    ),
                    Part::Run(count, byte) => file.resize(file.len() + count, byte),
                }
            }
            let mut identities: Vec<_> = vector
                .identities
                .iter()
                .map(|key| Identity::parse(&keys[*key]).unwrap())
                .collect();
            if identities.is_empty() {
                identities.push(Identity::generate().unwrap());
            }
            let (found, plain) = outcome(&file, &identities);
            let hash = Some(hex::encode(Sha256::digest(&plain)));
            if found != vector.expect || (found == "success" && vector.payload != hash) {
                wrong.push(format!("{name}: {found} instead of {}", vector.expect));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn what_is_written_can_be_read_whatever_its_length() {
        let identity = Identity::generate().unwrap();
        let recipient = identity.recipient().unwrap();
        assert!(recipient.starts_with("age1"));
        let kept = identity.secret().unwrap();
        assert!(kept.starts_with("AGE-SECRET-KEY-1"));
        let again = Identity::parse(&kept).unwrap();
        assert_eq!(again.recipient().unwrap(), recipient);
        for length in [0, 1, CHUNK - 1, CHUNK, CHUNK + 1, 2 * CHUNK, 3 * CHUNK + 7] {
            let plain: Vec<u8> = (0..length).map(|n| (n % 251) as u8).collect();
            let mut writer = seal(Vec::new(), &recipient).unwrap();
            // Uneven pieces, as an archive writes them.
            for piece in plain.chunks(70_001) {
                writer.write_all(piece).unwrap();
            }
            let file = writer.finish().unwrap();
            let (result, read) = outcome(&file, std::slice::from_ref(&again));
            assert_eq!((result, read == plain), ("success", true), "{length}");
            for cut in [1, TAG, TAG + 1] {
                let (result, _) = outcome(&file[..file.len() - cut], std::slice::from_ref(&again));
                assert_ne!(result, "success", "{length} without {cut}");
            }
        }
        let stranger = Identity::generate().unwrap();
        let file = seal(Vec::new(), &recipient).unwrap().finish().unwrap();
        assert_eq!(outcome(&file, &[stranger]).0, "no match");
        assert!(seal(Vec::new(), &kept).is_err(), "the wrong half");
        assert!(Identity::parse(&recipient).is_err());
        assert!(Identity::parse("AGE-SECRET-KEY-1ABC").is_err());
    }
}
