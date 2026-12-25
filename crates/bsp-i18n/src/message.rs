//! One message in the ICU message format: read once, written with its values.
//!
//! - `{name}` puts a value in as it is; a number gets the language's decimal sign.
//! - `{name, number}` also parts its thousands.
//! - `{count, plural, =0 {none} one {# clip} other {# clips}}` picks by amount: an exact `=n`
//!   first, then the form Unicode's rules give the amount in the language, then `other`, which
//!   every choice needs. `#` is the amount as `{count, number}` writes it.
//! - `{place, selectordinal, one {#st} two {#nd} few {#rd} other {#th}}` does so for a rank.
//! - `{kind, select, clip {the clip} other {the recording}}` picks by a word.
//! - A brace or a `#` as itself stands in quotes: `'{'`. Any other apostrophe is an apostrophe,
//!   two in a row are one.
//!
//! Dates and units have no form of their own here: a date is a message with `{day}` and `{month}`
//! values, so each language orders it, and the month's name is a message too.

use std::borrow::Cow;
use std::fmt;
use std::iter::Peekable;
use std::str::{Chars, FromStr};

use fixed_decimal::Decimal;
use icu_locale_core::Locale;
use icu_plurals::{PluralCategory, PluralOperands, PluralRules};

use crate::catalog::Text;
use crate::kept::Kept;
use crate::language::Language;
use crate::number;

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

/// Why a message does not read, for the crate's check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyntaxError(String);

impl fmt::Display for SyntaxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SyntaxError {}

/// One message (module doc).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    /// The whole text of a message without values; else the message as its file spells it.
    words: Box<str>,
    /// Empty for a message without values.
    parts: Vec<Part>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Part {
    Words(String),
    Value(String),
    Number(String),
    Choice { name: String, by: By, cases: Vec<(String, Vec<Part>)> },
}

/// What a choice goes by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum By {
    Amount,
    Rank,
    Word,
}

impl Message {
    pub fn parse(source: &str) -> Result<Self, SyntaxError> {
        let mut reader = Reader { rest: source.chars().peekable() };
        let parts = reader.parts(None, false)?;
        Ok(match parts.as_slice() {
            [] => Self { words: "".into(), parts: Vec::new() },
            [Part::Words(words)] => Self { words: words.as_str().into(), parts: Vec::new() },
            _ => Self { words: source.into(), parts },
        })
    }

    /// The text of a message without values.
    pub fn words(&self) -> &str {
        &self.words
    }

    /// The message in `language` with `values` in their places; a value nobody gave shows as
    /// its name in braces.
    pub fn write(&self, values: &[(&str, Value<'_>)], language: &'static Language) -> String {
        if self.parts.is_empty() {
            return self.words.to_string();
        }
        let mut written = String::with_capacity(self.words.len());
        write_parts(&self.parts, values, language, &mut written);
        written
    }

    /// The names of its values, sorted, each once.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn names(&self) -> std::collections::BTreeSet<&str> {
        let mut names = std::collections::BTreeSet::new();
        each_part(&self.parts, &mut |part| match part {
            Part::Words(_) => {}
            Part::Value(name) | Part::Number(name) | Part::Choice { name, .. } => {
                names.insert(name.as_str());
            }
        });
        names
    }

    /// The first form of an amount or a rank that `language` has and a choice here leaves out.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn missing_form(&self, language: &Language) -> Option<&'static str> {
        let mut missing = None;
        each_part(&self.parts, &mut |part| {
            let Part::Choice { by, cases, .. } = part else { return };
            let Some(rules) = rules(language, *by) else { return };
            let has = |form: &str| cases.iter().any(|(case, _)| case == form);
            missing = missing.or_else(|| rules.categories().map(form).find(|form| !has(form)));
        });
        missing
    }
}

#[cfg(any(test, feature = "test-support"))]
fn each_part<'a>(parts: &'a [Part], each: &mut impl FnMut(&'a Part)) {
    for part in parts {
        each(part);
        if let Part::Choice { cases, .. } = part {
            for (_, parts) in cases {
                each_part(parts, each);
            }
        }
    }
}

fn write_parts(
    parts: &[Part],
    values: &[(&str, Value<'_>)],
    language: &'static Language,
    written: &mut String,
) {
    for part in parts {
        let name = match part {
            Part::Words(words) => {
                written.push_str(words);
                continue;
            }
            Part::Value(name) | Part::Number(name) | Part::Choice { name, .. } => name,
        };
        let Some((_, value)) = values.iter().find(|(has, _)| has == name) else {
            written.extend(["{", name, "}"]);
            continue;
        };
        match (part, value) {
            (Part::Choice { by, cases, .. }, _) => {
                if let Some(parts) = chosen(*by, cases, value, language) {
                    write_parts(parts, values, language, written);
                }
            }
            (_, Value::Text(text)) => written.push_str(text),
            (_, Value::Kept(words)) => written.push_str(&words.said_in(language)),
            (Part::Number(_), Value::Number(digits)) => {
                written.push_str(&number::grouped(digits, language));
            }
            (_, Value::Number(digits)) => written.push_str(&number::plain(digits, language)),
        }
    }
}

/// The case `value` picks (module doc).
fn chosen<'a>(
    by: By,
    cases: &'a [(String, Vec<Part>)],
    value: &Value<'_>,
    language: &Language,
) -> Option<&'a [Part]> {
    let case = |wanted: &str| cases.iter().find(|(case, _)| case == wanted).map(|(_, parts)| parts);
    let picked = match value {
        Value::Text(text) => case(text),
        // Its words differ between languages, so no case names them.
        Value::Kept(_) => None,
        Value::Number(digits) => case(&format!("={digits}")).or_else(|| {
            let amount = PluralOperands::from(&Decimal::from_str(digits).ok()?);
            case(form(rules(language, by)?.category_for(amount)))
        }),
    };
    picked.or_else(|| case("other")).map(Vec::as_slice)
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

struct Reader<'a> {
    rest: Peekable<Chars<'a>>,
}

impl Reader<'_> {
    /// The parts up to the end, or up to the brace that closes a case. `amount` is the name `#`
    /// stands for.
    fn parts(&mut self, amount: Option<&str>, in_case: bool) -> Result<Vec<Part>, SyntaxError> {
        let mut parts = Vec::new();
        let mut words = String::new();
        loop {
            let part = match self.rest.next() {
                None if in_case => return Err(SyntaxError("a case is not closed".to_owned())),
                None => break,
                Some('}') if in_case => break,
                Some('}') => return Err(SyntaxError("a `}` closes nothing".to_owned())),
                Some('\'') => {
                    self.apostrophe(amount.is_some(), &mut words);
                    continue;
                }
                Some('{') => self.value(amount)?,
                Some('#') if let Some(name) = amount => Part::Number(name.to_owned()),
                Some(other) => {
                    words.push(other);
                    continue;
                }
            };
            if !words.is_empty() {
                parts.push(Part::Words(std::mem::take(&mut words)));
            }
            parts.push(part);
        }
        if !words.is_empty() {
            parts.push(Part::Words(words));
        }
        Ok(parts)
    }

    /// After an apostrophe: one for two, the start of a quote before a sign, else itself.
    fn apostrophe(&mut self, in_amount: bool, words: &mut String) {
        match self.rest.peek() {
            Some('\'') => {
                self.rest.next();
                words.push('\'');
            }
            Some('{' | '}') => self.quoted(words),
            Some('#') if in_amount => self.quoted(words),
            _ => words.push('\''),
        }
    }

    fn quoted(&mut self, words: &mut String) {
        while let Some(next) = self.rest.next() {
            if next != '\'' {
                words.push(next);
            } else if self.rest.next_if_eq(&'\'').is_some() {
                words.push('\'');
            } else {
                return;
            }
        }
    }

    /// What stands between braces, after the opening one.
    fn value(&mut self, amount: Option<&str>) -> Result<Part, SyntaxError> {
        let name = self.word()?;
        if self.closes_or_goes_on(&name)? {
            return Ok(Part::Value(name));
        }
        let by = match self.word()?.as_str() {
            "number" if self.closes_or_goes_on(&name)? => return Ok(Part::Number(name)),
            "plural" => By::Amount,
            "selectordinal" => By::Rank,
            "select" => By::Word,
            other => return Err(SyntaxError(format!("`{name}` has the unknown form `{other}`"))),
        };
        if self.closes_or_goes_on(&name)? {
            return Err(SyntaxError(format!("the choice by `{name}` has no cases")));
        }
        let amount = if by == By::Word { amount } else { Some(name.as_str()) };
        let mut cases: Vec<(String, Vec<Part>)> = Vec::new();
        while self.rest.next_if_eq(&'}').is_none() {
            let case = self.word()?;
            let is_known = by == By::Word || is_form(&case);
            if !is_known || cases.iter().any(|(has, _)| *has == case) {
                return Err(SyntaxError(format!("`{name}` has no place for a case `{case}`")));
            }
            if self.rest.next() != Some('{') {
                return Err(SyntaxError(format!("the case `{case}` of `{name}` has no braces")));
            }
            cases.push((case, self.parts(amount, true)?));
            self.space();
        }
        if !cases.iter().any(|(case, _)| case == "other") {
            return Err(SyntaxError(format!("the choice by `{name}` has no `other`")));
        }
        Ok(Part::Choice { name, by, cases })
    }

    /// Whether the braces close here; `false` after a comma.
    fn closes_or_goes_on(&mut self, name: &str) -> Result<bool, SyntaxError> {
        match self.rest.next() {
            Some('}') => Ok(true),
            Some(',') => Ok(false),
            _ => Err(SyntaxError(format!("`{name}` is not closed"))),
        }
    }

    /// The next word, without the space around it.
    fn word(&mut self) -> Result<String, SyntaxError> {
        self.space();
        let mut word = String::new();
        while let Some(next) =
            self.rest.next_if(|next| next.is_alphanumeric() || matches!(next, '_' | '-' | '='))
        {
            word.push(next);
        }
        self.space();
        if word.is_empty() {
            return Err(SyntaxError("a name is missing after a `{` or a comma".to_owned()));
        }
        Ok(word)
    }

    fn space(&mut self) {
        while self.rest.next_if(|next| next.is_whitespace()).is_some() {}
    }
}

/// Whether `case` can stand in a choice by amount or rank.
fn is_form(case: &str) -> bool {
    match case.strip_prefix('=') {
        Some(digits) => digits.parse::<i64>().is_ok(),
        None => matches!(case, "zero" | "one" | "two" | "few" | "many" | "other"),
    }
}
