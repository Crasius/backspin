//! My addon: shows a clip from a month ago, and one before that with every press.

use backspin::prelude::*;

#[derive(Default)]
pub struct MyAddon {
    /// When the clip it showed last was made. A `State` is there while the add-on works.
    shown: State<Option<Time>>,
}

impl Addon for MyAddon {
    /// What it adds to Backspin. Nothing runs here; it is asked once, when the package is made.
    fn setup(app: &mut Setup<Self>) {
        // It stands in the command search (Ctrl+K) too, and the user can change the key.
        app.command(t!("look_back"), Self::look_back).icon(Icon::CLOCK).key("Ctrl+Shift+L");
    }
}

impl MyAddon {
    /// Clips come newest first, so the first one before a time is the nearest to it.
    fn look_back(&self) {
        let before = self.shown.get().unwrap_or(app::now() - hours(24 * 30));
        let clips = clips::find().until(before - millis(1)).at_most(1).all();
        match clips.first() {
            Some(clip) => {
                self.shown.set(Some(clip.created));
                app::open_clip(clip.id);
            }
            None => app::tell(t!("none")),
        }
    }
}

backspin::export!(MyAddon);

#[cfg(test)]
mod tests {
    use backspin::test::{TestApp, clip};

    use super::*;

    #[test]
    fn each_press_goes_further_back() {
        let mut app = TestApp::<MyAddon>::new();
        let first = app.clip(clip("cs2"));
        app.passes(hours(24));
        let second = app.clip(clip("cs2"));
        app.passes(hours(24 * 31));
        app.clip(clip("cs2"));

        app.pick("Show an older clip", []);
        assert_eq!(app.opened_clip(), Some(second), "today's is too new");

        app.pick("Show an older clip", []);
        assert_eq!(app.opened_clip(), Some(first));
    }
}
