//! A value into bytes.

use serde::ser::{
    Serialize, SerializeMap, SerializeSeq, SerializeStruct, SerializeStructVariant, SerializeTuple,
    SerializeTupleStruct, SerializeTupleVariant, Serializer,
};

use super::Fail;

pub(crate) fn write<T: Serialize + ?Sized>(value: &T) -> Result<Vec<u8>, Fail> {
    let mut writer = Writer { out: Vec::new(), only_name: false };
    value.serialize(&mut writer)?;
    Ok(writer.out)
}

/// The name of the variant an enum's value is; what the variant holds is never looked at.
pub(crate) fn name<T: Serialize + ?Sized>(value: &T) -> String {
    let mut writer = Writer { out: Vec::new(), only_name: true };
    // With data it stops at the name, which is an error by name only.
    let _stopped = value.serialize(&mut writer);
    // One byte says how long it is: no variant's name has more than 31 letters.
    String::from_utf8_lossy(writer.out.get(1..).unwrap_or_default()).into_owned()
}

/// What is written so far.
pub(crate) struct Writer {
    out: Vec<u8>,
    /// Stops behind the name of a variant.
    only_name: bool,
}

/// The first bytes of something with a length: in the byte itself up to `most`, then behind one of
/// three marks for 8, 16 and 32 bits; a zero mark is one that does not exist.
struct Head {
    short: u8,
    most: usize,
    marks: [u8; 3],
}

const TEXT: Head = Head { short: 0xa0, most: 31, marks: [0xd9, 0xda, 0xdb] };
const BYTES: Head = Head { short: 0, most: 0, marks: [0xc4, 0xc5, 0xc6] };
const LIST: Head = Head { short: 0x90, most: 15, marks: [0, 0xdc, 0xdd] };
const MAP: Head = Head { short: 0x80, most: 15, marks: [0, 0xde, 0xdf] };

impl Writer {
    #[expect(clippy::cast_possible_truncation, reason = "each branch has checked the size")]
    fn head(&mut self, head: &Head, len: usize) {
        let [mark8, mark16, mark32] = head.marks;
        if len <= head.most && head.short != 0 {
            self.out.push(head.short | len as u8);
        } else if len <= 0xff && mark8 != 0 {
            self.out.extend_from_slice(&[mark8, len as u8]);
        } else if len <= 0xffff {
            self.out.push(mark16);
            self.out.extend_from_slice(&(len as u16).to_be_bytes());
        } else {
            self.out.push(mark32);
            self.out.extend_from_slice(&(len as u32).to_be_bytes());
        }
    }

    #[expect(clippy::cast_possible_truncation, reason = "each branch has checked the size")]
    fn unsigned(&mut self, value: u64) {
        match value {
            0..=0x7f => self.out.push(value as u8),
            0x80..=0xff => self.out.extend_from_slice(&[0xcc, value as u8]),
            0x100..=0xffff => {
                self.out.push(0xcd);
                self.out.extend_from_slice(&(value as u16).to_be_bytes());
            }
            0x1_0000..=0xffff_ffff => {
                self.out.push(0xce);
                self.out.extend_from_slice(&(value as u32).to_be_bytes());
            }
            _ => {
                self.out.push(0xcf);
                self.out.extend_from_slice(&value.to_be_bytes());
            }
        }
    }

    fn signed(&mut self, value: i64) {
        if let Ok(value) = u64::try_from(value) {
            self.unsigned(value);
        } else if let Ok(value) = i8::try_from(value) {
            if value < -32 {
                self.out.push(0xd0);
            }
            self.out.push(value.cast_unsigned());
        } else if let Ok(value) = i16::try_from(value) {
            self.out.push(0xd1);
            self.out.extend_from_slice(&value.to_be_bytes());
        } else if let Ok(value) = i32::try_from(value) {
            self.out.push(0xd2);
            self.out.extend_from_slice(&value.to_be_bytes());
        } else {
            self.out.push(0xd3);
            self.out.extend_from_slice(&value.to_be_bytes());
        }
    }

    fn text(&mut self, text: &str) {
        self.head(&TEXT, text.len());
        self.out.extend_from_slice(text.as_bytes());
    }

    fn block(&mut self, bytes: &[u8]) {
        self.head(&BYTES, bytes.len());
        self.out.extend_from_slice(bytes);
    }

    /// The start of a variant with data: a map of one entry, and its name.
    fn variant(&mut self, name: &str) -> Result<(), Fail> {
        if self.only_name {
            self.text(name);
            return Err(Fail::new(format_args!("only the name was wanted")));
        }
        self.out.push(0x81);
        self.text(name);
        Ok(())
    }

    /// A head whose length is only known at its end.
    fn open(&mut self, mark: u8) -> usize {
        self.out.extend_from_slice(&[mark, 0, 0, 0, 0]);
        self.out.len() - 4
    }

    fn close(&mut self, at: usize, count: u32) {
        if let Some(place) = self.out.get_mut(at..at + 4) {
            place.copy_from_slice(&count.to_be_bytes());
        }
    }
}

/// A list or a map being written. `at` is where its length goes when nobody knew it before.
pub(crate) struct Many<'a> {
    writer: &'a mut Writer,
    at: Option<usize>,
    count: u32,
}

impl<'a> Many<'a> {
    fn new(writer: &'a mut Writer, head: &Head, len: Option<usize>) -> Self {
        let at = match len {
            Some(len) => {
                writer.head(head, len);
                None
            }
            None => Some(writer.open(head.marks[2])),
        };
        Self { writer, at, count: 0 }
    }

    fn finish(self) {
        if let Some(at) = self.at {
            self.writer.close(at, self.count);
        }
    }
}

impl<'a> Serializer for &'a mut Writer {
    type Ok = ();
    type Error = Fail;
    type SerializeSeq = Many<'a>;
    type SerializeTuple = Self;
    type SerializeTupleStruct = Self;
    type SerializeTupleVariant = Self;
    type SerializeMap = Many<'a>;
    type SerializeStruct = Self;
    type SerializeStructVariant = Self;

    fn is_human_readable(&self) -> bool {
        false
    }

    fn serialize_bool(self, value: bool) -> Result<(), Fail> {
        self.out.push(0xc2 | u8::from(value));
        Ok(())
    }

    fn serialize_i8(self, value: i8) -> Result<(), Fail> {
        self.serialize_i64(value.into())
    }

    fn serialize_i16(self, value: i16) -> Result<(), Fail> {
        self.serialize_i64(value.into())
    }

    fn serialize_i32(self, value: i32) -> Result<(), Fail> {
        self.serialize_i64(value.into())
    }

    fn serialize_i64(self, value: i64) -> Result<(), Fail> {
        self.signed(value);
        Ok(())
    }

    fn serialize_i128(self, value: i128) -> Result<(), Fail> {
        self.serialize_bytes(&value.to_be_bytes())
    }

    fn serialize_u8(self, value: u8) -> Result<(), Fail> {
        self.serialize_u64(value.into())
    }

    fn serialize_u16(self, value: u16) -> Result<(), Fail> {
        self.serialize_u64(value.into())
    }

    fn serialize_u32(self, value: u32) -> Result<(), Fail> {
        self.serialize_u64(value.into())
    }

    fn serialize_u64(self, value: u64) -> Result<(), Fail> {
        self.unsigned(value);
        Ok(())
    }

    fn serialize_u128(self, value: u128) -> Result<(), Fail> {
        self.serialize_bytes(&value.to_be_bytes())
    }

    fn serialize_f32(self, value: f32) -> Result<(), Fail> {
        self.out.push(0xca);
        self.out.extend_from_slice(&value.to_be_bytes());
        Ok(())
    }

    fn serialize_f64(self, value: f64) -> Result<(), Fail> {
        self.out.push(0xcb);
        self.out.extend_from_slice(&value.to_be_bytes());
        Ok(())
    }

    fn serialize_char(self, value: char) -> Result<(), Fail> {
        self.serialize_str(value.encode_utf8(&mut [0; 4]))
    }

    fn serialize_str(self, value: &str) -> Result<(), Fail> {
        self.text(value);
        Ok(())
    }

    fn serialize_bytes(self, value: &[u8]) -> Result<(), Fail> {
        self.block(value);
        Ok(())
    }

    fn serialize_none(self) -> Result<(), Fail> {
        self.serialize_unit()
    }

    fn serialize_some<T: Serialize + ?Sized>(self, value: &T) -> Result<(), Fail> {
        value.serialize(self)
    }

    fn serialize_unit(self) -> Result<(), Fail> {
        self.out.push(0xc0);
        Ok(())
    }

    fn serialize_unit_struct(self, _: &'static str) -> Result<(), Fail> {
        self.serialize_unit()
    }

    fn serialize_unit_variant(
        self,
        _: &'static str,
        _: u32,
        variant: &'static str,
    ) -> Result<(), Fail> {
        self.serialize_str(variant)
    }

    fn serialize_newtype_struct<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        value: &T,
    ) -> Result<(), Fail> {
        value.serialize(self)
    }

    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        _: u32,
        variant: &'static str,
        value: &T,
    ) -> Result<(), Fail> {
        self.variant(variant)?;
        value.serialize(self)
    }

    fn serialize_seq(self, len: Option<usize>) -> Result<Many<'a>, Fail> {
        Ok(Many::new(self, &LIST, len))
    }

    fn serialize_tuple(self, len: usize) -> Result<Self, Fail> {
        self.head(&LIST, len);
        Ok(self)
    }

    fn serialize_tuple_struct(self, _: &'static str, len: usize) -> Result<Self, Fail> {
        self.serialize_tuple(len)
    }

    fn serialize_tuple_variant(
        self,
        _: &'static str,
        _: u32,
        variant: &'static str,
        len: usize,
    ) -> Result<Self, Fail> {
        self.variant(variant)?;
        self.serialize_tuple(len)
    }

    fn serialize_map(self, len: Option<usize>) -> Result<Many<'a>, Fail> {
        Ok(Many::new(self, &MAP, len))
    }

    fn serialize_struct(self, _: &'static str, len: usize) -> Result<Self, Fail> {
        self.head(&MAP, len);
        Ok(self)
    }

    fn serialize_struct_variant(
        self,
        name: &'static str,
        _: u32,
        variant: &'static str,
        len: usize,
    ) -> Result<Self, Fail> {
        self.variant(variant)?;
        self.serialize_struct(name, len)
    }
}

impl SerializeSeq for Many<'_> {
    type Ok = ();
    type Error = Fail;

    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Fail> {
        self.count += 1;
        value.serialize(&mut *self.writer)
    }

    fn end(self) -> Result<(), Fail> {
        self.finish();
        Ok(())
    }
}

impl SerializeMap for Many<'_> {
    type Ok = ();
    type Error = Fail;

    fn serialize_key<T: Serialize + ?Sized>(&mut self, key: &T) -> Result<(), Fail> {
        self.count += 1;
        key.serialize(&mut *self.writer)
    }

    fn serialize_value<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Fail> {
        value.serialize(&mut *self.writer)
    }

    fn end(self) -> Result<(), Fail> {
        self.finish();
        Ok(())
    }
}

/// The parts of something whose length is known: a tuple's in their order, a struct's by name.
macro_rules! parts {
    (named $($kind:ident)*) => {$(
        impl $kind for &mut Writer {
            type Ok = ();
            type Error = Fail;

            fn serialize_field<T: Serialize + ?Sized>(
                &mut self,
                name: &'static str,
                value: &T,
            ) -> Result<(), Fail> {
                self.text(name);
                value.serialize(&mut **self)
            }

            fn end(self) -> Result<(), Fail> {
                Ok(())
            }
        }
    )*};
    ($($kind:ident $method:ident;)*) => {$(
        impl $kind for &mut Writer {
            type Ok = ();
            type Error = Fail;

            fn $method<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Fail> {
                value.serialize(&mut **self)
            }

            fn end(self) -> Result<(), Fail> {
                Ok(())
            }
        }
    )*};
}

parts! {
    SerializeTuple serialize_element;
    SerializeTupleStruct serialize_field;
    SerializeTupleVariant serialize_field;
}
parts!(named SerializeStruct SerializeStructVariant);
