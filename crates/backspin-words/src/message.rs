//! One message in the ICU message format: read, and written with its values.
//!
//! - `{name}` puts a value in as it is; a number gets the language's decimal sign.
//! - `{name, number}` also parts its thousands.
//! - `{count, plural, =0 {none} one {# clip} other {# clips}}` picks by amount: an exact `=n`
//!   first, then the form the language gives the amount, then `other`, which every choice needs.
//!   `#` is the amount as `{count, number}` writes it.
//! - `{place, selectordinal, one {#st} two {#nd} few {#rd} other {#th}}` does so for a rank.
//! - `{kind, select, clip {the clip} other {the recording}}` picks by a word.
//! - A brace or a `#` as itself stands in quotes: `'{'`. Any other apostrophe is an apostrophe,
//!   two in a row are one.
//!
//! Dates and units have no form of their own here: a date is a message with `{day}` and `{month}`
//! values, so each language orders it, and the month's name is a message too.
//!
//! A message borrows its source, so reading one before it is written costs little and nobody has
//! to keep it.

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::fmt;

/// How a language writes numbers and names amounts.
pub trait Tongue {
    /// What parts a number's whole from its fraction.
    fn decimal(&self) -> char;
    /// What parts a number's thousands.
    fn group(&self) -> char;
    /// The form of an amount or a rank: `one`, `few`, `other`.
    fn form(&self, by: By, digits: &str) -> &'static str;
}

/// What a message gets for one of its names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Given<'a> {
    Text(Cow<'a, str>),
    /// A number's digits, with a point before its decimals.
    Number(Cow<'a, str>),
    /// Words of the message's own language; no case of a `select` names them, because they differ
    /// between languages.
    Said(Cow<'a, str>),
}

/// Why a message does not read.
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
pub struct Message<'a> {
    parts: Vec<Part<'a>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Part<'a> {
    Words(&'a str),
    Value(&'a str),
    Number(&'a str),
    Choice { name: &'a str, by: By, cases: Vec<(&'a str, Vec<Part<'a>>)> },
}

/// What a choice goes by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    Amount,
    Rank,
    Word,
}

impl<'a> Message<'a> {
    pub fn parse(source: &'a str) -> Result<Self, SyntaxError> {
        let parts = Reader { source, at: 0 }.parts(None, false)?;
        Ok(Self { parts })
    }

    /// The text of a message without values; `None` for one that takes some.
    pub fn words(&self) -> Option<Cow<'a, str>> {
        let mut words = Cow::Borrowed("");
        for part in &self.parts {
            let Part::Words(own) = part else { return None };
            // `Cow` borrows for as long as one part is all there is.
            words += *own;
        }
        Some(words)
    }

    /// The message with what `given` has for its names. A value nobody gave shows as its name in
    /// braces.
    pub fn write<'v>(
        &self,
        given: &dyn Fn(&str) -> Option<Given<'v>>,
        tongue: &dyn Tongue,
    ) -> String {
        let mut written = String::new();
        write_parts(&self.parts, given, tongue, &mut written);
        written
    }

    /// The names of its values, sorted, each once.
    pub fn names(&self) -> BTreeSet<&'a str> {
        let mut names = BTreeSet::new();
        each_part(&self.parts, &mut |part| match part {
            Part::Words(_) => {}
            Part::Value(name) | Part::Number(name) | Part::Choice { name, .. } => {
                names.insert(*name);
            }
        });
        names
    }

    /// The first form of an amount or a rank that a language has and a choice here leaves out;
    /// `forms` are the language's.
    pub fn missing_form(
        &self,
        forms: impl Fn(By) -> Vec<&'static str>,
    ) -> Option<(By, &'static str)> {
        let mut missing = None;
        each_part(&self.parts, &mut |part| {
            let Part::Choice { by, cases, .. } = part else { return };
            let has = |form: &str| cases.iter().any(|(case, _)| *case == form);
            let own = || forms(*by).into_iter().find(|form| !has(form)).map(|form| (*by, form));
            missing = missing.or_else(own);
        });
        missing
    }
}

fn each_part<'a, 'p>(parts: &'p [Part<'a>], each: &mut impl FnMut(&'p Part<'a>)) {
    for part in parts {
        each(part);
        if let Part::Choice { cases, .. } = part {
            for (_, parts) in cases {
                each_part(parts, each);
            }
        }
    }
}

fn write_parts<'v>(
    parts: &[Part<'_>],
    given: &dyn Fn(&str) -> Option<Given<'v>>,
    tongue: &dyn Tongue,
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
        let Some(value) = given(name) else {
            written.extend(["{", name, "}"]);
            continue;
        };
        match (part, value) {
            (Part::Choice { by, cases, .. }, value) => {
                if let Some(parts) = chosen(*by, cases, &value, tongue) {
                    write_parts(parts, given, tongue, written);
                }
            }
            (_, Given::Text(text) | Given::Said(text)) => written.push_str(&text),
            (Part::Number(_), Given::Number(digits)) => {
                written.push_str(&grouped(&digits, tongue));
            }
            (_, Given::Number(digits)) => written.push_str(&plain(&digits, tongue)),
        }
    }
}

/// The case `value` picks (module doc).
fn chosen<'p, 'a>(
    by: By,
    cases: &'p [(&'a str, Vec<Part<'a>>)],
    value: &Given<'_>,
    tongue: &dyn Tongue,
) -> Option<&'p [Part<'a>]> {
    let case =
        |wanted: &str| cases.iter().find(|(case, _)| *case == wanted).map(|(_, parts)| parts);
    let picked = match value {
        Given::Text(text) => case(text),
        Given::Said(_) => None,
        Given::Number(digits) => {
            let is_exact = |(case, _): &&(&str, _)| case.strip_prefix('=') == Some(digits);
            let exact = cases.iter().find(is_exact).map(|(_, parts)| parts);
            exact.or_else(|| (by != By::Word).then(|| case(tongue.form(by, digits))).flatten())
        }
    };
    picked.or_else(|| case("other")).map(Vec::as_slice)
}

/// `digits` with the language's decimal sign and no parted thousands: `2026`, `1,5`.
pub fn plain(digits: &str, tongue: &dyn Tongue) -> String {
    digits.replace('.', tongue.decimal().encode_utf8(&mut [0; 4]))
}

/// `digits` with their thousands parted: `12,480`, `1.234,5`.
pub fn grouped(digits: &str, tongue: &dyn Tongue) -> String {
    let (sign, digits) = digits.strip_prefix('-').map_or(("", digits), |rest| ("-", rest));
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    let mut written = String::with_capacity(digits.len() + digits.len() / 3 + 1);
    written.push_str(sign);
    for (at, digit) in whole.chars().enumerate() {
        if at > 0 && (whole.len() - at).is_multiple_of(3) {
            written.push(tongue.group());
        }
        written.push(digit);
    }
    if !fraction.is_empty() {
        written.push(tongue.decimal());
        written.push_str(fraction);
    }
    written
}

/// Reads a message from the front.
struct Reader<'a> {
    source: &'a str,
    /// The byte that comes next.
    at: usize,
}

impl<'a> Reader<'a> {
    fn rest(&self) -> &'a str {
        self.source.get(self.at..).unwrap_or_default()
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn next(&mut self) -> Option<char> {
        let next = self.peek()?;
        self.at += next.len_utf8();
        Some(next)
    }

    fn takes(&mut self, wanted: char) -> bool {
        let is_it = self.peek() == Some(wanted);
        if is_it {
            self.at += wanted.len_utf8();
        }
        is_it
    }

    /// The parts up to the end, or up to the brace that closes a case. `amount` is the name `#`
    /// stands for.
    fn parts(
        &mut self,
        amount: Option<&'a str>,
        in_case: bool,
    ) -> Result<Vec<Part<'a>>, SyntaxError> {
        let mut parts = Vec::new();
        let mut from = self.at;
        loop {
            let here = self.at;
            let part = match self.next() {
                None if in_case => return Err(SyntaxError("a case is not closed".to_owned())),
                Some('}') if !in_case => {
                    return Err(SyntaxError("a `}` closes nothing".to_owned()));
                }
                None | Some('}') => {
                    self.words(from, here, &mut parts);
                    return Ok(parts);
                }
                Some('\'') => {
                    let is_sign = match self.peek() {
                        Some('{' | '}') => true,
                        Some('#') => amount.is_some(),
                        _ => false,
                    };
                    if is_sign {
                        self.words(from, here, &mut parts);
                        self.quoted(&mut parts);
                        from = self.at;
                    } else if self.takes('\'') {
                        // The first of the two is the one that stays.
                        self.words(from, here + 1, &mut parts);
                        from = self.at;
                    }
                    continue;
                }
                Some('{') => {
                    self.words(from, here, &mut parts);
                    self.value(amount)?
                }
                Some('#') if let Some(name) = amount => {
                    self.words(from, here, &mut parts);
                    Part::Number(name)
                }
                Some(_) => continue,
            };
            parts.push(part);
            from = self.at;
        }
    }

    fn words(&self, from: usize, to: usize, parts: &mut Vec<Part<'a>>) {
        if let Some(words) = self.source.get(from..to).filter(|words| !words.is_empty()) {
            parts.push(Part::Words(words));
        }
    }

    /// Everything up to the closing apostrophe as itself; two in a row are one.
    fn quoted(&mut self, parts: &mut Vec<Part<'a>>) {
        let mut from = self.at;
        loop {
            let here = self.at;
            match self.next() {
                Some('\'') if self.takes('\'') => {
                    self.words(from, here + 1, parts);
                    from = self.at;
                }
                None | Some('\'') => return self.words(from, here, parts),
                Some(_) => {}
            }
        }
    }

    /// What stands between braces, after the opening one.
    fn value(&mut self, amount: Option<&'a str>) -> Result<Part<'a>, SyntaxError> {
        let name = self.word()?;
        if self.closes_or_goes_on(name)? {
            return Ok(Part::Value(name));
        }
        let by = match self.word()? {
            "number" if self.closes_or_goes_on(name)? => return Ok(Part::Number(name)),
            "plural" => By::Amount,
            "selectordinal" => By::Rank,
            "select" => By::Word,
            other => return Err(SyntaxError(format!("`{name}` has the unknown form `{other}`"))),
        };
        if self.closes_or_goes_on(name)? {
            return Err(SyntaxError(format!("the choice by `{name}` has no cases")));
        }
        let amount = if by == By::Word { amount } else { Some(name) };
        let mut cases: Vec<(&'a str, Vec<Part<'a>>)> = Vec::new();
        while !self.takes('}') {
            let case = self.word()?;
            let is_known = by == By::Word || is_form(case);
            if !is_known || cases.iter().any(|(has, _)| *has == case) {
                return Err(SyntaxError(format!("`{name}` has no place for a case `{case}`")));
            }
            if !self.takes('{') {
                return Err(SyntaxError(format!("the case `{case}` of `{name}` has no braces")));
            }
            cases.push((case, self.parts(amount, true)?));
            self.space();
        }
        if !cases.iter().any(|(case, _)| *case == "other") {
            return Err(SyntaxError(format!("the choice by `{name}` has no `other`")));
        }
        Ok(Part::Choice { name, by, cases })
    }

    /// Whether the braces close here; `false` after a comma.
    fn closes_or_goes_on(&mut self, name: &str) -> Result<bool, SyntaxError> {
        match self.next() {
            Some('}') => Ok(true),
            Some(',') => Ok(false),
            _ => Err(SyntaxError(format!("`{name}` is not closed"))),
        }
    }

    /// The next word, without the space around it.
    fn word(&mut self) -> Result<&'a str, SyntaxError> {
        self.space();
        let rest = self.rest();
        let ends = |next: char| !(next.is_alphanumeric() || matches!(next, '_' | '-' | '='));
        let word = rest.split(ends).next().unwrap_or_default();
        self.at += word.len();
        self.space();
        if word.is_empty() {
            return Err(SyntaxError("a name is missing after a `{` or a comma".to_owned()));
        }
        Ok(word)
    }

    fn space(&mut self) {
        let rest = self.rest();
        self.at += rest.len() - rest.trim_start().len();
    }
}

/// Whether `case` can stand in a choice by amount or rank.
fn is_form(case: &str) -> bool {
    match case.strip_prefix('=') {
        Some(digits) => digits.parse::<i64>().is_ok(),
        None => matches!(case, "zero" | "one" | "two" | "few" | "many" | "other"),
    }
}
