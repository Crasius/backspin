//! What an add-on says it does and does not do: a line each on the Add-ons page.

use serde::{Deserialize, Serialize};

use crate::name_of;

/// What a rule is about. Backspin has its name in every language, so every add-on reads the same
/// way.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Matter {
    /// It connects to something outside this PC.
    #[default]
    Network,
    /// It reads clips and what the library knows about them.
    Clips,
    /// It deletes videos of clips from this PC.
    RemoveVideos,
    /// It keeps a key, a password or a sign-in.
    Credentials,
    /// It works while Backspin's window is closed.
    Background,
    /// It opens pages in the user's browser.
    Browser,
    /// It converts videos on the graphics card.
    GraphicsCard,
    /// Something a newer Backspin has a name for.
    #[serde(other)]
    Newer,
}

/// When and to what an add-on does it, in a sentence of its own.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    pub about: Matter,
    pub rule: String,
}

/// What is wrong with `rules`, a sentence for each.
pub(super) fn problems(rules: &[Rule]) -> Vec<String> {
    let mut problems = Vec::new();
    let mut told = std::collections::HashSet::new();
    for own in rules {
        let about = name_of(&own.about);
        if own.rule.trim().is_empty() {
            problems.push(format!("the rule for `{about}` says nothing"));
        }
        if own.about != Matter::Newer && !told.insert(own.about) {
            problems.push(format!("there are two rules for `{about}`: make one of them"));
        }
    }
    problems
}
