//! Long lists of small rows, written as one block of bytes: a thousand moves of a mouse in ten
//! thousand bytes, read without looking at each one's field names. The first byte says which form
//! the rows have ([`Row::FORM`]); no byte at all is no row.

use std::fmt;
use std::marker::PhantomData;
use std::ops::{Deref, DerefMut};

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::Blob;

/// A row of a fixed length. Its numbers stand in the order of its fields, the low byte first.
pub trait Row: Copy {
    /// Its bytes: `[u8; N]`.
    type Bytes: AsRef<[u8]> + for<'a> TryFrom<&'a [u8]>;
    /// How many those are.
    const LEN: usize;
    /// Which form the bytes have. A row that changes takes the next one, and who knows only
    /// another refuses it instead of reading nonsense.
    const FORM: u8 = 1;

    fn to_bytes(self) -> Self::Bytes;
    /// Nothing for bytes that are no row.
    fn from_bytes(bytes: Self::Bytes) -> Option<Self>;
}

/// A list of [`Row`]s; used like the `Vec` it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Packed<T>(pub Vec<T>);

impl<T> Default for Packed<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<T> Deref for Packed<T> {
    type Target = Vec<T>;
    fn deref(&self) -> &Vec<T> {
        &self.0
    }
}

impl<T> DerefMut for Packed<T> {
    fn deref_mut(&mut self) -> &mut Vec<T> {
        &mut self.0
    }
}

impl<T> From<Vec<T>> for Packed<T> {
    fn from(rows: Vec<T>) -> Self {
        Self(rows)
    }
}

impl<T> FromIterator<T> for Packed<T> {
    fn from_iter<I: IntoIterator<Item = T>>(rows: I) -> Self {
        Self(rows.into_iter().collect())
    }
}

impl<T: Row> Serialize for Packed<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.0.is_empty() {
            return serializer.serialize_bytes(&[]);
        }
        let mut bytes = Vec::with_capacity(1 + self.0.len() * T::LEN);
        bytes.push(T::FORM);
        for row in &self.0 {
            bytes.extend_from_slice(row.to_bytes().as_ref());
        }
        serializer.serialize_bytes(&bytes)
    }
}

fn rows<T: Row, E: serde::de::Error>(bytes: &[u8]) -> Result<Packed<T>, E> {
    let Some((form, bytes)) = bytes.split_first() else { return Ok(Packed::default()) };
    if *form != T::FORM {
        return Err(E::custom(format_args!("rows of form {form}, and this one is {}", T::FORM)));
    }
    if !bytes.len().is_multiple_of(T::LEN) {
        return Err(E::custom(format_args!("{} bytes are no rows of {}", bytes.len(), T::LEN)));
    }
    let row = |row| T::from_bytes(T::Bytes::try_from(row).ok()?);
    let rows: Option<Vec<T>> = bytes.chunks_exact(T::LEN).map(row).collect();
    rows.map(Packed).ok_or_else(|| E::custom("a row holds what no row can"))
}

impl<'de, T: Row> Deserialize<'de> for Packed<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Read<T>(PhantomData<T>);
        impl<'de, T: Row> serde::de::Visitor<'de> for Read<T> {
            type Value = Packed<T>;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("rows as bytes")
            }
            fn visit_bytes<E: serde::de::Error>(self, bytes: &[u8]) -> Result<Packed<T>, E> {
                rows(bytes)
            }
            // JSON has no bytes: a list of numbers stands for them.
            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                seq: A,
            ) -> Result<Packed<T>, A::Error> {
                let bytes = Blob::deserialize(serde::de::value::SeqAccessDeserializer::new(seq))?;
                rows(&bytes.0)
            }
        }
        deserializer.deserialize_bytes(Read(PhantomData))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::{Buttons, Moved, Press, Pressed};
    use crate::{decode, encode};

    #[test]
    fn rows_come_back_from_bytes_and_json_and_half_a_row_is_an_error() {
        let moved = Moved { at: -5000, x: -300, y: 7, buttons: Buttons::RIGHT, wheel: -1 };
        let rows: Packed<Moved> = vec![moved, Moved { at: 12, ..moved }].into();
        let bytes = encode(&rows);
        assert_eq!(bytes.len(), 3 + 2 * Moved::LEN, "a mark, a length, the form and the rows");
        assert_eq!(decode::<Packed<Moved>>(&bytes).unwrap(), rows);
        let json = serde_json::to_string(&rows).unwrap();
        assert_eq!(serde_json::from_str::<Packed<Moved>>(&json).unwrap(), rows);
        let read = |form: u8, len: usize| {
            let mut own = vec![0; len];
            own.insert(0, form);
            decode::<Packed<Moved>>(&encode(&Blob(own)))
        };
        assert_eq!(read(1, Moved::LEN).unwrap().len(), 1);
        assert!(read(1, Moved::LEN + 1).is_err());
        assert!(read(2, Moved::LEN).is_err(), "a form of a later version");
        let none = encode(&Packed::<Moved>::default());
        assert_eq!(decode::<Packed<Moved>>(&none).unwrap(), Packed::default());
    }

    #[test]
    fn a_key_that_did_what_no_key_can_is_an_error_and_not_a_key_let_go() {
        let pressed = |press: u8| {
            let row = vec![1, 0, 0, 0, 0, 30, 0, press];
            decode::<Packed<Pressed>>(&encode(&Blob(row)))
        };
        assert_eq!(pressed(1).unwrap()[0].press, Press::Down);
        assert!(pressed(4).is_err());
    }
}
