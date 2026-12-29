//! Components made of the building blocks alone: `kit::knob(..)`, `kit::rating(..)`, `kit::foldout(..)`.
//!
//! Nothing here can do more than your own code can: read a file as an example, copy it, change it.
//!
//! # A new one
//!
//! One file with the function, its words for authors and its [`Example`]s, and one line in [`ALL`].
//! From that come its place in the gallery (`backspin preview`), its pictures in every state and
//! width, its line in the reference, and the tests that a screen reader can name it and the
//! keyboard can use it.

mod foldout;
mod gallery;
mod knob;
mod rating;

pub use foldout::foldout;
pub use gallery::Gallery;
pub use knob::knob;
pub use rating::rating;

use super::{IntoView, View};

/// A component as the gallery shows it, with what it is there for.
pub struct Example {
    /// What this one shows: `with a hint`, `cannot be used`.
    pub name: &'static str,
    pub view: View,
}

fn example(name: &'static str, view: impl IntoView) -> Example {
    Example { name, view: view.into_view() }
}

/// A component by its name, and how to make its examples.
pub type Shown = (&'static str, fn() -> Vec<Example>);

/// Every component, in the order the gallery shows them.
pub const ALL: &[Shown] =
    &[("foldout", foldout::examples), ("knob", knob::examples), ("rating", rating::examples)];

#[cfg(test)]
mod tests {
    use std::path::Path;

    use backspin_contract::view::{Behaviour, Kind, On};

    use super::{ALL, Gallery};
    use crate::test::TestApp;

    #[test]
    fn every_file_of_the_kit_is_in_the_gallery() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/view/kit");
        let files = std::fs::read_dir(folder).expect("the kit is there");
        let names = files.map(|own| own.expect("it is read").path());
        let names = names.filter_map(|own| Some(own.file_stem()?.to_str()?.to_owned()));
        for name in names.filter(|own| own != "mod" && own != "gallery") {
            assert!(ALL.iter().any(|own| own.0 == name), "`{name}` is missing in `ALL`");
        }
    }

    /// Whatever a hand can do something with has words for a screen reader and is reached with the
    /// keyboard: the app gives both to a click, a behaviour and its own controls, and to nothing
    /// else.
    #[test]
    fn what_can_be_used_can_be_named_and_reached() {
        for (name, _) in ALL {
            let mut app = TestApp::<Gallery>::new();
            let page = app.page(name);
            page.tree().each(&mut |node| {
                let does = node.look.does.as_deref();
                let is_group = matches!(does, Some(Behaviour::Walk { .. }));
                let is_used = does.is_some() || !node.look.hands.is_empty() || !node.on.is_empty();
                if !is_used || is_group {
                    return;
                }
                let is_named =
                    !node.look.said().is_empty() || node.words().iter().any(|own| !own.is_empty());
                assert!(is_named, "{name}: {} has no words for a screen reader", node.source);
                let is_reached = does.is_some()
                    || node.action(On::Click).is_some()
                    || !matches!(
                        node.kind,
                        Kind::Row | Kind::Column | Kind::Stack | Kind::Grid { .. }
                    );
                assert!(is_reached, "{name}: {} answers a hand and no key", node.source);
            });
        }
    }
}
