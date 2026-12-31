//! What an add-on sorts by: a list that is a field of the filter too, a sentence whose values open
//! their choices, words in a box, and a picker with numbers in its rows.

#![expect(
    clippy::unused_self,
    clippy::needless_pass_by_value,
    clippy::unnecessary_wraps,
    reason = "handlers and views are methods that take what they are handed, as in any add-on"
)]

use backspin::contract::place::{Place, Subject};
use backspin::contract::view::{Kind, On, Value};
use backspin::prelude::*;
use backspin::test::{TestApp, clip};

#[derive(Default)]
struct Shelves {
    heard: State<Vec<String>>,
    kills: State<u32>,
    search: State<String>,
}

impl Addon for Shelves {
    fn setup(app: &mut Setup<Self>) {
        app.rail("Shelves", Self::rail);
        app.shown_head(Self::head);
        app.page("rule", "Rule", Self::rule);
        app.page("week", "Week", Self::week);
        app.clip_details("Tags", Self::tags);
    }
}

impl Shelves {
    fn rail(&self) -> View {
        let words = |text: &str| format!("{text} shelves (Ctrl+B)");
        let names = Shelf {
            one: "Shelf".into(),
            all: "All shelves".into(),
            show: words("Show"),
            hide: words("Hide"),
            naming: "Collection name".into(),
        };
        let best = item("Best", ()).shows("best", "Best", Self::best).when_empty(
            (Icon::STAR, "Nothing in “Best”"),
            "Drag clips onto it",
            "Show all clips",
        );
        shelf(names, best).menu([entry("New shelf", Self::add_one).key("Ctrl+N")])
    }

    fn best(&self) -> Vec<ClipId> {
        self.tagged("best".to_owned())
    }

    fn tagged(&self, tag: String) -> Vec<ClipId> {
        clips::find().tag(tag).all().iter().map(|clip| clip.id).collect()
    }

    fn week(&self) -> View {
        button("Show").shows("week", "This week", Self::tagged.with("best".to_owned()))
    }

    fn head(&self, _: &str) -> Option<View> {
        let phrases = [phrase("game", ("from", "Counter-Strike 2"), "Game")];
        let more = button("Rule").quiet().named("Add a rule").on_click(Self::add_one);
        Some(
            sentence("Clips", phrases, more)
                .icon(Icon::FUNNEL_SIMPLE)
                .on_pick(Self::opened)
                .into_view(),
        )
    }

    fn rule(&self) -> View {
        let kills = pick_row("kill", "Kills", true).count((self.kills.get(), 1), "Fewer", "More");
        let how = pick_choice("how", "It needs", ["All", "Any"], 0);
        let away = pick_action("away", "Remove").danger().icon(Icon::TRASH);
        options([kills, how, away]).on_pick(Self::opened).on_set(Self::set).into_view()
    }

    fn tags(&self, clip: &Clip) -> View {
        let box_of = tokens(&clip.tags).placeholder("Add tag").on_submit(Self::add);
        let found = tick("ace", true).by_itself("Auto").hue(2).on_change(Self::ticked);
        let other = tick("flick", false).on_change(Self::ticked);
        let finder = finder(&self.search, (found, other))
            .placeholder("Find")
            .on_submit(Self::add)
            .on_leave(Self::add_one)
            .tools("Tags");
        column((box_of.on_remove(Self::gone), opener("Add", "#").on_click(Self::add_one), finder))
    }

    fn hear(&self, what: String) {
        self.heard.update(|heard| heard.push(what));
    }

    fn add_one(&self) {
        self.hear("new".into());
    }

    fn opened(&self, picked: Picked) {
        self.hear(format!("opened {}", picked.key));
    }

    fn set(&self, set: Set) {
        self.hear(format!("{} is {}", set.key, set.value));
    }

    fn add(&self, tag: String) {
        self.hear(format!("adds {tag}"));
    }

    fn gone(&self, tag: String) {
        self.hear(format!("without {tag}"));
    }

    fn ticked(&self, is_on: bool) {
        self.hear(format!("ticked {is_on}"));
    }
}

fn heard() -> Vec<String> {
    inject::<Shelves>().heard.get()
}

#[test]
fn a_shelf_names_the_filters_field_and_what_its_empty_wall_says() {
    let mut app = TestApp::<Shelves>::new();
    let mut rail = app.place(&Place::Rail, Subject::None);
    assert!(matches!(&rail.tree().kind, Kind::Shelf { one, .. } if one == "Shelf"));
    let shows = rail.node("Best").look.shows.clone().expect("it shows clips");
    assert_eq!(shows.empty.expect("words for no clips").way, "Show all clips");
    rail.click("New shelf");
    assert_eq!(heard(), ["new"], "an entry of the list itself");
}

#[test]
fn a_line_of_the_rail_says_its_clips_when_it_is_asked_and_a_page_with_its_button() {
    let mut app = TestApp::<Shelves>::new();
    let best = |app: &mut TestApp<Shelves>| {
        app.clip(Clip { tags: vec!["best".to_owned()], ..clip("cs2") })
    };
    let first = best(&mut app);
    app.clip(clip("cs2"));
    let rail = app.place(&Place::Rail, Subject::None);
    let shows = rail.node("Best").look.shows.clone().expect("it shows clips");
    assert_eq!((shows.key.as_str(), shows.clips), ("best", Vec::new()));
    assert_eq!(app.rail_clips("best"), [first]);
    let second = best(&mut app);
    assert_eq!(app.rail_clips("best"), [second, first], "as they are now");
    assert_eq!(app.rail_clips("gone"), []);
    let shows = app.page("week").node("Show").look.shows.clone().expect("it shows clips");
    assert_eq!(shows.clips, [second, first]);
}

#[test]
fn a_value_of_a_sentence_opens_its_choice_by_its_key() {
    let mut app = TestApp::<Shelves>::new();
    let mut head = app.place(&Place::ShownHead, Subject::Shown("best".to_owned()));
    assert_eq!(head.text(), "Clips\nfrom\nCounter-Strike 2\nRule");
    head.change(On::Pick, Value::Picked { key: "game".into(), is_on: true }).click("Add a rule");
    assert_eq!(heard(), ["opened game", "new"]);
}

#[test]
fn a_row_with_a_number_or_a_choice_says_what_it_was_set_to() {
    let mut app = TestApp::<Shelves>::new();
    app.page("rule").sets("Kills", 3).sets("It needs", 1).picks("Remove", true);
    assert_eq!(heard(), ["kill is 3", "how is 1", "opened away"]);
}

#[test]
fn words_come_into_a_box_and_leave_it_one_by_one() {
    let mut app = TestApp::<Shelves>::new();
    let one = app.clip(clip("cs2"));
    app.edit(one, |clip| clip.tags = vec!["ace".into()]);
    let subject = Subject::Clip(Box::new(app.clip_now(one)));
    let mut tags = app.place(&Place::Details, subject);
    tags.change(On::Submit, Value::Text("clutch".into()));
    tags.change(On::Remove, Value::Text("ace".into()));
    tags.does("flick", On::Change, Value::Bool(true)).change(On::Leave, Value::None);
    assert_eq!(heard(), ["adds clutch", "without ace", "ticked true", "new"]);
}
