//! The examples of `places.md`.

use backspin::prelude::*;

type MatchId = u64;

#[derive(Default)]
struct Matches;

impl Addon for Matches {
    fn setup(app: &mut Setup<Self>) {
        app.page("matches", "Matches", Self::matches).icon(Icon::TROPHY);
        app.clip_menu("Send to Discord", Self::send).needs_video();
        app.clip_menu("Send to Discord", Self::send).group(Topic::Share);
        app.opens("match");
        app.player_panel("Runs of this scenario", Self::panel);
        app.wall("kovaaks", "By scenario", Self::scenario, Self::heading);
    }
}

impl Matches {
    fn matches(&self) -> View {
        let own = Match { id: 1 };
        column((title("Matches"), region("match").about(&own.id)))
    }

    fn send(&self, clip: Clip) {
        app::open_clip(clip.id);
    }

    fn panel(&self, clip: &Clip) -> Option<View> {
        let scenario = clip.session("scenario")?;
        let runs = clips::find().game(&clip.game).all();
        let runs = runs.iter().filter(|own| own.session("scenario") == Some(scenario));
        Some(column((heading(scenario), clip_grid(runs.map(|own| own.id)))))
    }

    fn scenario(&self, clip: &Clip) -> Option<String> {
        clip.session("scenario").map(str::to_owned)
    }

    fn heading(&self, runs: &[&Clip]) -> Heading {
        let line = Drawing::new(96.0, 24.0).line(vec![[2.0, 21.0], [94.0, 3.0]], 2.0, Tone::Accent);
        Heading::new(runs[0].session("scenario").unwrap_or_default())
            .line(format!("{} runs", runs.len()))
            .drawing(line)
    }
}

struct Match {
    id: MatchId,
}

mod league {
    use backspin::prelude::*;

    use super::Match;

    #[derive(Default)]
    struct League;

    impl Addon for League {
        fn setup(app: &mut Setup<Self>) {
            // league-of-legends opens one ..
            app.opens("match");
        }
    }

    fn page(own: &Match) -> impl IntoView {
        // .. and says in its view what it is about
        region("match").about(&own.id)
    }
}

mod tips {
    use backspin::prelude::*;

    use super::MatchId;

    #[derive(Default)]
    struct Tips;

    impl Addon for Tips {
        fn setup(app: &mut Setup<Self>) {
            app.region("league-of-legends/match", Self::tips);
        }
    }

    impl Tips {
        fn tips(&self, id: MatchId) -> View {
            text(format!("Tips for match {id}")).into_view()
        }
    }
}

mod one_key {
    use backspin::prelude::*;

    #[derive(Default)]
    struct Sender;

    impl Addon for Sender {
        fn setup(app: &mut Setup<Self>) {
            app.clip_menu("Send", Self::send).action("send").key("Ctrl+Shift+D");
            app.command("Send the last clip", Self::send_last).action("send");
        }
    }

    impl Sender {
        fn send(&self, clip: Clip) {
            app::open_clip(clip.id);
        }

        fn send_last(&self) {
            if let Some(clip) = clips::find().all().first() {
                app::open_clip(clip.id);
            }
        }
    }
}
