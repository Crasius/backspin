//! My addon: a page that counts your clips of the last seven days.

use backspin::prelude::*;

#[derive(Default)]
pub struct MyAddon {
    /// `Saved` is still there tomorrow. A view that reads it is drawn again when it changes.
    goal: Saved<Goal>,
}

#[data]
struct Goal {
    clips: u16,
}

impl Default for Goal {
    fn default() -> Self {
        Self { clips: 10 }
    }
}

impl Addon for MyAddon {
    /// What it adds to Backspin. Nothing runs here; it is asked once, when the package is made.
    fn setup(app: &mut Setup<Self>) {
        app.page("week", "My addon", Self::page).icon(Icon::TARGET);
    }
}

impl MyAddon {
    fn page(&self) -> View {
        let week = clips::find().since(app::now() - hours(24 * 7)).all();
        let goal = self.goal.get().clips;
        column((
            title(format!("{} of {goal} clips this week", week.len())),
            progress(week.len() as f32 / f32::from(goal)),
            row((
                button("One less").quiet().on_click(Self::one_less),
                button("One more").on_click(Self::one_more),
            )),
            clip_grid(week.iter().map(|clip| clip.id)),
        ))
    }

    fn one_more(&self) {
        self.goal.update(|goal| goal.clips += 1);
    }

    fn one_less(&self) {
        self.goal.update(|goal| goal.clips = goal.clips.saturating_sub(1).max(1));
    }
}

backspin::export!(MyAddon);

#[cfg(test)]
mod tests {
    use backspin::test::{TestApp, clip};

    use super::*;

    #[test]
    fn the_page_counts_this_weeks_clips_and_keeps_the_goal() {
        let mut app = TestApp::<MyAddon>::new();
        app.clip(clip("cs2"));
        app.clip(clip("valorant"));
        assert!(app.page("week").sees("2 of 10 clips this week"));
        // `backspin shot` makes a picture of it.
        app.page("week").shot("two clips");

        app.page("week").click("One more");

        assert!(app.started_again().page("week").sees("2 of 11 clips this week"));
    }
}
