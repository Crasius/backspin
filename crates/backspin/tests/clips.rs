//! What an add-on reads from a clip.

#![expect(
    clippy::unused_self,
    reason = "handlers and views are methods that take what they are handed, as in any add-on"
)]

use backspin::prelude::*;
use backspin::test::{TestApp, clip};

#[derive(Default)]
struct Reads;

impl Addon for Reads {
    fn setup(app: &mut Setup<Self>) {
        app.card(Self::line);
        app.clip_menu("Clean", Self::clean).needs_track(Track::Microphone);
    }
}

impl Reads {
    fn line(&self, clip: &Clip) -> CardFace {
        let kills = clip.moments_of("kill").count();
        CardFace::new().line(format!("{} {} {kills}", clip.created.day(), clip.created.clock()))
    }

    fn clean(&self, _: Clip) {}
}

#[test]
fn a_clip_says_when_it_was_on_the_users_clock_and_counts_a_headshot_as_a_kill() {
    let mut app = TestApp::<Reads>::new();
    // 14 November 2023, 22:13 in London, is already the 15th in Berlin's summer.
    app.ahead_of_utc(120);
    let headshot =
        Moment { kind: "headshot".into(), counts_as: vec!["kill".into()], ..Moment::default() };
    let death = Moment { kind: "death".into(), ..Moment::default() };
    let own = app.clip(Clip { moments: vec![headshot, death], ..clip("cs2") });
    assert_eq!(app.card(own).unwrap().line, "2023-11-15 00:13 1");
}

#[test]
fn an_entry_says_which_sound_it_needs() {
    let setup = TestApp::<Reads>::new().setup();
    let needs: Vec<_> = setup.contributions.iter().map(|own| own.needs_track).collect();
    assert_eq!(needs, [None, Some(Track::Microphone)]);
}
