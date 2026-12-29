//! My addon: marks clips you have watched.

use backspin::prelude::*;

#[derive(Default)]
pub struct MyAddon;

/// What it knows about a clip. A fact moves with the clip, to another folder and to another PC.
#[fact]
struct Watched {
    at: Time,
}

impl Addon for MyAddon {
    /// What it adds to Backspin. Nothing runs here; it is asked once, when the package is made.
    fn setup(app: &mut Setup<Self>) {
        app.clip_menu("Mark as watched", Self::watched).icon(Icon::EYE);
        app.card(Self::card);
    }
}

impl MyAddon {
    /// Takes one `Clip`, so the entry is there for one clip; a `Vec<Clip>` would take a selection.
    fn watched(&self, clip: Clip) {
        clip.set_fact(&Watched { at: app::now() });
        app::tell("Watched");
    }

    /// A small badge on the clip's card. It is drawn again by itself when the fact changes.
    fn card(&self, clip: &Clip) -> Option<CardFace> {
        let watched = clip.fact::<Watched>()?;
        Some(CardFace::new().badge(badge(Icon::EYE).hint(format!("Watched {}", watched.at.when()))))
    }
}

backspin::export!(MyAddon);

#[cfg(test)]
mod tests {
    use backspin::test::{TestApp, clip};

    use super::*;

    #[test]
    fn a_watched_clip_says_so_on_its_card() {
        let mut app = TestApp::<MyAddon>::new();
        let ace = app.clip(clip("cs2"));
        assert!(app.card(ace).is_none());

        app.pick("Mark as watched", [ace]);

        assert!(app.card(ace).unwrap().badges[0].hint.starts_with("Watched Today"));
    }
}
