//! What an add-on's author can rely on, seen through a test of theirs.

#![expect(
    clippy::unused_self,
    clippy::needless_pass_by_value,
    reason = "handlers and views are methods that take what they are handed, as in any add-on"
)]

use backspin::contract::message::Level;
use backspin::contract::op::Op;
use backspin::contract::place::{Place, Subject};
use backspin::prelude::*;
use backspin::test::{TestApp, clip};

#[derive(Default)]
struct ClockCard;

impl Addon for ClockCard {
    fn setup(app: &mut Setup<Self>) {
        app.card(|_, _| CardFace::new().title(app::now().0.to_string()));
    }
}

#[test]
fn two_hosts_keep_their_own_clock() {
    let mut a = TestApp::<ClockCard>::new();
    let x = a.clip(clip("cs2"));
    a.now(Time(11));
    let mut b = TestApp::<ClockCard>::new();
    let y = b.clip(clip("cs2"));
    b.now(Time(22));
    assert_eq!(a.card(x).map(|c| c.title), Some("11".to_owned()));
    assert_eq!(b.card(y).map(|c| c.title), Some("22".to_owned()));
}

/// A match is over.
#[event("game/over")]
struct Over {
    won: bool,
}

/// Counts for others.
#[interface("test.count/1")]
pub trait Count {
    /// Adds one, after a while.
    async fn add(&self, by: u32) -> Result<u32>;
}

/// Tells that a match is over and has it counted.
#[derive(Default)]
struct Game {
    counted: State<Option<u32>>,
}

impl Addon for Game {
    fn setup(app: &mut Setup<Self>) {
        app.command("End", Self::end);
        app.needs_interface::<Count>();
    }
}

impl Game {
    async fn end(&self) -> Result {
        publish(Over { won: true });
        self.counted.set(Some(Count.add(2).await?));
        Ok(())
    }
}

#[derive(Default)]
struct Counts {
    wins: State<u32>,
}

impl Addon for Counts {
    fn setup(app: &mut Setup<Self>) {
        app.on(Self::over);
        app.provide::<Count>();
    }
}

impl Counts {
    fn over(&self, over: Over) {
        self.wins.update(|wins| *wins += u32::from(over.won));
    }
}

impl ProvideCount for Counts {
    async fn add(&self, by: u32) -> Result<u32> {
        app::sleep(secs(1)).await?;
        self.wins.update(|wins| *wins += by);
        Ok(self.wins.get())
    }
}

#[test]
fn two_add_ons_hear_and_call_each_other_in_one_app() {
    let mut game = TestApp::<Game>::named("game");
    let mut counts = game.neighbour::<Counts>("counts");
    game.pick("End", []);
    assert_eq!(game.addon(|own| own.counted.get()), None);
    game.meet(&mut counts);
    assert_eq!(
        (counts.addon(|own| own.wins.get()), game.addon(|own| own.counted.get())),
        (1, None),
        "it is asleep"
    );
    counts.passes(secs(1));
    game.meet(&mut counts);
    assert_eq!(game.addon(|own| own.counted.get()), Some(3));
    assert!(game.failed().is_empty(), "{:?}", game.failed());

    let mut alone = TestApp::<Game>::new();
    alone.pick("End", []);
    assert_eq!(alone.failed(), ["There is no `test.count/1`"]);
}

/// The same interface as somebody built it who takes another kind of number.
mod other {
    use backspin::prelude::*;

    #[interface("test.count/1")]
    pub trait Count {
        async fn add(&self, by: i64) -> Result<u32>;
    }

    #[derive(Default)]
    pub struct Asks;

    impl Addon for Asks {
        fn setup(app: &mut Setup<Self>) {
            app.command("Add", Self::add);
        }
    }

    impl Asks {
        async fn add(&self) -> Result {
            // As bytes a 2 is a 2: nothing but the signature tells them apart.
            Count.add(2).await?;
            Ok(())
        }
    }
}

#[test]
fn a_caller_built_for_another_version_is_told_so_in_words() {
    let mut asks = TestApp::<other::Asks>::named("asks");
    let mut counts = asks.neighbour::<Counts>("counts");
    asks.pick("Add", []);
    asks.meet(&mut counts);
    assert_eq!(asks.failed(), ["test.count/1: `add` was built for another version"]);
}

#[test]
fn a_provider_that_goes_ends_the_calls_that_wait_for_it() {
    let mut game = TestApp::<Game>::named("game");
    let mut counts = game.neighbour::<Counts>("counts");
    game.pick("End", []);
    game.meet(&mut counts);
    assert!(game.failed().is_empty(), "the other one is at it");
    game.loses(counts);
    assert_eq!(game.failed(), ["The add-on that does this stopped"]);
    game.pick("End", []);
    assert_eq!(game.failed()[1], "There is no `test.count/1`");
}

#[data]
#[derive(Default)]
struct Notes {
    lines: Vec<String>,
}

/// Its value in an older version.
#[data]
struct OldNotes {
    lines: u32,
}

/// Does what it should not, and what it should.
#[derive(Default)]
struct Keeper {
    notes: Saved<Notes>,
    count: State<u32>,
}

impl Addon for Keeper {
    fn setup(app: &mut Setup<Self>) {
        app.page("notes", "Notes", Self::page);
        app.page("naughty", "Naughty", Self::naughty);
        app.command("Note", Self::note);
        app.command("Phone", Self::phone);
        app.command("Remind", Self::remind);
        app.player_panel("About", Self::about);
        app.may(Permission::ChangeClips, "to tag them");
    }
}

impl Keeper {
    fn page(&self) -> View {
        column(self.notes.read(|notes| notes.lines.clone()))
    }

    fn naughty(&self) -> View {
        self.count.set(5);
        clips::tag([ClipId(1)], &["ace"]);
        spawn(async { Ok(()) });
        text(self.count.get().to_string())
    }

    fn note(&self) {
        self.notes.update(|notes| notes.lines.push("new".to_owned()));
    }

    fn phone(&self) {
        sheet::open("Phone", Phone { is_offered: State::default() });
    }

    async fn remind(&self) -> Result {
        loop {
            app::sleep(mins(10)).await?;
            self.count.update(|count| *count += 1);
        }
    }

    fn about(&self, clip: &Clip) -> View {
        let tag = clip.clone();
        let is_ace = clip.has_tag("ace");
        column((is_ace.then(|| text("An ace")), button("Ace").on_click(Self::ace.with(tag))))
    }

    fn ace(&self, clip: Clip) {
        clip.tag("ace");
    }
}

struct Phone {
    is_offered: State<bool>,
}

impl Component for Phone {
    fn view(&self) -> View {
        column((text(if self.is_offered.get() { "Scan it" } else { "A moment" }), "Close"))
    }

    async fn run(&self) -> Result {
        let _job = jobs::start("Offering");
        self.is_offered.set(true);
        app::sleep(mins(60)).await
    }
}

impl Sheet for Phone {}

#[test]
fn a_saved_value_is_there_tomorrow() {
    let mut app = TestApp::<Keeper>::new();
    app.pick("Note", []);
    app.pick("Note", []);
    let mut app = app.started_again();
    assert_eq!(app.page("notes").tree().words(), ["new", "new"]);
}

#[test]
fn a_saved_value_nobody_can_read_is_kept_aside_and_said() {
    let old = OldNotes { lines: 7 };
    let mut app = TestApp::<Keeper>::before(|app| app.saved_before("Notes", &old));
    // It is read for the first time while a view is being drawn.
    assert_eq!(app.page("notes").tree().words(), [] as [&str; 0]);
    app.pick("Note", []);
    assert_eq!(app.saved::<OldNotes>("Notes.unreadable"), Some(old));
    assert_eq!(app.saved::<Notes>("Notes").unwrap().lines, ["new"]);
    let (level, said) = &app.logged()[0];
    assert!(*level == Level::Error && said.contains("`Notes` could not be read back"), "{said}");
}

#[test]
fn a_view_that_does_more_than_read_is_refused_with_a_line_that_names_it() {
    let mut app = TestApp::<Keeper>::new();
    let clip = app.clip(clip("cs2"));
    assert!(app.page("naughty").sees("0"));
    assert_eq!(app.did(), []);
    assert_eq!(app.clip_now(clip).tags, [] as [std::string::String; 0]);
    let said: Vec<_> = app.logged().iter().map(|(_, text)| text.as_str()).collect();
    assert_eq!(
        said,
        [
            "`Keeper::naughty` changed a `State` while it was being drawn. A view only reads: do it in a handler.",
            "`Keeper::naughty` asked for `Clips` while it was being drawn. A view only reads: do it in a handler.",
            "`Keeper::naughty` started work while it was being drawn. A view only reads: do it in a handler.",
        ]
    );
}

#[test]
fn a_sheet_ends_everything_it_holds_when_it_closes() {
    let mut app = TestApp::<Keeper>::new();
    app.pick("Phone", []);
    assert!(app.sheet().sees("Scan it"));
    assert!(app.holds(|op| matches!(op, Op::Job { .. })));
    app.close_sheet();
    assert!(!app.holds(|_| true), "the job and the sleep ended with it");
    assert!(app.failed().is_empty(), "{:?}", app.failed());
}

#[test]
fn a_job_the_user_stops_takes_the_work_behind_it_along() {
    let mut app = TestApp::<Keeper>::new();
    app.pick("Phone", []);
    app.stops_job("Offering");
    assert!(!app.holds(|op| matches!(op, Op::Job { .. } | Op::Sleep(_))));
    assert!(app.failed().is_empty(), "{:?}", app.failed());
}

#[test]
fn what_sleeps_wakes_when_the_test_lets_time_pass() {
    let mut app = TestApp::<Keeper>::new();
    app.pick("Remind", []);
    app.passes(mins(9));
    assert_eq!(app.addon(|own| own.count.get()), 0);
    app.passes(mins(31));
    assert_eq!(app.addon(|own| own.count.get()), 4);
}

#[test]
fn a_panel_follows_what_happens_to_its_clip() {
    let mut app = TestApp::<Keeper>::new();
    let own = app.clip(clip("cs2"));
    let subject = Subject::Clip(Box::new(app.clip_now(own)));
    let mut panel = app.place(&Place::PlayerPanel, subject);
    assert!(!panel.sees("An ace"));
    assert!(panel.click("Ace").sees("An ace"));
}

/// A wall where every clip is a match of its own.
#[derive(Default)]
struct Matches;

impl Addon for Matches {
    fn setup(app: &mut Setup<Self>) {
        app.wall("cs2", "By match", |_, clip| clip.session.get("scenario").cloned(), Self::heading);
        app.command("Double", Self::double);
        app.may(Permission::Sound, "to make it louder");
        app.may(Permission::MakeClips, "to put the louder copy into the library");
    }
}

impl Matches {
    fn heading(&self, clips: &[&Clip]) -> Heading {
        Heading::new(&clips[0].title).line(clips.len().to_string())
    }

    /// Makes a copy twice as loud with a filter that answers one block late.
    async fn double(&self) -> Result {
        let [clip] = &clips::find().game("sound").all()[..] else { bail!("There is no clip") };
        let mut held = vec![0.0; 480];
        let sound = media::sound(clip, Track::Microphone).comes_late(480);
        let louder = sound.through(|block| {
            let now = block.iter().map(|sample| sample * 2.0).collect();
            block.copy_from_slice(&std::mem::replace(&mut held, now));
        });
        louder.into_copy("Louder").await?;
        Ok(())
    }
}

#[test]
fn three_thousand_clips_make_three_thousand_groups_in_the_order_of_the_wall() {
    let mut app = TestApp::<Matches>::before(|app| {
        for at in 0..3000 {
            let title = format!("Match {at}");
            let session = [("scenario".to_owned(), at.to_string())].into();
            app.clip(Clip { session, title, created: Time(1 + at), ..clip("cs2") });
        }
        app.clip(Clip { title: "No match".into(), created: Time(1), ..clip("cs2") });
    });
    let groups = app.wall("cs2");
    assert_eq!(groups.len(), 3000);
    assert_eq!((groups[0].key.as_str(), groups[0].heading.title.as_str()), ("2999", "Match 2999"));
    assert!(groups.iter().all(|group| group.clips.len() == 1));
}

#[test]
fn a_filter_that_answers_late_leaves_the_sound_where_it_was() {
    let mut app = TestApp::<Matches>::new();
    let own = app.clip(clip("sound"));
    // Longer than two of the stretches the SDK reads, and no whole number of blocks.
    let voice: Vec<f32> =
        (0..200_123_u32).map(|at| f32::from(u16::try_from(at % 1000).unwrap()) / 4000.0).collect();
    app.sound(own, Track::Microphone, voice.clone());
    app.pick("Double", []);
    assert_eq!(app.failed(), [""; 0]);
    let copy = app.library().into_iter().find(|clip| clip.title == "Louder").unwrap();
    assert_eq!(copy.origin, Origin::Export);
    let louder = app.sound_of(copy.id, Track::Microphone);
    assert_eq!(louder.len(), voice.len());
    assert!(louder.iter().zip(&voice).all(|(new, old)| (new - old * 2.0).abs() < 1e-6));
}

#[test]
fn an_add_on_keeps_what_the_user_chose_when_its_words_change() {
    #[derive(Default)]
    struct Words;
    impl Addon for Words {
        fn setup(app: &mut Setup<Self>) {
            let words = if app::running_game().is_some() { "Senden" } else { "Send" };
            app.clip_menu(words, Self::send);
            app.group_menu(words, Self::send);
            app.card(Self::face).game("cs2");
            app.card(Self::face).game("dota2");
        }
    }
    impl Words {
        fn send(&self, _: Vec<Clip>) {}
        fn face(&self, _: &Clip) -> Option<CardFace> {
            None
        }
    }
    let ids = |app: TestApp<Words>| -> Vec<String> {
        app.setup().contributions.into_iter().map(|own| own.id).collect()
    };
    let own = ids(TestApp::new());
    assert_eq!(own, ["clip-menu-send", "group-menu-send", "card-face-cs2", "card-face-dota2"]);
    assert_eq!(own, ids(TestApp::before(|app| app.game_starts("cs2"))));
}
