//! Marks the best clip of each day, and turns the best play of a day or a match into a video with a
//! title.

use backspin::prelude::*;
use kit_matches::MatchEnded;
use kit_moments::Stretch;

#[derive(Default)]
struct BestOfDay;

#[derive(Settings)]
struct Prefs {
    /// Mark the best clip of each day
    /// With a small trophy on its picture.
    #[setting(default = true)]
    marks: bool,
    /// Make a play of the game after every match
    /// In games that tell when a match ends.
    after_match: bool,
    /// Title
    /// For a day. The best of a match is always the play of the game.
    #[setting(default = "Play of the day", group = "The video")]
    title: String,
    /// Title length
    #[setting(range = 1..=8, default = 3, unit = "s", group = "The video")]
    title_length: u32,
    /// Before the play
    #[setting(range = 1..=20, default = 4, unit = "s", group = "The video")]
    before: u32,
    /// After the play
    #[setting(range = 1..=20, default = 4, unit = "s", group = "The video")]
    after: u32,
    /// Keep my voice
    /// Without it the video has the sound of the game alone.
    #[setting(default = true, group = "The video")]
    with_voice: bool,
}

/// Who plays past midnight is still in the same evening: a day turns at five.
fn evening(time: Time) -> Day {
    (time - hours(5)).day()
}

impl Addon for BestOfDay {
    fn setup(app: &mut Setup<Self>) {
        app.settings::<Prefs>();
        app.card(Self::trophy);
        app.group_menu("Make a video of the best play", Self::make)
            .icon(Icon::TROPHY)
            .needs_video();
        app.command("Make the play of today", Self::make_today).icon(Icon::TROPHY);
        app.on(Self::match_ended);
        app.works_in_background();
        app.may(Permission::MakeClips, "to put the finished video into your library");
    }
}

impl BestOfDay {
    fn trophy(&self, clip: &Clip) -> Option<CardFace> {
        if !settings::<Prefs>().marks {
            return None;
        }
        let day = clips_of(evening(clip.created), clip.created);
        let all = settings::<Prefs>().stretches(&day);
        // The best of one is no news.
        let is_best = day.len() > 1 && kit_moments::best(&all)?.clip == clip.id;
        is_best.then(|| CardFace::badge(badge(Icon::TROPHY).hint("The best of this day")))
    }

    async fn make_today(&self) -> Result {
        self.make(clips_of(evening(app::now()), app::now())).await
    }

    async fn match_ended(&self, MatchEnded { game, of }: MatchEnded) -> Result {
        let prefs = settings::<Prefs>();
        let clips = kit_matches::clips_of(&game, &of);
        // A match without a clip of a kill is no reason to disturb.
        if !prefs.after_match || prefs.stretches(&clips).is_empty() {
            return Ok(());
        }
        self.make(clips).await
    }

    async fn make(&self, clips: Vec<Clip>) -> Result {
        let prefs = settings::<Prefs>();
        let all = prefs.stretches(&clips);
        let play = kit_moments::best(&all).context("Nothing happens in these clips")?;
        let clip = clips::get(play.clip).context("The clip is gone")?;

        let (title, about) = match kit_matches::match_of_all(&clips) {
            Some(of) => ("Play of the game".to_owned(), kit_matches::told(of)),
            None => (prefs.title.clone(), evening(clip.created).name()),
        };
        let job = jobs::start(format!("Making the video: {title}"));
        media::draw("title", (1920, 1080), title_picture(&title, &clip, play, &about)).await?;
        let mut video = media::compose(format!("{title}, {about}"))
            .game(&clip.game)
            .cover(media::kept("title"), secs(prefs.title_length.into()))
            .part(play.clip, play.from, play.to)
            .fade_out(millis(1_200))
            .progress(&job);
        if !prefs.with_voice {
            video = video.tracks(&[Track::Game]);
        }
        let made = video.make().await?;
        app::tell_and_open(
            format!("{title}: the video is ready"),
            Target::Clip { clip: made, at: None },
        );
        Ok(())
    }
}

impl Prefs {
    fn stretches(&self, clips: &[Clip]) -> Vec<Stretch> {
        kit_moments::stretches(clips, secs(self.before.into()), secs(self.after.into()))
    }
}

/// The clips of the evening `day`, which holds the time `around`.
fn clips_of(day: Day, around: Time) -> Vec<Clip> {
    let near = clips::find().since(around - hours(25)).until(around + hours(25)).all();
    near.into_iter().filter(|clip| evening(clip.created) == day).collect()
}

/// The play's first moment as a still, and over it what the play is.
fn title_picture(title: &str, clip: &Clip, play: &Stretch, about: &str) -> View {
    let words = column((
        display(title),
        kit_moments::run_name(&clip.game, play.run).map(heading),
        text(format!("{} · {about}", clip.game_name)).muted(),
    ));
    stack((picture(clip.picture_at(play.at)), card(words))).align(Align::Center)
}

backspin::export!(BestOfDay);

#[cfg(test)]
mod tests {
    use backspin::test::{TestApp, clip};
    use kit_matches::sample::in_match;
    use kit_matches::{Kda, Match, Outcome, Thing};

    use super::*;

    /// 14 November 2023, 18:00.
    const SIX_PM: Time = Time(1_699_984_800_000);

    /// A clip `later` than six, with a kill at each of these seconds.
    fn kills(later: Span, at: &[i64]) -> Clip {
        let kill = |&at| Moment { kind: "kill".into(), at: secs(at), ..Moment::default() };
        let moments = at.iter().map(kill).collect();
        Clip { created: SIX_PM + later, moments, ..clip("cs2") }
    }

    #[test]
    fn the_best_clip_of_an_evening_wears_the_trophy() {
        let mut app = TestApp::<BestOfDay>::new();
        let single = app.clip(kills(hours(1), &[9]));
        let past_midnight = app.clip(kills(hours(8), &[9, 11]));
        let next_day = app.clip(kills(hours(24), &[9, 11, 13]));
        assert!(app.card(single).is_none());
        assert_eq!(app.card(past_midnight).unwrap().badges[0].hint, "The best of this day");
        assert!(app.card(next_day).is_none(), "it is the only one of its day");

        app.settings(&Prefs { marks: false, ..Prefs::default() });
        assert!(app.card(past_midnight).is_none());
    }

    #[test]
    fn the_play_stands_behind_its_title_without_the_voice() {
        let mut app = TestApp::<BestOfDay>::new();
        app.settings(&Prefs { with_voice: false, ..Prefs::default() });
        let single = app.clip(kills(hours(1), &[9]));
        let double = app.clip(kills(hours(2), &[9, 11]));

        app.pick("Make a video of the best play", [single, double]);

        assert_eq!(app.failed(), [""; 0]);
        let video = app.videos()[0];
        assert_eq!(video.title, "Play of the day, Tuesday, 14 November");
        assert_eq!(video.tracks, [Track::Game]);
        assert_eq!(video.cover.as_ref().unwrap().length, secs(3));
        assert_eq!((video.parts[0].clip, video.parts[0].from), (double, secs(5)));
        assert_eq!(video.parts.len(), 1);
    }

    #[test]
    fn a_match_that_ends_gets_its_play_of_the_game() {
        let of = Match {
            id: "now".into(),
            who: Thing::new("map-de_nuke", "Nuke"),
            started: SIX_PM,
            ended: SIX_PM + hours(1),
            kda: Kda::new(20, 9, 4),
            rounds: Some((13, 7)),
            outcome: Outcome::Won,
            ..Match::default()
        };
        let made = [false, true].map(|after_match| {
            let mut app = TestApp::<BestOfDay>::new();
            app.settings(&Prefs { after_match, ..Prefs::default() });
            app.clip(kills(mins(5), &[9, 10, 11, 12]));
            app.clip(in_match(kills(mins(20), &[9, 11]), &of));
            app.event(&MatchEnded { game: "cs2".into(), of: of.clone() });
            app.videos().iter().map(|video| video.title.clone()).collect::<Vec<_>>()
        });
        assert_eq!(made[0], [""; 0]);
        assert_eq!(made[1], ["Play of the game, Nuke 20/9/4 · Victory 13-7"]);
    }

    #[test]
    fn the_play_of_today_leaves_yesterday_alone() {
        let mut app = TestApp::<BestOfDay>::new();
        app.clip(kills(hours(-24), &[9, 10, 11, 12]));
        let today = app.clip(kills(hours(1), &[9]));
        app.now(SIX_PM + hours(7));
        app.pick("Make the play of today", []);
        assert_eq!(app.videos()[0].parts[0].clip, today);
    }
}
