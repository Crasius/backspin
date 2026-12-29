//! Puts words on new clips by itself: who you played, the mode, the map, how the match ended, the
//! best run of kills. A word you take off stays off.

use backspin::prelude::*;
use kit_matches::MatchEnded;

#[derive(Default)]
struct AutoTags;

#[derive(Settings)]
struct Prefs {
    /// Champion, hero or map
    /// What a match is known by, such as ahri or nuke.
    #[setting(default = true)]
    who: bool,
    /// Mode
    /// Such as competitive or deathmatch.
    #[setting(default = true)]
    mode: bool,
    /// Map
    /// Such as de_mirage.
    #[setting(default = true)]
    map: bool,
    /// Result
    /// Such as victory or defeat, once the match is over.
    #[setting(default = true)]
    result: bool,
    /// Scenario
    /// What you trained in KovaaK's or Aim Lab.
    #[setting(default = true)]
    scenario: bool,
    /// Kills in a row
    /// Such as triple-kill or ace.
    #[setting(default = true)]
    kills: bool,
}

/// The words a clip was given. It stays with the clip, so none is given twice.
#[fact]
#[derive(Default)]
struct Given {
    words: Vec<String>,
}

impl Addon for AutoTags {
    fn setup(app: &mut Setup<Self>) {
        app.settings::<Prefs>();
        app.on(Self::clip_saved);
        app.on(Self::match_ended);
        app.command("Tag all clips", Self::tag_all).icon(Icon::TAG);
        app.works_in_background();
        app.may(Permission::ChangeClips, "to put the words on your clips");
    }
}

impl AutoTags {
    fn clip_saved(&self, ClipSaved(clip): ClipSaved) {
        tag(&clip);
    }

    /// The clips of this match learn how it went. Some games tell the result only later, so the
    /// matches of the day before it are looked at again.
    fn match_ended(&self, MatchEnded { game, of }: MatchEnded) {
        for clip in clips::find().game(game).since(of.started - hours(24)).all() {
            tag(&clip);
        }
    }

    fn tag_all(&self) {
        let tagged = clips::find().all().iter().filter(|clip| tag(clip)).count();
        app::tell(match tagged {
            0 => "Every clip has its words already".to_owned(),
            1 => "One clip got new words".to_owned(),
            _ => format!("{tagged} clips got new words"),
        });
    }
}

/// Gives a clip the words it never had; whether there were any.
fn tag(clip: &Clip) -> bool {
    let mut given = clip.fact::<Given>().unwrap_or_default();
    let mut new = words(clip);
    new.retain(|word| !given.words.contains(word));
    // A video made from clips belongs to none of their maps.
    if new.is_empty() || clip.origin == Origin::Export {
        return false;
    }
    clips::tag([clip.id], &new);
    given.words.extend(new);
    clip.set_fact(&given);
    true
}

/// What the settings want said of a clip.
fn words(clip: &Clip) -> Vec<String> {
    let prefs = settings::<Prefs>();
    let of = kit_matches::match_of(clip);
    let who = of.as_ref().map(|of| of.who.name.as_str());
    let mode = clip.session("mode").or(of.as_ref().map(|of| of.mode.as_str()));
    let result = of.as_ref().filter(|of| of.outcome.is_told()).and_then(|of| of.outcome.word());
    let run = kit_moments::run_name(&clip.game, kit_moments::kills_in_a_row(clip));
    let all = [
        (prefs.who, who),
        (prefs.mode, mode),
        (prefs.map, clip.session("map")),
        (prefs.result, result.as_deref()),
        (prefs.scenario, clip.session("scenario")),
        (prefs.kills, run),
    ];
    let wanted = all.into_iter().filter(|(is_wanted, _)| *is_wanted);
    let mut words: Vec<_> = wanted.filter_map(|(_, word)| word.map(spelled)).collect();
    words.retain(|word| !word.is_empty());
    words
}

/// `Triple kill` as `triple-kill`, the way tags are written.
fn spelled(word: &str) -> String {
    word.to_lowercase().split_whitespace().collect::<Vec<_>>().join("-")
}

backspin::export!(AutoTags);

#[cfg(test)]
mod tests {
    use backspin::test::{TestApp, clip};
    use kit_matches::sample::in_match;
    use kit_matches::{Match, Outcome, Thing};

    use super::*;

    fn ace() -> Clip {
        let kill = |at| Moment { kind: "kill".into(), at: secs(at), ..Moment::default() };
        let moments = (1..=5).map(kill).collect();
        let session = [("mode", "Arms Race"), ("map", "de_nuke")];
        let session = session.map(|(name, own)| (name.into(), own.into())).into();
        Clip { session, moments, tags: vec!["mine".into()], ..clip("cs2") }
    }

    #[test]
    fn a_new_clip_gets_its_words_beside_the_users_own() {
        let mut app = TestApp::<AutoTags>::new();
        let own = app.saves_clip(ace());
        assert_eq!(app.clip_now(own).tags, ["mine", "arms-race", "de_nuke", "ace"]);
    }

    #[test]
    fn a_word_the_user_takes_off_stays_off() {
        let mut app = TestApp::<AutoTags>::new();
        let own = app.saves_clip(ace());
        app.changes(own, |clip| clip.tags.clear());
        app.pick("Tag all clips", []);
        assert_eq!(app.clip_now(own).tags, [""; 0]);
        // What is new is still given.
        app.changes(own, |clip| {
            clip.session.insert("scenario".into(), "Popcorn".into());
        });
        app.pick("Tag all clips", []);
        assert_eq!(app.clip_now(own).tags, ["popcorn"]);
    }

    #[test]
    fn a_clip_of_a_match_learns_the_result_when_it_is_over() {
        let of = |outcome| Match {
            id: "now".into(),
            who: Thing::new("champion-LeeSin", "Lee Sin"),
            mode: "Ranked Solo".into(),
            outcome,
            ..Match::default()
        };
        let mut app = TestApp::<AutoTags>::new();
        let own = app.saves_clip(in_match(clip("cs2"), &of(Outcome::Running)));
        assert_eq!(app.clip_now(own).tags, ["lee-sin", "ranked-solo"]);

        let won = of(Outcome::Won);
        app.changes(own, |clip| *clip = in_match(clip.clone(), &won));
        app.event(&MatchEnded { game: "cs2".into(), of: won.clone() });
        assert_eq!(app.clip_now(own).tags, ["lee-sin", "ranked-solo", "victory"]);
    }

    #[test]
    fn only_the_kinds_that_are_on_are_given_and_none_to_a_made_video() {
        let mut app = TestApp::<AutoTags>::new();
        app.settings(&Prefs { mode: false, kills: false, ..Prefs::default() });
        let own = app.saves_clip(ace());
        let made = app.saves_clip(Clip { origin: Origin::Export, ..ace() });
        assert_eq!(app.clip_now(own).tags, ["mine", "de_nuke"]);
        assert_eq!(app.clip_now(made).tags, ["mine"]);
    }
}
