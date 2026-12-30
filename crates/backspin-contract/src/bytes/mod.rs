//! The bytes of the contract: `MessagePack` with field names, in one small writer and one small
//! reader.
//!
//! They exist for the size of an add-on. A general library is generic over where it reads and
//! writes, so the compiler makes every type's code once per place and once per kind of number;
//! in the first add-on that was three quarters of the file. Here a type is written into a `Vec`
//! and read from a slice, once each, and whatever does not depend on the type is one function.
//!
//! What a value looks like: a struct is a map from field names, an enum without data its name, an
//! enum with data a map of one entry, `None` is nil and `Some` the value itself, a number takes
//! the shortest form. This is what other libraries write too, so any tool can read a message.

pub mod packed;
mod read;
#[cfg(test)]
mod tests;
mod write;

use std::fmt;

pub(crate) use read::{elements, read};
pub(crate) use write::{name, write};

/// Why something could not be read or written. One pointer wide: it travels in the result of
/// every small step.
#[expect(clippy::box_collection, reason = "a String is three pointers wide")]
pub(crate) struct Fail(Box<String>);

impl Fail {
    #[cold]
    fn new(text: fmt::Arguments<'_>) -> Self {
        Self(Box::new(text.to_string()))
    }

    pub(crate) fn into_text(self) -> String {
        *self.0
    }
}

impl fmt::Debug for Fail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Display for Fail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Fail {}

impl serde::ser::Error for Fail {
    fn custom<T: fmt::Display>(text: T) -> Self {
        Self::new(format_args!("{text}"))
    }
}

impl serde::de::Error for Fail {
    fn custom<T: fmt::Display>(text: T) -> Self {
        Self::new(format_args!("{text}"))
    }

    // Without the value that was found: printing one needs the code that prints floats.
    fn invalid_type(_: serde::de::Unexpected<'_>, wanted: &dyn serde::de::Expected) -> Self {
        Self::new(format_args!("something else where {wanted} belongs"))
    }

    fn invalid_value(_: serde::de::Unexpected<'_>, wanted: &dyn serde::de::Expected) -> Self {
        Self::new(format_args!("a value that is not {wanted}"))
    }
}
