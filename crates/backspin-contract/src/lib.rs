//! The add-on contract: everything that crosses between Backspin and an add-on, as plain data.
//!
//! The crate is compiled into the app, the add-on host and (through the SDK `backspin`) into
//! every add-on. It holds data and its encoding, no behaviour.
//!
//! - [`clip`]: a clip as an add-on sees it, and its moments.
//! - [`view`]: what an add-on shows: a tree of the app's own widgets ([`view::Node`]).
//! - [`drawing`]: free drawing, for a chart or a layer over the picture.
//! - [`icons`]: the app's icons, a constant each.
//! - [`place`]: where an add-on can add something, and what it answers there.
//! - [`op`]: what an add-on can ask for: the services.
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
//! The bytes are MessagePack with field names ([`encode`], [`decode`]). A view travels from the
//! add-on through the host into the app without being taken apart on the way, and each type
//! exists once.
//!
//! # Growing
//!
//! A new field has a default, a new variant is only sent to a side that knows it, a removed one
//! raises [`CONTRACT`]. Every reader treats its bytes as untrusted: what does not decode is an
//! error, never a panic.

#![forbid(unsafe_code)]

mod bytes;
pub mod clip;
pub mod drawing;
pub mod icons;
pub mod link;
pub mod message;
pub mod op;
pub mod package;
pub mod place;
pub mod view;

use serde::Serialize;
use serde::de::DeserializeOwned;

/// The generation of this contract. The host serves this one and says so to an add-on of another.
pub const CONTRACT: u32 = 3;

/// Bytes on their own, written as one block and not as a list of numbers.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Blob(pub Vec<u8>);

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
        write!(f, "not a message of contract {CONTRACT}: {}", self.0)
    }
}

impl std::error::Error for Malformed {}

/// `value` as bytes of the contract, for the contract's own types, which can all be written. What
/// somebody else declared goes through [`try_encode`].
pub fn encode<T: Serialize + ?Sized>(value: &T) -> Vec<u8> {
    bytes::write(value).expect("a type of the contract refuses nothing")
}

/// `value` as bytes. It fails only when the type itself refuses to be written; an error is an
/// error then, never an empty value.
pub fn try_encode<T: Serialize + ?Sized>(value: &T) -> Result<Vec<u8>, Malformed> {
    bytes::write(value).map_err(|error| Malformed(error.into_text()))
}

/// The value the bytes hold.
pub fn decode<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, Malformed> {
    bytes::read(bytes).map_err(|error| Malformed(error.into_text()))
}

/// The name of the variant an enum's value is, as its bytes have it; nothing for another type.
pub fn name_of<T: Serialize + ?Sized>(value: &T) -> String {
    let encoded = try_encode(value).unwrap_or_default();
    let name = match encoded.as_slice() {
        // With data it is the key of a map of one entry.
        [0x81, rest @ ..] => rest,
        all => all,
    };
    match name {
        [mark @ 0xa0..=0xbf, rest @ ..] => {
            let name = rest.get(..usize::from(mark & 0x1f)).unwrap_or_default();
            String::from_utf8_lossy(name).into_owned()
        }
        _ => String::new(),
    }
}

/// Whether a value is its type's default, so it need not travel.
pub(crate) fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}
