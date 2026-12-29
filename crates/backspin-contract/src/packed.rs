//! Long lists of small rows, written as one block of bytes: a thousand moves of a mouse in ten
//! thousand bytes, read without looking at each one's field names.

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

    fn to_bytes(self) -> Self::Bytes;
    fn from_bytes(bytes: Self::Bytes) -> Self;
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
        let mut bytes = Vec::with_capacity(self.0.len() * T::LEN);
        for row in &self.0 {
            bytes.extend_from_slice(row.to_bytes().as_ref());
        }
        serializer.serialize_bytes(&bytes)
    }
}

fn rows<T: Row, E: serde::de::Error>(bytes: &[u8]) -> Result<Packed<T>, E> {
    if !bytes.len().is_multiple_of(T::LEN) {
        return Err(E::custom(format_args!("{} bytes are no rows of {}", bytes.len(), T::LEN)));
    }
    let rows = bytes.chunks_exact(T::LEN).filter_map(|row| T::Bytes::try_from(row).ok());
    Ok(rows.map(T::from_bytes).collect())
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
    use crate::input::{Buttons, Moved};
    use crate::{decode, encode};

    #[test]
    fn rows_come_back_from_bytes_and_json_and_half_a_row_is_an_error() {
        let moved = Moved { at: -5000, x: -300, y: 7, buttons: Buttons::RIGHT, wheel: -1 };
        let rows: Packed<Moved> = vec![moved, Moved { at: 12, ..moved }].into();
        let bytes = encode(&rows);
        assert_eq!(bytes.len(), 2 + 2 * Moved::LEN, "a mark, a length and the rows");
        assert_eq!(decode::<Packed<Moved>>(&bytes).unwrap(), rows);
        let json = serde_json::to_string(&rows).unwrap();
        assert_eq!(serde_json::from_str::<Packed<Moved>>(&json).unwrap(), rows);
        assert!(decode::<Packed<Moved>>(&encode(&Blob(vec![0; Moved::LEN + 1]))).is_err());
    }
}
