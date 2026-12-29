//! The examples of `README.md`.

use backspin::prelude::*;

#[derive(Default)]
pub struct ClipGoal {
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

impl Addon for ClipGoal {
    fn setup(app: &mut Setup<Self>) {
        app.page("week", "Clip goal", Self::page).icon(Icon::TARGET);
    }
}

impl ClipGoal {
    fn page(&self) -> View {
        let week = clips::find().since(app::now() - hours(24 * 7)).all();
        let goal = self.goal.get().clips;
        column((
            title(format!("{} of {goal} clips this week", week.len())),
            progress(week.len() as f32 / f32::from(goal)),
            button("One more").on_click(Self::one_more),
            clip_grid(week.iter().map(|clip| clip.id)),
        ))
    }

    fn one_more(&self) {
        self.goal.update(|goal| goal.clips += 1);
    }
}

backspin::export!(ClipGoal);

mod asks {
    use backspin::prelude::*;

    #[derive(Default)]
    struct Discord;

    impl Addon for Discord {
        fn setup(app: &mut Setup<Self>) {
            app.may_reach("discord.com", "to send the clip");
            app.may(Permission::SendClips, "when you pick Send to Discord");
        }
    }
}
