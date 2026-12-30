//! What an add-on reads from a clip.

#![expect(
    clippy::unused_self,
    clippy::needless_pass_by_value,
    reason = "handlers and views are methods that take what they are handed, as in any add-on"
)]

use backspin::contract::place::WallFilter;
use backspin::prelude::*;
use backspin::test::{TestApp, clip};

#[derive(Default)]
struct Reads;

impl Addon for Reads {
    fn setup(app: &mut Setup<Self>) {
        app.card(Self::line);
        app.clip_menu("Clean", Self::clean).needs_track(Track::Microphone);
        app.clip_menu("Bin", Self::bin);
        app.wall_tool("Count", Self::count);
        app.wall_tool("Look", Self::look);
        app.wall_tool("Places", Self::places);
        app.may(Permission::DeleteClips, "to move them to the bin");
    }
}

impl Reads {
    fn line(&self, clip: &Clip) -> CardFace {
        let kills = clip.moments_of("kill").count();
        CardFace::new().line(format!("{} {} {kills}", clip.created.day(), clip.created.clock()))
    }

    fn clean(&self, _: Clip) {}

    fn count(&self, clips: Vec<Clip>) {
        backspin::info(format!("{} clips", clips.len()));
    }

    fn look(&self, wall: OnWall) {
        let at = |at| wall.clip(at).map(|clip| clip.length.0);
        backspin::info(format!("{:?} {:?} {:?} of {}", at(0), at(149), at(150), wall.count));
    }

    /// Each place by both ways to ask for it.
    fn places(&self, wall: OnWall) {
        for at in 0..wall.count {
            let one = wall.clip(at).map(|clip| clip.length.0);
            let same = wall.clips(at..at + 1).first().map(|clip| clip.length.0);
            backspin::info(format!("{at}: {one:?} {same:?}"));
        }
        backspin::info(format!("{} of {}", wall.clips(0..wall.count).len(), wall.count));
    }

    async fn bin(&self, clip: Clip) -> Result {
        clips::delete(vec![clip.id]).await
    }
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
    assert_eq!(needs[..3], [None, Some(Track::Microphone), None]);
}

#[test]
fn every_clip_is_as_a_search_finds_it_after_each_change() {
    fn is_true(app: &mut TestApp<Reads>, after: &str) {
        let (held, found) = app.addon(|_| (clips::every(), clips::find().all()));
        assert_eq!(*held, found, "{after}");
    }
    let mut app = TestApp::<Reads>::new();
    is_true(&mut app, "the start");
    let [first, second, third] =
        [1, 2, 3].map(|at| app.clip(Clip { created: Time(at), ..clip("cs2") }));
    is_true(&mut app, "new ones");
    app.edit(second, |own| own.title = "Ace".into());
    is_true(&mut app, "a title");
    app.edit(first, |own| own.created = Time(9));
    is_true(&mut app, "another day");
    app.pick("Bin", [third]);
    app.assert_no_failure();
    is_true(&mut app, "the bin");
    for at in 0..100 {
        app.clip(Clip { created: Time(at), ..clip("cs2") });
    }
    is_true(&mut app, "many");
    assert_eq!(app.addon(|_| clips::every().len()), 102);
}

/// The clips of a wall are asked for by their places: any of them, each as it is now.
#[test]
fn a_tool_reads_the_clips_of_the_wall_it_was_picked_on() {
    let mut app = TestApp::<Reads>::new();
    let of = |at| Clip { length: Span(at), ..clip("cs2") };
    let clips: Vec<ClipId> = (0..150).map(|at| app.clip(of(at))).collect();
    let filter = || WallFilter { game: Some("cs2".into()), ..WallFilter::default() };
    app.use_tool("Count", filter(), clips.clone());
    app.use_tool("Look", filter(), clips);
    let said: Vec<&str> = app.logged().iter().map(|(_, line)| line.as_str()).collect();
    assert_eq!(said, ["150 clips", "Some(0) Some(149) None of 150"]);
}

/// A clip is deleted while the wall shows it: every other one stays at its place.
#[test]
fn a_clip_that_is_gone_leaves_its_place_on_the_wall_empty() {
    let mut app = TestApp::<Reads>::new();
    let of = |at| Clip { length: Span(at), ..clip("cs2") };
    let clips: Vec<ClipId> = [5, 3, 8, 2].map(|at| app.clip(of(at))).to_vec();
    app.pick("Bin", [clips[2]]);
    app.use_tool("Places", WallFilter::default(), clips);
    let said: Vec<&str> = app.logged().iter().map(|(_, line)| line.as_str()).collect();
    let places = ["0: Some(5) Some(5)", "1: Some(3) Some(3)", "2: None None", "3: Some(2) Some(2)"];
    assert_eq!(said[said.len() - 5..], [&places[..], &["3 of 4"]].concat());
}
