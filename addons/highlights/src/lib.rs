//! Joins the best moments of an evening or a match into one video.

use backspin::prelude::*;
use kit_matches::MatchEnded;

#[derive(Default)]
struct Highlights;

#[derive(Settings)]
struct Prefs {
    after_match: bool,
    after_game: bool,
    #[setting(range = 1..=20, default = 3)]
    fewest: usize,
    #[setting(range = 15..=300, step = 15, default = 60, unit = "s")]
    longest: u32,
    #[setting(range = 1..=15, default = 3, unit = "s")]
    before: u32,
    #[setting(range = 1..=15, default = 2, unit = "s")]
    after: u32,
    #[setting(default = true)]
    with_title: bool,
}

/// How long the title stands.
const TITLE: Span = millis(2_500);

impl Addon for Highlights {
    fn setup(app: &mut Setup<Self>) {
        app.settings::<Prefs>();
        app.group_menu(t!("make"), Self::make).icon(Icon::FILM_STRIP).needs_video();
        app.clip_menu(t!("make"), Self::make).icon(Icon::FILM_STRIP).needs_video();
        app.on(Self::match_ended);
        app.on(Self::game_ended);
        app.works_in_background();
        app.may(Permission::MakeClips, t!("may.make_clips"));
    }
}

impl Highlights {
    async fn match_ended(&self, MatchEnded { game, of, .. }: MatchEnded) -> Result {
        match settings::<Prefs>().after_match {
            true => self.make_if_worth_it(kit_matches::clips_of(&game, &of)).await,
            false => Ok(()),
        }
    }

    async fn game_ended(&self, GameEnded(run): GameEnded) -> Result {
        match settings::<Prefs>().after_game {
            true => {
                // The game may run again by now, and that evening is not over.
                let clips = clips::find().game(run.game).since(run.started).until(run.ended).all();
                self.make_if_worth_it(clips).await
            }
            false => Ok(()),
        }
    }

    async fn make_if_worth_it(&self, clips: Vec<Clip>) -> Result {
        let prefs = settings::<Prefs>();
        let kills: usize = prefs.stretches(&clips).iter().map(|own| own.count).sum();
        if kills < prefs.fewest {
            return Ok(());
        }
        self.make(clips).await
    }

    /// From one clip of a match it makes the video of the whole match.
    async fn make(&self, clips: Vec<Clip>) -> Result {
        let clips = kit_matches::with_its_match(clips);
        let prefs = settings::<Prefs>();
        let all = prefs.stretches(&clips);
        let parts = kit_moments::best_within(&all, secs(prefs.longest.into()));
        let best = kit_moments::best(&parts).context(t!("nothing"))?;
        let clip = clips::get(best.clip).context(t!("gone"))?;

        let job = jobs::start(t!("making"));
        let about = match kit_matches::match_of_all(&clips) {
            Some(of) => kit_matches::told(of),
            None => clip.created.day().name(),
        };
        let mut video = media::compose(t!("video_title", day = &about)).game(&clip.game);
        if prefs.with_title {
            let kills = parts.iter().map(|part| part.count).sum();
            media::draw("title", (1920, 1080), title_picture(&clip, best.at, &about, kills))
                .await?;
            video = video.cover(media::kept("title"), TITLE);
        }
        for part in &parts {
            video = video.part(part.clip, part.from, part.to);
        }
        let made = video.fade_out(millis(800)).progress(&job).make().await?;
        app::tell_and_open(t!("ready"), Target::Clip { clip: made, at: None });
        Ok(())
    }
}

impl Prefs {
    fn stretches(&self, clips: &[Clip]) -> Vec<kit_moments::Stretch> {
        kit_moments::stretches(clips, secs(self.before.into()), secs(self.after.into()))
    }
}

/// The best moment as a still, and over it what this is.
fn title_picture(clip: &Clip, at: Span, about: &str, moments: usize) -> View {
    let words = column((
        display(t!("title")),
        heading(&clip.game_name),
        text(t!("moments", day = about, count = moments)).muted(),
    ));
    stack((picture(clip.picture_at(at)), card(words))).align(Align::Center)
}

backspin::export!(Highlights);

#[cfg(test)]
mod tests {
    use backspin::test::{TestApp, clip};
    use kit_matches::sample::in_match;
    use kit_matches::{Kda, Match, Outcome, Thing};

    use super::*;

    /// A clip that begins `start` minutes from now, with a kill at each of these seconds.
    fn kills(start: i64, at: &[i64]) -> Clip {
        let kill = |&at| Moment { kind: "kill".into(), at: secs(at), ..Moment::default() };
        let created = Time(1_700_000_000_000) + mins(start);
        Clip { created, moments: at.iter().map(kill).collect(), ..clip("cs2") }
    }

    #[test]
    fn the_best_moments_play_in_order_behind_a_title() {
        let mut app = TestApp::<Highlights>::new();
        let prefs = Prefs { longest: 15, ..Prefs::default() };
        app.settings(&prefs);
        let triple = app.clip(kills(9, &[10, 12, 14]));
        let single = app.clip(kills(5, &[10]));
        let double = app.clip(kills(1, &[10, 11]));

        app.pick("Make a highlights video", [triple, single, double]);

        assert_eq!(app.failed(), [""; 0]);
        let video = app.videos()[0].clone();
        assert_eq!(video.title, "Highlights, Tuesday, 14 November");
        assert_eq!(video.game, "cs2");
        assert!(video.cover.is_some());
        // 9 s of the triple kill and 6 s of the double kill are 15 s: the single one is out.
        let parts: Vec<_> =
            video.parts.iter().map(|part| (part.clip, part.from, part.to)).collect();
        assert_eq!(parts, [(double, secs(7), secs(13)), (triple, secs(7), secs(16))]);
    }

    #[test]
    fn clips_in_which_nothing_happens_make_no_video() {
        let mut app = TestApp::<Highlights>::new();
        let quiet = app.clip(clip("cs2"));
        app.pick("Make a highlights video", [quiet]);
        assert_eq!(app.failed(), ["Nothing happens in these clips"]);
        assert_eq!(app.videos().len(), 0);
    }

    #[test]
    fn it_makes_one_by_itself_only_when_asked_and_when_it_is_worth_it() {
        // Switched on, kills since the game started, kills before that.
        let evenings = [(false, 3, 0), (true, 2, 9), (true, 3, 0)];
        let made = evenings.map(|(after_game, kills_now, kills_before)| {
            let mut app = TestApp::<Highlights>::new();
            app.settings(&Prefs { after_game, ..Prefs::default() });
            app.clip(kills(-60, &vec![9; kills_before]));
            app.game_starts("cs2");
            app.clip(kills(5, &vec![9; kills_now]));
            app.now(Time(1_700_000_000_000) + mins(30));
            app.game_ends("cs2");
            app.videos().len()
        });
        assert_eq!(made, [0, 0, 1]);
    }

    #[test]
    fn a_game_started_again_keeps_its_clips_out_of_the_video_of_the_first_run() {
        let mut app = TestApp::<Highlights>::new();
        app.settings(&Prefs { after_game: true, ..Prefs::default() });
        app.game_starts("cs2");
        let first = app.clip(kills(5, &[9, 10, 11]));
        app.now(Time(1_700_000_000_000) + mins(10));
        app.game_closes("cs2");
        app.game_starts("cs2");
        app.clip(kills(15, &[9, 10, 11]));
        app.now(Time(1_700_000_000_000) + mins(20));
        app.game_ends("cs2");

        assert_eq!(app.failed(), [""; 0]);
        let clips: Vec<_> = app.videos()[0].parts.iter().map(|part| part.clip).collect();
        assert_eq!(clips, [first]);
    }

    #[test]
    fn a_match_that_ends_gets_a_video_of_its_own_clips() {
        let mut app = TestApp::<Highlights>::new();
        app.settings(&Prefs { after_match: true, ..Prefs::default() });
        let of = |id: &str| Match {
            id: id.into(),
            who: Thing::new("champion-Ahri", "Ahri"),
            started: Time(1_700_000_000_000),
            ended: Time(1_700_000_000_000) + mins(30),
            kda: Kda::new(12, 3, 9),
            outcome: Outcome::Won,
            ..Match::default()
        };
        app.clip(in_match(kills(1, &[9, 10, 11, 12]), &of("before")));
        let own = app.clip(in_match(kills(5, &[9, 10]), &of("now")));
        let last = app.clip(in_match(kills(9, &[9]), &of("now")));

        app.event(&MatchEnded { game: "cs2".into(), run: None, of: of("now") });
        app.pick("Make a highlights video", [own]);

        for video in app.videos() {
            assert_eq!(video.title, "Highlights, Ahri 12/3/9 · Victory");
            assert_eq!(video.parts.iter().map(|part| part.clip).collect::<Vec<_>>(), [own, last]);
        }
        assert_eq!(app.videos().len(), 2);
    }
}
