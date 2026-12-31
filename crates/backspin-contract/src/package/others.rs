//! Which other add-ons one cannot work without, which it goes well with, and what it lacks of them.
//!
//! **Versions** go by their numbers as `semver` has it: from 1.2 on takes 1.2 and every later 1.x,
//! and no 2.0, which may have dropped what the other one uses. Below 1.0 the second number counts
//! like that.

use semver::{Version, VersionReq};
use serde::{Deserialize, Serialize};

use super::is_id;

/// Another add-on, as the one that builds on it says it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Other {
    pub addon: String,
    /// What it is called, for whoever does not have it; `pack` puts it in.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// The first version that does, `1.2`.
    pub from: String,
    /// What for, as it goes on after "it needs League of Legends": `to show your notes there`.
    pub why: String,
}

/// Whether a version is one an add-on was made for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
    Yes,
    /// A later one is needed.
    Old,
    /// It is of a later generation, which may have dropped what is needed.
    New,
}

impl Other {
    /// Its name, or its id where nobody put that in.
    pub fn name(&self) -> &str {
        if self.name.is_empty() { &self.addon } else { &self.name }
    }

    /// Whether `version` of it does, which may be a short one too. One nobody can read is older than
    /// every other.
    pub fn fits(&self, version: &str) -> Fit {
        let version = Version::parse(version).ok().or_else(|| least(version));
        let (Some(version), Some(least)) = (version, least(&self.from)) else { return Fit::Old };
        if version < least {
            return Fit::Old;
        }
        let takes = VersionReq::parse(&format!("^{least}")).is_ok_and(|own| own.matches(&version));
        if takes { Fit::Yes } else { Fit::New }
    }

    /// What is wrong with it, a sentence for each; `call` is the line of code that says it.
    pub(super) fn problems(&self, call: &str) -> Vec<String> {
        let Self { addon, from, why, .. } = self;
        let mut problems = Vec::new();
        if !is_id(addon) {
            problems.push(format!("`{addon}` of app.{call} is no id of an add-on"));
        }
        if least(from).is_none() {
            problems.push(format!(
                "`{from}` is no version: write app.{call}(\"{addon}\", \"1.2\", ..) for 1.2 and \
                 every later 1.x"
            ));
        }
        if why.trim().is_empty() {
            problems.push(format!(
                "the user is not told why; write it into the last \"\" of \
                 app.{call}(\"{addon}\", \"{from}\", \"to ..\")"
            ));
        }
        problems
    }
}

/// The version that `1.2` stands for: one to three numbers and nothing else.
fn least(from: &str) -> Option<Version> {
    let numbers: Option<Vec<u64>> = from.split('.').map(|own| own.parse().ok()).collect();
    let numbers = numbers.filter(|own| own.len() <= 3 && !from.contains('+'))?;
    let number = |at: usize| numbers.get(at).copied().unwrap_or_default();
    Some(Version::new(number(0), number(1), number(2)))
}

/// Why an add-on that is on rests: what it needs, or what one of those needs, is not there.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rests {
    /// The one that lacks something: the add-on itself, or the last one in a chain of those it
    /// needs. That is what the user can do something about.
    pub addon: String,
    /// What that one is called.
    pub name: String,
    pub lack: Lack,
}

/// What an add-on lacks.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Lack {
    /// It is not on this PC, or cannot be used here.
    Missing(Other),
    Off(Other),
    /// It is there in this version, and a later one is needed.
    Old(Other, String),
    /// It is there in this version, and what needs it was made for an earlier generation.
    New(Other, String),
    /// It needs, by however many others, the one that needs it: neither can come first.
    Circle(Other),
    /// Nobody who works provides this interface.
    Unprovided {
        interface: String,
        /// Those who are here and would.
        by: Vec<String>,
    },
    /// Something this version does not know yet.
    #[default]
    #[serde(other)]
    Newer,
}

impl Lack {
    /// The other add-on it is about; none for an interface.
    pub fn other(&self) -> Option<&Other> {
        match self {
            Self::Missing(own)
            | Self::Off(own)
            | Self::Old(own, _)
            | Self::New(own, _)
            | Self::Circle(own) => Some(own),
            Self::Unprovided { .. } | Self::Newer => None,
        }
    }

    /// The add-on that has to be switched on, where that is all it takes.
    pub fn mended_by(&self) -> Option<&str> {
        match self {
            Self::Off(other) => Some(&other.addon),
            Self::Unprovided { by, .. } => by.first().map(String::as_str),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn from(from: &str) -> Other {
        let (addon, why) = ("league-of-legends".to_owned(), "to show your notes".to_owned());
        Other { addon, from: from.to_owned(), why, ..Other::default() }
    }

    #[test]
    fn a_version_does_until_the_next_generation() {
        let cases = [
            ("1.2", "1.2.0", Fit::Yes),
            ("1.2", "1.9.3", Fit::Yes),
            ("1.2", "1.1.9", Fit::Old),
            ("1.2", "1.2.0-beta.1", Fit::Old),
            ("1.2", "2.0.0", Fit::New),
            ("1", "1.0.0", Fit::Yes),
            ("1.2", "1.3", Fit::Yes),
            ("0.3.1", "0.3.4", Fit::Yes),
            ("0.3.1", "0.4.0", Fit::New),
            ("1.2", "yesterday", Fit::Old),
        ];
        for (least, version, expected) in cases {
            assert_eq!(from(least).fits(version), expected, "{version} for {least}");
        }
    }

    #[test]
    fn a_need_nobody_can_check_or_understand_is_refused() {
        assert_eq!(from("1.2").problems("needs"), Vec::<String>::new());
        for version in ["", "1.", "1.2.3.4", "^1", "+1", "1.2-beta", "latest"] {
            let said = from(version).problems("needs");
            assert!(said.len() == 1 && said[0].contains("is no version"), "{version}: {said:?}");
        }
        let said = Other { addon: "League".to_owned(), why: " ".to_owned(), ..from("1") };
        let said = said.problems("goes_with");
        assert!(said.len() == 2 && said[0].contains("no id"), "{said:?}");
        assert!(said[1].contains("app.goes_with(\"League\", \"1\", \"to ..\")"), "{said:?}");
    }
}
