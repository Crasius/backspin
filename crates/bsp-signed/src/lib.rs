//! What Backspin signs and which signatures count: the proof of a package of ours ([`Proof`]) and the
//! list of the versions there are ([`List`]).
//!
//! - **One home for whoever signs and whoever checks.** The pipeline proves and seals a package with
//!   the code that checks it on the user's PC (`tools/addon-release` on its Linux runner,
//!   `bsp_store::packages::proof` and the add-on host here). So nothing is signed that they refuse.
//! - **Ed25519 and SHA-256**, by `ring`. The signatures are OpenSSL's work: no program of ours ever
//!   holds a private key.
//! - **Two keys**, each as the file `openssl pkey -pubout -outform DER` writes in `keys/`; an empty
//!   file is no key. The pipeline signs with the daily one. The reserve lies with the owner for the
//!   day the first is lost or stolen: it can sign everything, and only it can say that the daily one
//!   counts no more ([`CalledBack`]), so a thief of the first cannot take the second from us. While
//!   nobody can read what it said, the daily one does not count ([`Keys::without`]).
//! - **What is signed says what it is**, so a signature on the one thing never passes for one on the
//!   other. What says something else was signed for a later Backspin.

mod list;
mod proof;
#[cfg(any(test, feature = "test-support"))]
pub mod testing;

use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::Path;

use ring::signature::{ED25519, UnparsedPublicKey};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

pub use list::{LIST_FILE, List, MOST_LIST, Offer, offered, signed_list};
pub use proof::{
    Item, MOST_FILES, MOST_IN_ALL, MOST_PROOF, PACKED, PROOF_FILE, Proof, Room, SIGNATURE_FILE,
    Signed, listed, signable,
};

/// An Ed25519 public key.
pub type Key = [u8; 32];

/// The key the pipeline signs with; none until the owner has made it.
const DAILY: Option<Key> = key(include_bytes!("../keys/daily.der"));
/// The key that lies with the owner; none until they have made it.
const RESERVE: Option<Key> = key(include_bytes!("../keys/reserve.der"));

/// The key in a file of `keys/` (module doc).
///
/// # Panics
/// When the file is another one: here that ends the build.
pub const fn key(file: &[u8]) -> Option<Key> {
    /// What stands before the 32 bytes of an Ed25519 key in that format (RFC 8410).
    const BEFORE: [u8; 12] =
        [0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00];
    if file.is_empty() {
        return None;
    }
    assert!(file.len() == 44, "no public key as `openssl pkey -pubout -outform DER` writes it");
    let (mut key, mut at) = ([0; 32], 0);
    while at < file.len() {
        if at < BEFORE.len() {
            assert!(file[at] == BEFORE[at], "no Ed25519 key");
        } else {
            key[at - BEFORE.len()] = file[at];
        }
        at += 1;
    }
    Some(key)
}

/// What the reserve key said of the daily ones: they count no more. The list carries it, and a PC that
/// read it once keeps it for good.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CalledBack {
    /// In hex digits. A later Backspin with another daily key has nothing to do with it.
    pub keys: Vec<String>,
}

impl CalledBack {
    fn names(&self, key: &Key) -> bool {
        self.keys.iter().any(|own| own.eq_ignore_ascii_case(&hex(key)))
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }
}

/// The public keys of this Backspin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keys {
    daily: Vec<Key>,
    reserve: Vec<Key>,
    /// Daily ones that count no more.
    called_back: Vec<Key>,
}

/// Whose signature it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum By {
    Daily,
    Reserve,
}

/// Why a signature does not count for what it stands at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Something is not as it was signed.
    Damaged,
    /// No key this Backspin knows signed it.
    Unknown,
    /// The key that signed it counts no more.
    CalledBack,
    /// It says something this Backspin does not take.
    Newer,
}

/// What a signature of ours can stand at.
trait Signable: DeserializeOwned {
    /// Whether it says what this Backspin takes; else why not.
    fn is_sound(&self) -> Result<(), String>;
}

impl Keys {
    /// The keys without those that were called back; `None` where nobody can read which these are.
    pub fn without(gone: Option<&CalledBack>) -> Self {
        let is_gone = |key: &Key| gone.is_none_or(|gone| gone.names(key));
        let (called_back, daily) = daily().partition(is_gone);
        Self { daily, reserve: reserve().collect(), called_back }
    }

    /// The proof in `bytes`, when `signature` over them counts.
    pub fn proof(&self, bytes: &[u8], signature: &[u8]) -> Result<Proof, Refusal> {
        self.read(bytes, signature).map(|(proof, _)| proof)
    }

    fn read<T: Signable>(&self, bytes: &[u8], signature: &[u8]) -> Result<(T, By), Refusal> {
        let by = self.signer(bytes, signature)?;
        let later = |why: String| {
            tracing::warn!("what lies here is signed for a later Backspin: {why}");
            Refusal::Newer
        };
        let own: T = serde_json::from_slice(bytes).map_err(|error| later(error.to_string()))?;
        own.is_sound().map_err(later)?;
        Ok((own, by))
    }

    fn signer(&self, bytes: &[u8], signature: &[u8]) -> Result<By, Refusal> {
        let is_by =
            |key: &Key| UnparsedPublicKey::new(&ED25519, key).verify(bytes, signature).is_ok();
        if self.daily.iter().any(is_by) {
            Ok(By::Daily)
        } else if self.reserve.iter().any(is_by) {
            Ok(By::Reserve)
        } else if self.called_back.iter().any(is_by) {
            Err(Refusal::CalledBack)
        } else {
            Err(Refusal::Unknown)
        }
    }

    /// What tells these keys from others: a key between the lists changes the reason.
    pub fn print(&self) -> impl Iterator<Item = &[u8]> {
        let lists: [(&[u8], &Vec<Key>); 3] = [
            (b"daily", &self.daily),
            (b"reserve", &self.reserve),
            (b"called back", &self.called_back),
        ];
        lists
            .into_iter()
            .flat_map(|(name, keys)| std::iter::once(name).chain(keys.iter().map(|key| &key[..])))
    }
}

/// The key the pipeline signs with, and in a program for tests theirs too.
fn daily() -> impl Iterator<Item = Key> {
    #[cfg(any(test, feature = "test-support"))]
    let of_the_tests = Some(testing::PUBLISHED.1);
    #[cfg(not(any(test, feature = "test-support")))]
    let of_the_tests = None;
    DAILY.into_iter().chain(of_the_tests)
}

fn reserve() -> impl Iterator<Item = Key> {
    #[cfg(any(test, feature = "test-support"))]
    let of_the_tests = Some(testing::RESERVE.1);
    #[cfg(not(any(test, feature = "test-support")))]
    let of_the_tests = None;
    RESERVE.into_iter().chain(of_the_tests)
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        // Writing into a text never fails.
        let _written = write!(text, "{byte:02x}");
        text
    })
}

/// The bytes of a file of at most `most`.
pub fn bounded(file: &Path, most: u64) -> io::Result<Vec<u8>> {
    use std::io::Read as _;
    let mut bytes = Vec::new();
    let read = fs::File::open(file)?.take(most.saturating_add(1)).read_to_end(&mut bytes)?;
    if read as u64 > most { Err(io::ErrorKind::FileTooLarge.into()) } else { Ok(bytes) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The files in `keys/` are read when this is compiled: here the format of one.
    #[test]
    fn a_key_is_read_as_openssl_writes_it() {
        let mut file = vec![0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00];
        file.extend(testing::PUBLISHED.1);
        assert_eq!(key(&file), Some(testing::PUBLISHED.1));
        assert_eq!(key(&[]), None);
    }
}
