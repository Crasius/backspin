//! One message with its values. The format is ICU's; [`backspin_words::message`] reads and writes
//! it, for add-ons too. Here stand the values the app gives, and Unicode's plural rules.

use std::borrow::Cow;
use std::str::FromStr;

use backspin_words::{By, Given, Tongue};
use fixed_decimal::Decimal;
use icu_locale_core::Locale;
use icu_plurals::{PluralCategory, PluralOperands, PluralRules};

use crate::catalog::Text;
use crate::kept::Kept;
use crate::language::{Language, language};

pub use backspin_words::SyntaxError;

/// A value for a message ([`crate::t!`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value<'a> {
    Text(Cow<'a, str>),
    /// A number's digits, with a point before its decimals.
    Number(String),
    /// Words said in the language of the message they stand in.
    Kept(Kept),
}

impl Value<'_> {
    /// `value` rounded to `places` decimals.
    pub fn decimal(value: f64, places: usize) -> Self {
        Self::Number(format!("{value:.places$}"))
    }

    pub(crate) fn into_owned(self) -> Value<'static> {
        match self {
            Self::Text(text) => Value::Text(Cow::Owned(text.into_owned())),
            Self::Number(digits) => Value::Number(digits),
            Self::Kept(words) => Value::Kept(words),
        }
    }
}

impl<'a> From<&'a str> for Value<'a> {
    fn from(text: &'a str) -> Self {
        Self::Text(Cow::Borrowed(text))
    }
}

impl<'a> From<&'a String> for Value<'a> {
    fn from(text: &'a String) -> Self {
        Self::Text(Cow::Borrowed(text))
    }
}

impl From<String> for Value<'_> {
    fn from(text: String) -> Self {
        Self::Text(Cow::Owned(text))
    }
}

impl From<bool> for Value<'_> {
    /// `true` or `false`, for a `select`.
    fn from(is: bool) -> Self {
        Self::Text(Cow::Borrowed(if is { "true" } else { "false" }))
    }
}

impl From<Kept> for Value<'_> {
    fn from(words: Kept) -> Self {
        Self::Kept(words)
    }
}

impl From<&Kept> for Value<'_> {
    fn from(words: &Kept) -> Self {
        Self::Kept(words.clone())
    }
}

impl From<Text> for Value<'_> {
    fn from(words: Text) -> Self {
        Self::Kept(words.into())
    }
}

macro_rules! numbers {
    ($($number:ty),+) => {$(
        impl From<$number> for Value<'_> {
            fn from(value: $number) -> Self {
                Self::Number(value.to_string())
            }
        }
    )+};
}
numbers!(u8, u16, u32, u64, usize, i8, i16, i32, i64, isize);

/// One message of a catalog. A catalog keeps what it read for the rest of the process, one file
/// per language, so the text of a message is kept for good too.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    /// The whole text of a message without values; else the message as its file spells it.
    words: &'static str,
    /// `None` for a message without values.
    read: Option<backspin_words::Message<'static>>,
}

fn for_good(text: String) -> &'static str {
    Box::leak(text.into_boxed_str())
}

impl Message {
    pub fn parse(source: &str) -> Result<Self, SyntaxError> {
        if let Some(words) = backspin_words::Message::parse(source)?.words() {
            return Ok(Self { words: for_good(words.into_owned()), read: None });
        }
        let words = for_good(source.to_owned());
        Ok(Self { words, read: Some(backspin_words::Message::parse(words)?) })
    }

    /// The text of a message without values.
    pub fn words(&self) -> &'static str {
        self.words
    }

    /// The message in `language` with `values` in their places; a value nobody gave shows as
    /// its name in braces.
    pub fn write(&self, values: &[(&str, Value<'_>)], language: &'static Language) -> String {
        let Some(read) = &self.read else { return self.words.to_owned() };
        write(read, values, language)
    }
}

fn write(
    message: &backspin_words::Message<'_>,
    values: &[(&str, Value<'_>)],
    language: &'static Language,
) -> String {
    let given = |name: &str| {
        let (_, value) = values.iter().find(|(has, _)| *has == name)?;
        Some(match value {
            Value::Text(text) => Given::Text(Cow::Borrowed(text)),
            Value::Number(digits) => Given::Number(Cow::Borrowed(digits)),
            Value::Kept(words) => Given::Said(Cow::Owned(words.said_in(language))),
        })
    };
    message.write(&given, language)
}

/// A message an add-on handed over with places the app fills, in the language in use; one that does
/// not read is said as it is.
pub fn said(message: &str, values: &[(&str, Value<'_>)]) -> String {
    match backspin_words::Message::parse(message) {
        Ok(read) => write(&read, values, language()),
        Err(_) => message.to_owned(),
    }
}

impl Tongue for Language {
    fn decimal(&self) -> char {
        self.decimal
    }

    fn group(&self) -> char {
        self.group
    }

    fn form(&self, by: By, digits: &str) -> &'static str {
        let amount = Decimal::from_str(digits).ok();
        let category = amount
            .and_then(|amount| Some(rules(self, by)?.category_for(PluralOperands::from(&amount))));
        category.map_or("other", form)
    }
}

/// The forms `language` has for amounts or ranks; none for a choice by a word.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn forms(language: &Language, by: By) -> Vec<&'static str> {
    rules(language, by).map(|rules| rules.categories().map(form).collect()).unwrap_or_default()
}

/// The rules of `language` for amounts or ranks; `None` for a choice by a word.
fn rules(language: &Language, by: By) -> Option<PluralRules> {
    let locale = Locale::try_from_str(language.tag).ok()?;
    match by {
        By::Amount => PluralRules::try_new_cardinal((&locale).into()).ok(),
        By::Rank => PluralRules::try_new_ordinal((&locale).into()).ok(),
        By::Word => None,
    }
}

/// A form's name in a message.
const fn form(category: PluralCategory) -> &'static str {
    match category {
        PluralCategory::Zero => "zero",
        PluralCategory::One => "one",
        PluralCategory::Two => "two",
        PluralCategory::Few => "few",
        PluralCategory::Many => "many",
        PluralCategory::Other => "other",
    }
}
