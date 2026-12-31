//! Lines a user names, drops on and puts in order, and what a test sees of an add-on that does
//! not do what the app allows.

#![expect(
    clippy::unused_self,
    clippy::needless_pass_by_value,
    clippy::unused_async,
    clippy::unused_async_trait_impl,
    reason = "handlers and views are methods that take what they are handed, as in any add-on"
)]

use backspin::contract::op::Op;
use backspin::contract::place::{Place, Subject};
use backspin::contract::view::{Drop, Kind, On, Spot, Value};
use backspin::prelude::*;
use backspin::test::{TestApp, clip};

/// Writes down what its handlers got.
#[derive(Default)]
struct Shelves {
    heard: State<Vec<String>>,
    search: State<String>,
}

/// Puts words somewhere.
#[interface("test.words/1")]
pub trait Words {
    /// How many letters they have.
    async fn letters(&self, words: Vec<String>) -> Result<usize>;
}

impl Addon for Shelves {
    fn setup(app: &mut Setup<Self>) {
        app.rail("Shelves", Self::rail);
        app.shown_head(Self::head);
        app.command("Tag it", Self::tag_it);
        app.command("Work", Self::work);
        app.clip_details("Tags", Self::details);
        app.provide::<Words>();
    }
}

impl Shelves {
    fn rail(&self) -> View {
        let line = item("Best", ())
            .drags("best")
            .shows("best", "Best", || [])
            .on_rename(Self::rename.with(7))
            .takes_clips(|count| format!("Add {count} to Best"), Self::add.with(7))
            .takes_moved_clips(|count| format!("Move {count} to Best"), Self::move_here.with(7))
            .takes_items("Move into Best", Self::put.with(7))
            .takes_beside("Move here")
            .refuses(["best"], None, "It cannot go into itself")
            .refuses(["twin"], true, "There is one already");
        let other = item("Other", ()).drags("other");
        let twin = item("Twin", ()).drags("twin");
        let menu = [entry("Tag it", Self::tag_it), separator()];
        let search = field(&self.search).icon(Icon::MAGNIFYING_GLASS).on_change(Self::typed);
        column((line, other.menu(menu), search, twin))
    }

    fn head(&self, key: &str) -> Option<View> {
        (key == "best").then(|| title("The best"))
    }

    fn details(&self, clip: &Clip) -> View {
        column(clip.tags.iter().map(chip).collect::<Vec<_>>())
    }

    fn hear(&self, what: String) {
        self.heard.update(|heard| heard.push(what));
    }

    fn rename(&self, line: u32, name: String) {
        self.hear(format!("{line} is {name}"));
    }

    async fn add(&self, line: u32, clips: Vec<ClipId>) -> Result {
        self.hear(format!("{line} gets {}", clips.len()));
        Ok(())
    }

    fn move_here(&self, line: u32, moved: Moved) {
        self.hear(format!("{line} gets {} of {}", moved.clips.len(), moved.from));
    }

    fn put(&self, line: u32, carried: Carried) {
        self.hear(format!("{} goes {:?} {line}", carried.item, carried.spot));
    }

    fn typed(&self, text: String) {
        self.hear(format!("typed {text}, holds {}", self.search.get()));
    }

    async fn work(&self) -> Result {
        let _job = jobs::start("Working");
        std::future::pending().await
    }

    fn tag_it(&self) {
        clips::tag([ClipId(1)], &["ace"]);
    }
}

impl ProvideWords for Shelves {
    async fn letters(&self, words: Vec<String>) -> Result<usize> {
        Ok(words.iter().map(String::len).sum())
    }
}

fn heard() -> Vec<String> {
    inject::<Shelves>().heard.get()
}

#[derive(Default)]
struct Pile {
    picked: State<Vec<u32>>,
    heard: State<Vec<String>>,
}

impl Addon for Pile {
    fn setup(app: &mut Setup<Self>) {
        app.page("pile", "Pile", Self::page);
    }
}

impl Pile {
    fn page(&self) -> View {
        let one = |at: u32| {
            text(format!("card {at}"))
                .drags(at)
                .drags_with(self.picked.get())
                .takes_order("Move here", Self::put.with(at))
        };
        let bin = drawing(Drawing::new(10.0, 10.0)).area("bin", |own| {
            own.circle([5.0, 5.0], 4.0).named("bin").takes_items("Throw away", Self::put.with(0))
        });
        column((one(1), one(2), one(3), bin))
    }

    fn put(&self, to: u32, carried: Carried) {
        let all = carried.all().collect::<Vec<_>>().join("+");
        self.heard.update(|own| own.push(format!("{all} {:?} {to}", carried.spot)));
    }
}

#[test]
fn what_is_picked_is_dragged_together_and_what_is_not_alone() {
    let mut app = TestApp::<Pile>::new();
    app.addon(|own| own.picked.set(vec![1, 3]));
    let mut page = app.page("pile");
    assert_eq!(page.drag("card 3", Spot::Before, "card 2"), Ok(()));
    assert_eq!(page.drag("card 2", Spot::After, "card 1"), Ok(()));
    let mut heard = Vec::new();
    page.outside(|app| app.addon(|own| heard = own.heard.get()));
    assert_eq!(heard, ["3+1 Before 2", "2 After 1"]);
}

#[test]
fn a_handler_gets_its_own_value_first_and_then_what_the_user_did() {
    let mut app = TestApp::<Shelves>::new();
    let one = app.clip(clip("cs2"));
    let mut rail = app.place(&Place::Rail, Subject::None);

    rail.renames("Best", "Finest").drop_clips("Best", [one]);
    let moved = Drop { clips: vec![one], from: Some("aces".to_owned()), ..Drop::default() };
    rail.does("Best", On::Drop, Value::Drop(moved));
    assert_eq!(rail.drag("Other", Spot::Before, "Best"), Ok(()));
    assert_eq!(rail.drag("Best", Spot::On, "Best"), Err("It cannot go into itself".to_owned()));
    assert_eq!(rail.drag("Twin", Spot::After, "Best"), Err("There is one already".to_owned()));
    assert_eq!(rail.drag("Twin", Spot::On, "Best"), Ok(()), "refused beside it only");
    let takes = rail.node("Best").look.takes.clone().expect("it takes clips");
    assert_eq!(
        (takes.clips.of(1), takes.clips.of(12)),
        ("Add 1 to Best".into(), "Add 12 to Best".into())
    );

    assert_eq!(
        heard(),
        [
            "7 is Finest",
            "7 gets 1",
            "7 gets 1 of aces",
            "other goes Before 7",
            "best goes On 7",
            "twin goes After 7",
            "twin goes On 7",
        ],
        "each kind of drop reaches its own handler only, a refused one too"
    );
}

#[test]
fn a_field_that_follows_a_value_still_tells_its_handler() {
    let mut app = TestApp::<Shelves>::new();
    app.place(&Place::Rail, Subject::None).types("ace");
    assert_eq!(heard(), ["typed ace, holds ace"]);
}

#[test]
fn a_search_has_its_icon_and_a_menu_a_line_that_nobody_can_pick() {
    let mut app = TestApp::<Shelves>::new();
    let rail = app.place(&Place::Rail, Subject::None);
    let [_, other, search, _] = rail.tree().children.as_slice() else { panic!("three nodes") };
    assert!(
        matches!(&search.kind, Kind::Field { icon: Some(icon), .. } if *icon == Icon::MAGNIFYING_GLASS)
    );
    assert_eq!(
        other.look.menu.last().map(|line| (line.label.as_str(), line.action)),
        Some(("", None))
    );
}

#[test]
fn the_head_over_the_wall_knows_what_is_shown() {
    let mut app = TestApp::<Shelves>::new();
    assert!(app.place(&Place::ShownHead, Subject::Shown("best".to_owned())).sees("The best"));
}

#[test]
fn a_view_about_a_clip_follows_the_clip() {
    let mut app = TestApp::<Shelves>::new();
    let one = app.clip(clip("cs2"));
    let subject = Subject::Clip(Box::new(app.clip_now(one)));
    let mut details = app.place(&Place::Details, subject);
    assert!(!details.sees("ace"));
    details.outside(|app| app.edit(one, |clip| clip.tags.push("ace".to_owned())));
    assert!(details.sees("ace"));
}

#[test]
fn an_order_that_fails_is_said_although_nobody_waits_for_it() {
    // Its `setup` asks for no permission to change clips.
    let mut app = TestApp::<Shelves>::new();
    let one = app.clip(clip("cs2"));
    app.pick("Tag it", []);
    assert!(app.failed()[0].contains("app.may(Permission::ChangeClips"), "{:?}", app.failed());
    assert_eq!(app.clip_now(one).tags, [] as [std::string::String; 0]);

    let mut app = TestApp::<Shelves>::new();
    app.fails(|op| matches!(op, Op::Clips(_)));
    app.pick("Tag it", []);
    assert_eq!(app.failed().len(), 1);
}

#[test]
fn another_add_on_calls_what_this_one_provides() {
    let mut app = TestApp::<Shelves>::new();
    let words = vec!["ace".to_owned(), "one".to_owned()];
    assert_eq!(app.other(Words.letters(words)).unwrap(), 6);
}

#[test]
fn a_test_may_end_while_the_add_on_still_works() {
    let test = std::thread::spawn(|| {
        let mut app = TestApp::<Shelves>::new();
        app.pick("Work", []);
        assert!(app.holds(|op| matches!(op, Op::Job { .. })));
    });
    test.join().unwrap();
}

#[test]
fn an_app_that_ends_takes_only_its_own_work_with_it() {
    let is_job = |op: &Op| matches!(op, Op::Job { .. });
    let mut first = TestApp::<Shelves>::new();
    first.pick("Work", []);
    let mut second = TestApp::<Shelves>::new();
    second.pick("Work", []);
    drop(first);
    second.clip(clip("cs2"));
    assert!(second.holds(is_job));
}
