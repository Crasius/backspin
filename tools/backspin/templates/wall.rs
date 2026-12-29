//! My addon: the clips of a game by the day they were made.

use backspin::prelude::*;

/// The game's id, as it stands in its clips.
const GAME: &str = "cs2";

#[derive(Default)]
pub struct MyAddon;

impl Addon for MyAddon {
    /// What it adds to Backspin. Nothing runs here; it is asked once, when the package is made.
    fn setup(app: &mut Setup<Self>) {
        app.wall(GAME, "By day", Self::day, Self::heading).icon(Icon::STACK);
    }
}

impl MyAddon {
    /// Where a clip belongs. Clips with the same answer stand together; `None` leaves one out.
    fn day(&self, clip: &Clip) -> Option<Day> {
        Some(clip.created.day())
    }

    /// What stands over the clips of one day, the newest first.
    fn heading(&self, clips: &[&Clip]) -> Heading {
        let moments: usize = clips.iter().map(|clip| clip.moments.len()).sum();
        Heading::new(clips[0].created.day().name())
            .line(format!("{} clips with {moments} moments", clips.len()))
    }
}

backspin::export!(MyAddon);

#[cfg(test)]
mod tests {
    use backspin::test::{TestApp, clip};

    use super::*;

    #[test]
    fn clips_of_one_day_stand_together() {
        let mut app = TestApp::<MyAddon>::new();
        let noon = Time(1_790_000_000_000);
        app.clip(Clip { created: noon, ..clip(GAME) });
        app.clip(Clip { created: noon + mins(5), ..clip(GAME) });
        app.clip(Clip { created: noon - hours(48), ..clip(GAME) });

        let days = app.wall(GAME);

        let sizes: Vec<_> = days.iter().map(|day| day.clips.len()).collect();
        assert_eq!(sizes, [2, 1]);
        assert_eq!(days[0].heading.line, "2 clips with 0 moments");
    }
}
