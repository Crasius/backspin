//! Words kept beyond the moment they are said: the last problem of an upload, the reason a file
//! was skipped. They are kept as the message and its values, so each time they are said they are
//! in the language in use, and a log writes the same ones in English.
//!
//! Words from outside (a server's own text, a name) have no other language and stay as they came.
//! A file holds the words as they were said when it was written.

use serde::{Deserialize, Serialize};

use crate::catalog::Text;
use crate::language::{LANGUAGES, Language, language};
use crate::message::Value;

/// A message with its values, or words from outside ([`crate::kept!`], module doc).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub struct Kept(Form);

#[derive(Clone, Debug, PartialEq, Eq)]
enum Form {
    AsItCame(String),
    Message(Text, Vec<(&'static str, Value<'static>)>),
    /// With a capital first and a full stop last.
    Sentence(Box<Kept>),
}

impl Kept {
    #[doc(hidden)]
    pub fn new(message: Text, values: &[(&'static str, Value<'_>)]) -> Self {
        let owned = |(name, value): &(&'static str, Value<'_>)| (*name, value.clone().into_owned());
        Self(Form::Message(message, values.iter().map(owned).collect()))
    }

    /// The words in the language in use.
    pub fn said(&self) -> String {
        self.said_in(language())
    }

    /// The words in English whatever the language in use: for a log.
    pub fn source(&self) -> String {
        let [source, ..] = &LANGUAGES;
        self.said_in(source)
    }

    /// The same words as a sentence of their own: a capital first, a full stop last.
    #[must_use]
    pub fn sentence(self) -> Self {
        Self(Form::Sentence(Box::new(self)))
    }

    pub(crate) fn said_in(&self, language: &'static Language) -> String {
        match &self.0 {
            Form::AsItCame(words) => words.clone(),
            Form::Message(message, values) => message.said_in(language, values),
            Form::Sentence(words) => {
                let words = words.said_in(language);
                let mut chars = words.chars();
                let first = chars.next().into_iter().flat_map(char::to_uppercase);
                let mut sentence: String = first.chain(chars).collect();
                if !sentence.is_empty() && !sentence.ends_with(['.', '!', '?']) {
                    sentence.push('.');
                }
                sentence
            }
        }
    }
}

impl From<Text> for Kept {
    fn from(message: Text) -> Self {
        Self(Form::Message(message, Vec::new()))
    }
}

impl From<String> for Kept {
    fn from(words: String) -> Self {
        Self(Form::AsItCame(words))
    }
}

impl From<Kept> for String {
    fn from(words: Kept) -> Self {
        words.said()
    }
}

impl From<&str> for Kept {
    fn from(words: &str) -> Self {
        Self(Form::AsItCame(words.to_owned()))
    }
}
