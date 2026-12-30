//! Bytes into a value. The bytes are untrusted: every length is checked against what is there, and
//! what lies too deep in itself is refused before it can use up the stack, and so is what has too
//! many parts before it can use up the memory: a byte can stand for a view of some hundred.

use serde::de::{
    Deserialize, DeserializeSeed, Deserializer, EnumAccess, MapAccess, SeqAccess, VariantAccess,
    Visitor,
};

use super::Fail;

/// How deep lists, maps and variants may lie in each other: 145 views in each other, two for each,
/// where [`crate::limits::LEVELS`] are shown. To read them takes 450 KB of stack in a release build,
/// and 700 KB as things that open over each other, so a thread with 1 MB never runs out.
const DEEPEST: u32 = 300;

/// The most parts all lists and maps of a message have together (ours): ten thousand clips with
/// four hundred each.
const MOST_PARTS: u32 = 1 << 22;

pub(crate) fn read<'de, T: Deserialize<'de>>(bytes: &'de [u8]) -> Result<T, Fail> {
    let mut reader = Reader { rest: bytes, depth: 0, parts: MOST_PARTS };
    let value = T::deserialize(&mut reader)?;
    if reader.rest.is_empty() { Ok(value) } else { Err(fail("more behind the end")) }
}

/// How many elements the list in `bytes` has; one for anything else.
pub(crate) fn elements(bytes: &[u8]) -> usize {
    match (Reader { rest: bytes, depth: 0, parts: MOST_PARTS }).token() {
        Ok(Token::List(len)) => len as usize,
        _ => 1,
    }
}

#[cold]
fn fail(text: &str) -> Fail {
    Fail::new(format_args!("{text}"))
}

#[cold]
fn wanted(what: &str) -> Fail {
    Fail::new(format_args!("something else where {what} belongs"))
}

/// What is left to read.
pub(crate) struct Reader<'de> {
    rest: &'de [u8],
    depth: u32,
    /// How many parts may still come.
    parts: u32,
}

/// The next thing in the bytes; of a list or a map its length, the parts follow.
enum Token<'de> {
    Nil,
    Bool(bool),
    Unsigned(u64),
    /// Below zero.
    Negative(i64),
    Float(f64),
    Text(&'de str),
    Bytes(&'de [u8]),
    List(u32),
    Map(u32),
}

impl<'de> Reader<'de> {
    #[inline]
    fn take(&mut self, len: usize) -> Result<&'de [u8], Fail> {
        let Some((taken, rest)) = self.rest.split_at_checked(len) else {
            return Err(fail("the end came too early"));
        };
        self.rest = rest;
        Ok(taken)
    }

    /// The next `len` bytes, one, two, four or eight, as one number.
    #[inline]
    fn number(&mut self, len: usize) -> Result<u64, Fail> {
        let taken = self.take(len)?;
        Ok(match *taken {
            [one] => one.into(),
            [a, b] => u16::from_be_bytes([a, b]).into(),
            [a, b, c, d] => u32::from_be_bytes([a, b, c, d]).into(),
            _ => taken.iter().fold(0, |number, byte| number << 8 | u64::from(*byte)),
        })
    }

    /// The byte that says what comes next.
    #[inline]
    fn mark(&mut self) -> Result<u8, Fail> {
        let Some((mark, rest)) = self.rest.split_first() else {
            return Err(fail("the end came too early"));
        };
        self.rest = rest;
        Ok(*mark)
    }

    fn length(&mut self, len: usize) -> Result<u32, Fail> {
        self.number(len).map(|length| u32::try_from(length).unwrap_or(u32::MAX))
    }

    fn text(&mut self, len: u32) -> Result<Token<'de>, Fail> {
        match std::str::from_utf8(self.take(len as usize)?) {
            Ok(text) => Ok(Token::Text(text)),
            Err(_) => Err(fail("words that are no UTF-8")),
        }
    }

    fn block(&mut self, len: u32) -> Result<Token<'de>, Fail> {
        self.take(len as usize).map(Token::Bytes)
    }

    fn signed(&mut self, len: usize) -> Result<Token<'de>, Fail> {
        let unused = 64 - 8 * len;
        let value = (self.number(len)? << unused).cast_signed() >> unused;
        Ok(u64::try_from(value).map_or(Token::Negative(value), Token::Unsigned))
    }

    #[expect(clippy::cast_possible_truncation, reason = "as many bytes were read")]
    fn token(&mut self) -> Result<Token<'de>, Fail> {
        let mark = self.mark()?;
        match mark {
            0x00..=0x7f => Ok(Token::Unsigned(mark.into())),
            0x80..=0x8f => Ok(Token::Map((mark & 0xf).into())),
            0x90..=0x9f => Ok(Token::List((mark & 0xf).into())),
            0xa0..=0xbf => self.text((mark & 0x1f).into()),
            0xc0 => Ok(Token::Nil),
            0xc2 | 0xc3 => Ok(Token::Bool(mark == 0xc3)),
            0xc4..=0xc6 => {
                let len = self.length(1 << (mark - 0xc4))?;
                self.block(len)
            }
            0xca => Ok(Token::Float(f32::from_bits(self.number(4)? as u32).into())),
            0xcb => Ok(Token::Float(f64::from_bits(self.number(8)?))),
            0xcc..=0xcf => self.number(1 << (mark - 0xcc)).map(Token::Unsigned),
            0xd0..=0xd3 => self.signed(1 << (mark - 0xd0)),
            0xd9..=0xdb => {
                let len = self.length(1 << (mark - 0xd9))?;
                self.text(len)
            }
            0xdc | 0xdd => self.length(2 << (mark - 0xdc)).map(Token::List),
            0xde | 0xdf => self.length(2 << (mark - 0xde)).map(Token::Map),
            0xe0..=0xff => Ok(Token::Negative(mark.cast_signed().into())),
            0xc1 | 0xc7..=0xc9 | 0xd4..=0xd8 => Err(fail("a mark the contract does not use")),
        }
    }

    /// Passes over one value, however deep it is.
    fn skip(&mut self) -> Result<(), Fail> {
        let mut left: u64 = 1;
        while left > 0 {
            left -= 1;
            left += match self.token()? {
                Token::List(count) => u64::from(count),
                Token::Map(count) => 2 * u64::from(count),
                _ => 0,
            };
        }
        Ok(())
    }

    fn signed_number(&mut self) -> Result<i64, Fail> {
        match self.token()? {
            Token::Negative(value) => Ok(value),
            Token::Unsigned(value) => value.try_into().map_err(|_| fail("a number too large")),
            _ => Err(wanted("a number")),
        }
    }

    fn unsigned_number(&mut self) -> Result<u64, Fail> {
        match self.token()? {
            Token::Unsigned(value) => Ok(value),
            Token::Negative(_) => Err(fail("a number below zero")),
            _ => Err(wanted("a number")),
        }
    }

    #[expect(clippy::cast_precision_loss, reason = "whoever reads a float takes its precision")]
    fn float(&mut self) -> Result<f64, Fail> {
        match self.token()? {
            Token::Float(value) => Ok(value),
            Token::Unsigned(value) => Ok(value as f64),
            Token::Negative(value) => Ok(value as f64),
            _ => Err(wanted("a number")),
        }
    }

    #[inline]
    fn words(&mut self) -> Result<&'de str, Fail> {
        // Nearly every word is a field's name, and those are short.
        if let [mark @ 0xa0..=0xbf, rest @ ..] = self.rest
            && let Some((text, rest)) = rest.split_at_checked(usize::from(mark & 0x1f))
            && let Ok(text) = std::str::from_utf8(text)
        {
            self.rest = rest;
            return Ok(text);
        }
        match self.token()? {
            Token::Text(text) => Ok(text),
            _ => Err(wanted("text")),
        }
    }

    fn bytes(&mut self) -> Result<&'de [u8], Fail> {
        match self.token()? {
            Token::Bytes(bytes) => Ok(bytes),
            _ => Err(wanted("a block of bytes")),
        }
    }

    fn list(&mut self) -> Result<u32, Fail> {
        match self.token()? {
            Token::List(count) => Ok(count),
            _ => Err(wanted("a list")),
        }
    }

    fn map(&mut self) -> Result<u32, Fail> {
        match self.token()? {
            Token::Map(count) => Ok(count),
            _ => Err(wanted("a map")),
        }
    }

    #[inline]
    fn deeper(&mut self) -> Result<(), Fail> {
        self.depth += 1;
        if self.depth > DEEPEST { Err(fail("too much in itself")) } else { Ok(()) }
    }

    /// Whether a variant with data follows, whose map is then opened; without data its name does.
    fn opens_variant(&mut self) -> Result<bool, Fail> {
        match self.rest.first() {
            Some(0xa0..=0xbf | 0xd9..=0xdb) => Ok(false),
            _ => match self.map()? {
                1 => Ok(true),
                _ => Err(wanted("one variant")),
            },
        }
    }
}

/// The parts of a list or a map that are still to come.
struct Parts<'a, 'de> {
    reader: &'a mut Reader<'de>,
    left: u32,
}

impl<'a, 'de> Parts<'a, 'de> {
    fn new(reader: &'a mut Reader<'de>, left: u32) -> Result<Self, Fail> {
        reader.deeper()?;
        reader.parts = reader.parts.checked_sub(left).ok_or_else(|| fail("too many parts"))?;
        Ok(Self { reader, left })
    }

    #[inline]
    fn next(&mut self) -> bool {
        let is_there = self.left > 0;
        self.left = self.left.saturating_sub(1);
        is_there
    }

    /// Each part is at least a byte, so no length promises more than there is.
    fn hint(&self) -> usize {
        self.reader.rest.len().min(self.left as usize)
    }

    fn end(self) -> Result<(), Fail> {
        self.reader.depth -= 1;
        if self.left == 0 { Ok(()) } else { Err(fail("more parts than expected")) }
    }
}

impl<'de> SeqAccess<'de> for Parts<'_, 'de> {
    type Error = Fail;

    fn next_element_seed<T: DeserializeSeed<'de>>(
        &mut self,
        seed: T,
    ) -> Result<Option<T::Value>, Fail> {
        if self.next() { seed.deserialize(&mut *self.reader).map(Some) } else { Ok(None) }
    }

    fn size_hint(&self) -> Option<usize> {
        Some(self.hint())
    }
}

impl<'de> MapAccess<'de> for Parts<'_, 'de> {
    type Error = Fail;

    fn next_key_seed<K: DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, Fail> {
        if self.next() { seed.deserialize(&mut *self.reader).map(Some) } else { Ok(None) }
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value, Fail> {
        seed.deserialize(&mut *self.reader)
    }

    fn size_hint(&self) -> Option<usize> {
        Some(self.hint())
    }
}

/// A variant: its name is next, and behind it its data if it has some.
struct Variant<'a, 'de> {
    reader: &'a mut Reader<'de>,
    has_data: bool,
}

impl Variant<'_, '_> {
    fn needs_data(&self) -> Result<(), Fail> {
        if self.has_data { Ok(()) } else { Err(fail("a variant without its data")) }
    }
}

impl<'de> EnumAccess<'de> for Variant<'_, 'de> {
    type Error = Fail;
    type Variant = Self;

    fn variant_seed<V: DeserializeSeed<'de>>(self, seed: V) -> Result<(V::Value, Self), Fail> {
        let name = seed.deserialize(&mut *self.reader)?;
        Ok((name, self))
    }
}

impl<'de> VariantAccess<'de> for Variant<'_, 'de> {
    type Error = Fail;

    // A variant that has data in another version is still that variant.
    fn unit_variant(self) -> Result<(), Fail> {
        if self.has_data { self.reader.skip() } else { Ok(()) }
    }

    fn newtype_variant_seed<T: DeserializeSeed<'de>>(self, seed: T) -> Result<T::Value, Fail> {
        self.needs_data()?;
        seed.deserialize(self.reader)
    }

    fn tuple_variant<V: Visitor<'de>>(self, _: usize, visitor: V) -> Result<V::Value, Fail> {
        self.needs_data()?;
        self.reader.deserialize_seq(visitor)
    }

    fn struct_variant<V: Visitor<'de>>(
        self,
        _: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Fail> {
        self.needs_data()?;
        self.reader.deserialize_map(visitor)
    }
}

/// What is read in one way for many types; the type itself checks that the value fits.
macro_rules! plain {
    ($($method:ident $read:ident $visit:ident;)*) => {$(
        fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Fail> {
            visitor.$visit(self.$read()?)
        }
    )*};
}

impl<'de> Deserializer<'de> for &mut Reader<'de> {
    type Error = Fail;

    plain! {
        deserialize_i8 signed_number visit_i64;
        deserialize_i16 signed_number visit_i64;
        deserialize_i32 signed_number visit_i64;
        deserialize_i64 signed_number visit_i64;
        deserialize_u8 unsigned_number visit_u64;
        deserialize_u16 unsigned_number visit_u64;
        deserialize_u32 unsigned_number visit_u64;
        deserialize_u64 unsigned_number visit_u64;
        deserialize_f32 float visit_f64;
        deserialize_f64 float visit_f64;
        deserialize_char words visit_borrowed_str;
        deserialize_str words visit_borrowed_str;
        deserialize_string words visit_borrowed_str;
        deserialize_identifier words visit_borrowed_str;
        deserialize_bytes bytes visit_borrowed_bytes;
        deserialize_byte_buf bytes visit_borrowed_bytes;
    }

    fn is_human_readable(&self) -> bool {
        false
    }

    /// Only for a type that takes whatever comes, as a JSON value does.
    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Fail> {
        let before = self.rest;
        match self.token()? {
            Token::Nil => visitor.visit_unit(),
            Token::Bool(value) => visitor.visit_bool(value),
            Token::Unsigned(value) => visitor.visit_u64(value),
            Token::Negative(value) => visitor.visit_i64(value),
            Token::Float(value) => visitor.visit_f64(value),
            Token::Text(text) => visitor.visit_borrowed_str(text),
            Token::Bytes(bytes) => visitor.visit_borrowed_bytes(bytes),
            Token::List(_) => {
                self.rest = before;
                self.deserialize_seq(visitor)
            }
            Token::Map(_) => {
                self.rest = before;
                self.deserialize_map(visitor)
            }
        }
    }

    fn deserialize_bool<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Fail> {
        match self.token()? {
            Token::Bool(value) => visitor.visit_bool(value),
            _ => Err(wanted("yes or no")),
        }
    }

    fn deserialize_i128<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Fail> {
        let bytes = self.bytes()?.try_into().map_err(|_| wanted("a number of 128 bits"))?;
        visitor.visit_i128(i128::from_be_bytes(bytes))
    }

    fn deserialize_u128<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Fail> {
        let bytes = self.bytes()?.try_into().map_err(|_| wanted("a number of 128 bits"))?;
        visitor.visit_u128(u128::from_be_bytes(bytes))
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Fail> {
        match self.rest {
            [0xc0, rest @ ..] => {
                self.rest = rest;
                visitor.visit_none()
            }
            _ => visitor.visit_some(self),
        }
    }

    fn deserialize_unit<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Fail> {
        match self.token()? {
            Token::Nil => visitor.visit_unit(),
            _ => Err(wanted("nothing")),
        }
    }

    fn deserialize_unit_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        visitor: V,
    ) -> Result<V::Value, Fail> {
        self.deserialize_unit(visitor)
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        visitor: V,
    ) -> Result<V::Value, Fail> {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_seq<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Fail> {
        let count = self.list()?;
        let mut parts = Parts::new(self, count)?;
        let value = visitor.visit_seq(&mut parts)?;
        parts.end()?;
        Ok(value)
    }

    fn deserialize_tuple<V: Visitor<'de>>(self, _: usize, visitor: V) -> Result<V::Value, Fail> {
        self.deserialize_seq(visitor)
    }

    fn deserialize_tuple_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        _: usize,
        visitor: V,
    ) -> Result<V::Value, Fail> {
        self.deserialize_seq(visitor)
    }

    fn deserialize_map<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Fail> {
        let count = self.map()?;
        let mut parts = Parts::new(self, count)?;
        let value = visitor.visit_map(&mut parts)?;
        parts.end()?;
        Ok(value)
    }

    fn deserialize_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        _: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Fail> {
        self.deserialize_map(visitor)
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _: &'static str,
        _: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Fail> {
        let has_data = self.opens_variant()?;
        self.deeper()?;
        let value = visitor.visit_enum(Variant { reader: &mut *self, has_data })?;
        self.depth -= 1;
        Ok(value)
    }

    fn deserialize_ignored_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Fail> {
        self.skip()?;
        visitor.visit_unit()
    }
}
