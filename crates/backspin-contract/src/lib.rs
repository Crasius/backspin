//! The add-on contract: everything that crosses between Backspin and an add-on, as plain data.
//!
//! The crate is compiled into the app, the add-on host and (through the SDK `backspin`) into
//! every add-on. It holds data and its encoding, no behaviour.
//!
//! - [`clip`]: a clip as an add-on sees it, and its moments.
//! - [`view`]: what an add-on shows: a tree of the app's own widgets ([`view::Node`]).
//! - [`drawing`]: free drawing, for a chart or a layer over the picture.
//! - [`icons`]: the app's icons, a constant each.
//! - [`keys`]: the keys a command can have.
//! - [`input`]: what the mouse and the keys did in a clip.
//! - [`layer`]: a layer over the picture as the app's editor knows it.
//! - [`place`]: where an add-on can add something, and what it answers there.
//! - [`group`]: what belongs together, whichever add-on it is from.
//! - [`area`]: the parts of the app an add-on can stand beside, around or instead of.
//! - [`point`]: values add-ons give to a place of another one.
//! - [`storage`]: a place that keeps clips elsewhere.
//! - [`op`]: what an add-on can ask for: the services.
//! - [`answer`]: what each of them answers with.
//! - [`message`]: the messages themselves.
//! - [`link`]: what the app and the host say to each other.
//! - [`package`]: `addon.json`, what is known of an add-on before any of its code runs.
//!
//! # The wall
//!
//! An add-on is a WebAssembly module with one door in each direction, both of them bytes:
//!
//! ```text
//! add-on exports   handle(ToAddon)  -> [FromAddon]     something happened; what shall be done
//! add-on imports   ask(Question)    -> Answer          a fact it needs at once
//! ```
//!
//! The bytes are `MessagePack` with field names ([`encode`], [`decode`]). A view travels from the
//! add-on through the host into the app without being taken apart on the way, and each type
//! exists once.
//!
//! # Growing
//!
//! A new field has a default, a new variant is only sent to a side that knows it, a removed one
//! raises [`CONTRACT`]. What only a storage says has a generation of its own
//! ([`storage::STORAGE`]). Every reader treats its bytes as untrusted: what does not decode is an
//! error, never a panic.

#![forbid(unsafe_code)]

pub mod answer;
pub mod area;
mod bytes;
pub mod clip;
pub mod drawing;
pub mod group;
pub mod input;
pub mod keys;
pub mod layer;
pub mod limits;
pub mod link;
pub mod message;
pub mod moving;
pub mod op;
pub mod package;
pub mod place;
pub mod storage;
pub mod view;

pub use bytes::packed;
pub use place::point;
pub use view::icons;

use serde::Serialize;
use serde::de::DeserializeOwned;

/// The generation of this contract. A package says with which one it was made. Whoever adds a case to
/// [`Place`](place::Place), [`Does`](place::Does), [`Permission`](package::Permission) or
/// [`Film`](layer::Film), an icon, or something a place takes ([`Place::takes`](place::Place::takes))
/// raises it: a Backspin from before refuses a package with a word it does not know as a whole, and
/// only by this number it can say that a newer Backspin is needed.
/// The packages of the games without code are checked in and name it too: a test of `bsp-games` writes
/// them anew with `BACKSPIN_WRITE=1`.
pub const CONTRACT: u32 = 8;

/// The oldest generation this one still reads. What a later one only added to it is unknown to its
/// add-ons and harms none of them; one that takes something away or changes what it means raises
/// this too.
pub const OLDEST: u32 = 7;

/// Whether an add-on that was made with this generation runs here.
pub const fn is_known(contract: u32) -> bool {
    contract >= OLDEST && contract <= CONTRACT
}

/// Bytes on their own, written as one block and not as a list of numbers. Its `Debug` says only
/// how many: what a game's add-on is sent may hold a credential (a match report's session), and
/// the text of a message may end in a log.
#[derive(Clone, Default, PartialEq, Eq, Hash)]
pub struct Blob(pub Vec<u8>);

impl std::fmt::Debug for Blob {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Blob({} bytes)", self.0.len())
    }
}

impl Serialize for Blob {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_bytes(&self.0)
    }
}

impl<'de> serde::Deserialize<'de> for Blob {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Read;
        impl<'de> serde::de::Visitor<'de> for Read {
            type Value = Blob;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("bytes")
            }
            fn visit_bytes<E: serde::de::Error>(self, bytes: &[u8]) -> Result<Blob, E> {
                Ok(Blob(bytes.to_vec()))
            }
            fn visit_byte_buf<E: serde::de::Error>(self, bytes: Vec<u8>) -> Result<Blob, E> {
                Ok(Blob(bytes))
            }
            // JSON has no bytes: a sidecar holds them as a list.
            fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Blob, A::Error> {
                let mut bytes = Vec::new();
                while let Some(byte) = seq.next_element()? {
                    bytes.push(byte);
                }
                Ok(Blob(bytes))
            }
        }
        deserializer.deserialize_byte_buf(Read)
    }
}

/// What does not decode.
#[derive(Debug)]
pub struct Malformed(String);

impl std::fmt::Display for Malformed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "it has another form: {}", self.0)
    }
}

impl std::error::Error for Malformed {}

/// `value` as bytes of the contract, for the contract's own types, which can all be written. What
/// somebody else declared goes through [`try_encode`].
pub fn encode<T: Serialize + ?Sized>(value: &T) -> Vec<u8> {
    encode_after(Vec::new(), value)
}

/// [`encode`] behind what `head` holds already, as the length a frame begins with.
pub fn encode_after<T: Serialize + ?Sized>(head: Vec<u8>, value: &T) -> Vec<u8> {
    bytes::write(head, value).expect("a type of the contract refuses nothing")
}

/// `value` as bytes. It fails only when the type itself refuses to be written; an error is an
/// error then, never an empty value.
pub fn try_encode<T: Serialize + ?Sized>(value: &T) -> Result<Vec<u8>, Malformed> {
    bytes::write(Vec::new(), value).map_err(|error| Malformed(error.into_text()))
}

/// The value the bytes hold.
pub fn decode<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, Malformed> {
    bytes::read(bytes).map_err(|error| Malformed(error.into_text()))
}

/// The name of the variant an enum's value is: `Http`, for a log.
pub fn name_of<T: Serialize + ?Sized>(value: &T) -> String {
    bytes::name(value)
}

/// Whether a value is its type's default, so it need not travel.
pub(crate) fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

#[cfg(test)]
mod tests {
    use serde::Serialize;

    use super::*;

    /// Regression: an add-on of generation 6 was taken, and none of its views with a clip could be read.
    #[test]
    fn a_generation_whose_views_cannot_be_read_is_not_taken() {
        /// How generation 6 says a clip.
        #[derive(Serialize)]
        enum Before {
            Player(clip::ClipId),
        }
        let before = encode(&Before::Player(clip::ClipId(7)));
        assert!(decode::<view::Kind>(&before).is_err());
        assert!(!is_known(6) && is_known(CONTRACT) && !is_known(CONTRACT + 1));
    }
}
