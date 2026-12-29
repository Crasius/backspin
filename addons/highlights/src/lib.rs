//! Joins the best moments of an evening or a match into one video.

use backspin::prelude::*;

#[derive(Default)]
struct Highlights;

#[derive(Settings)]
struct Prefs {
    /// Make one when the game closes
    /// From everything you clipped since the game started.
    by_itself: bool,
    /// Fewest kills
    /// With fewer you get no video by itself. From a menu you can always make one.
    #[setting(range = 1..=20, default = 3, needs = "by_itself")]
    fewest: usize,
    /// Longest video
    /// The best moments go in first.
    #[setting(range = 15..=300, step = 15, default = 60, unit = "s")]
    longest: u32,
    /// Before each moment
    #[setting(range = 1..=15, default = 3, unit = "s")]
    before: u32,
    /// After each moment
    #[setting(range = 1..=15, default = 2, unit = "s")]
    after: u32,
    /// Start with a title
    #[setting(default = true)]
    with_title: bool,
}

/// How long the title stands.
const TITLE: Span = millis(2_500);

impl Addon for Highlights {
    fn setup(app: &mut Setup<Self>) {
        app.settings::<Prefs>();
        app.group_menu("Make a highlights video", Self::make).icon(Icon::FILM_STRIP).needs_video();
        app.clip_menu("Make a highlights video", Self::make).icon(Icon::FILM_STRIP).needs_video();
        app.on(Self::game_ended);
        app.works_in_background();
        app.may(Permission::MakeClips, "to put the finished video into your library");
    }
}

impl Highlights {
    async fn game_ended(&self, GameEnded(run): GameEnded) -> Result {
        let prefs = settings::<Prefs>();
        if !prefs.by_itself {
            return Ok(());
        }
        let clips = clips::find().game(run.game).since(run.started).all();
        let kills: usize = prefs.stretches(&clips).iter().map(|own| own.count).sum();
        if kills < prefs.fewest {
            return Ok(());
        }
        self.make(clips).await
    }

    async fn make(&self, clips: Vec<Clip>) -> Result {
        let prefs = settings::<Prefs>();
        let all = prefs.stretches(&clips);
        let parts = kit_moments::best_within(&all, secs(prefs.longest.into()));
        let best = kit_moments::best(&parts).context("Nothing happens in these clips")?;
        let clip = clips::get(best.clip).context("The clip is gone")?;

        let job = jobs::start("Making your highlights");
        let day = clip.created.day().name();
        let mut video = media::compose(format!("Highlights, {day}")).game(&clip.game);
        if prefs.with_title {
            let kills = parts.iter().map(|part| part.count).sum();
            media::draw("title", (1920, 1080), title_picture(&clip, best.at, &day, kills)).await?;
            video = video.cover(media::kept("title"), TITLE);
        }
        for part in &parts {
            video = video.part(part.clip, part.from, part.to);
        }
        let made = video.fade_out(millis(800)).progress(&job).make().await?;
        app::tell_and_open("Your highlights are ready", Target::Clip { clip: made, at: None });
        Ok(())
    }
}

impl Prefs {
    fn stretches(&self, clips: &[Clip]) -> Vec<kit_moments::Stretch> {
        kit_moments::stretches(clips, secs(self.before.into()), secs(self.after.into()))
    }
}

/// The best moment as a still, and over it what this is.
fn title_picture(clip: &Clip, at: Span, day: &str, moments: usize) -> View {
    let words = column((
        display("Highlights"),
        heading(&clip.game_name),
        text(format!("{day} · {moments} moments")).muted(),
    ));
    stack((picture(clip.picture_at(at)), card(words))).align(Align::Center)
}

backspin::export!(Highlights);

#[cfg(test)]
mod tests {
    use backspin::test::{TestApp, clip};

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
        let made = evenings.map(|(by_itself, kills_now, kills_before)| {
            let mut app = TestApp::<Highlights>::new();
            app.settings(&Prefs { by_itself, ..Prefs::default() });
            app.clip(kills(-60, &vec![9; kills_before]));
            app.game_starts("cs2");
            app.clip(kills(5, &vec![9; kills_now]));
            app.game_ends("cs2");
            app.videos().len()
        });
        assert_eq!(made, [0, 0, 1]);
    }
}
