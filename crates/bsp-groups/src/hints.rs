//! What an author probably meant with a group that only looks like one of Backspin's.

use backspin_contract::group::{Group, Known};

use crate::word;

/// A sentence for each step of `group` that reads as a group of Backspin's or is called almost as
/// one, and is not in it.
pub fn hints(group: &Group) -> Vec<String> {
    let skipped = usize::from(group.known().is_some());
    let hint = |(key, said): (&str, &str)| {
        let near = Known::ALL.into_iter().find(|known| is_one_off(known.key(), key));
        if let Some(near) = near {
            let near = near.key();
            return Some(format!(
                "the group `{key}` is one letter beside `{near}`, which every add-on can be in: \
                 `group::{}`",
                near.to_uppercase()
            ));
        }
        let known = Known::ALL
            .into_iter()
            .find(|known| word(*known).get().to_lowercase() == said.to_lowercase())?;
        Some(format!(
            "the group `{key}` reads \"{said}\" as one of Backspin's does and is another one: to \
             be in that, write `group::{}`",
            known.key().to_uppercase()
        ))
    };
    let brought = group.0.iter().skip(skipped);
    brought.filter_map(|step| hint((&step.key, &step.word))).collect()
}

/// Whether one letter more, less or another one makes `one` of `other`.
fn is_one_off(one: &str, other: &str) -> bool {
    let (one, other) = (one.as_bytes(), other.as_bytes());
    let (short, long) = if one.len() <= other.len() { (one, other) } else { (other, one) };
    let same = short.iter().zip(long).take_while(|(a, b)| a == b).count();
    match long.len() - short.len() {
        0 => same < short.len() && short[same + 1..] == long[same + 1..],
        1 => short[same..] == long[same + 1..],
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use backspin_contract::group::Step;

    use super::*;

    fn hint(key: &str, word: &str) -> usize {
        let step = Step { key: key.to_owned(), word: word.to_owned(), ..Step::default() };
        hints(&Group(vec![step])).len()
    }

    #[test]
    fn a_group_that_is_almost_backspins_is_pointed_out() {
        assert_eq!(hint("upload", "Mine"), 1, "a letter less");
        assert_eq!(hint("uploads2", "Mine"), 1, "a letter more");
        assert_eq!(hint("ezport", "Mine"), 1, "another letter");
        assert_eq!(hint("mine", "uploads"), 1, "the same word");
        assert_eq!(hint("uploads", ""), 0, "it is Backspin's");
        assert_eq!(hint("friends", "Friends"), 0);
    }

    #[test]
    fn a_group_below_one_of_backspins_is_looked_at_too() {
        let step = |key: &str, word: &str| Step {
            key: key.to_owned(),
            word: word.to_owned(),
            ..Step::default()
        };
        let below = Group(vec![step("uploads", ""), step("shared", "Share")]);
        let said = hints(&below);
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].contains("group::SHARE"), "{said:?}");
    }
}
