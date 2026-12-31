//! How others stand to each other in a place of an add-on, as it says it: ready ways, a method of
//! its own, and what stands instead of an area.

#![expect(clippy::unused_self, reason = "views are methods, as in any add-on")]

use backspin::contract::view::{Arrange as Way, Arranged, Kind, Node, Value};
use backspin::prelude::*;
use backspin::test::{Guest, TestApp, clip, guest};

#[data]
struct MatchId(u64);

#[derive(Default)]
struct League {
    is_grouped: State<bool>,
    tab: State<String>,
}

impl Addon for League {
    fn setup(app: &mut Setup<Self>) {
        app.opens("match");
        app.page("tabs", "Tabs", Self::tabs);
        app.page("own", "Own", Self::own);
        app.page("whose", "Whose", Self::whose);
        app.page("foreign", "Foreign", Self::foreign);
        app.page("nowhere", "Nowhere", Self::nowhere);
        app.page("component", "Component", MatchDesk::new);
    }
}

impl League {
    fn tabs(&self) -> View {
        region("match")
            .about(&MatchId(7))
            .or(text("Ahri"))
            .arrange(Arrange::Tabs)
            .titled()
            .tab(&self.tab)
            .into_view()
    }

    fn own(&self) -> View {
        region("match").about(&MatchId(7)).arrange(Self::by_group).into_view()
    }

    /// The uploads first, everybody else in two columns.
    fn by_group(&self, parts: &Parts) -> View {
        let one = |part: &Part| column((heading(part.title()), part.view()));
        if self.is_grouped.get() {
            let (uploads, others): (Vec<_>, Vec<_>) =
                parts.iter().partition(|part| part.is_in(group::UPLOADS));
            return column((
                column(uploads.into_iter().map(one)),
                grid(2, others.into_iter().map(one)),
            ));
        }
        grid(2, parts.iter().map(one))
    }

    fn whose(&self) -> View {
        region("match").about(&MatchId(7)).arrange(Self::by_owner).into_view()
    }

    /// Its own numbers, then those of "Alpha".
    fn by_owner(&self, parts: &Parts) -> View {
        let of = |group: Group| {
            let own = parts.iter().filter(|part| part.is_in(group.clone()));
            column(own.map(Part::view).collect::<Vec<_>>())
        };
        column((of(Group::own("numbers", "Mine")), of(Group::named("alpha/numbers", "Theirs"))))
    }

    fn foreign(&self) -> View {
        region("cs2/match").arrange(Arrange::Tabs).into_view()
    }

    fn nowhere(&self) -> View {
        added().arrange(Arrange::Tabs).into_view()
    }
}

/// A page of its own that shows others too.
#[component]
struct MatchDesk {
    is_named: State<bool>,
}

impl Component for MatchDesk {
    fn view(&self) -> View {
        region("match").about(&MatchId(7)).arrange(Self::one_below_the_other).into_view()
    }
}

impl MatchDesk {
    fn one_below_the_other(&self, parts: &Parts) -> View {
        let is_named = self.is_named.get();
        column(
            parts.iter().map(|part| column((is_named.then(|| heading(part.title())), part.view()))),
        )
    }
}

/// What the tree says of how those in its place stand to each other.
fn arranged(node: &Node) -> &Arranged {
    let own = node.children.iter().find_map(|own| match &own.kind {
        Kind::Arranged(own) => Some(own),
        _ => None,
    });
    own.expect("it says how they stand")
}

/// Whom the add-on's own tree has a place for, from top to bottom.
fn placed(node: &Node) -> Vec<&str> {
    let own = match &node.kind {
        Kind::Guest(name) => Some(name.as_str()),
        _ => None,
    };
    own.into_iter().chain(node.children.iter().flat_map(placed)).collect()
}

#[test]
fn a_ready_way_is_said_once_and_asks_nobody() {
    let mut app = TestApp::<League>::named("league-of-legends");
    let page = app.page("tabs").tree().clone();
    let own = arranged(&page);
    assert_eq!((own.how, own.is_titled, own.known.len()), (Way::Tabs, true, 0));
    assert_eq!(page.words(), ["Ahri"], "what stands there itself stays");
}

#[test]
fn a_tab_is_opened_by_whose_it_is_and_follows_the_users_pick() {
    let mut app = TestApp::<League>::named("league-of-legends");
    let open = |app: &mut TestApp<League>| arranged(app.page("tabs").tree()).open.clone();
    assert_eq!(open(&mut app), None, "the user's own pick");
    app.addon(|own| own.tab.set("notes/notes".to_owned()));
    assert_eq!(open(&mut app).as_deref(), Some("notes/notes"));
    let page = app.page("tabs").tree().clone();
    let is_it = |own: &&Node| matches!(own.kind, Kind::Arranged(_));
    let on = &page.children.iter().find(is_it).expect("it says how they stand").on;
    assert_eq!(on.len(), 1);
    app.page("tabs").act(on[0].action, Value::Text("build-tips/tips".to_owned()));
    assert_eq!(open(&mut app).as_deref(), Some("build-tips/tips"));
}

#[test]
fn a_method_of_its_own_puts_each_where_it_goes_and_runs_again_when_somebody_comes() {
    let mut app = TestApp::<League>::named("league-of-legends");
    assert_eq!(placed(app.page("own").tree()), [""; 0], "nobody is there");

    app.has_guests("match", [guest("Build tips", "Tips"), guest("Notes", "")]);
    let page = app.page("own").tree().clone();
    assert_eq!(placed(&page), ["build-tips/tips", "notes/"]);
    assert_eq!(arranged(&page).known, placed(&page), "the app knows whom it was made for");
    assert!(app.page("own").sees("Tips"));
    assert!(app.page("own").sees("Notes"), "one without a title is called as its add-on is");

    app.has_guests("match", [guest("Notes", "")]);
    assert_eq!(placed(app.page("own").tree()), ["notes/"]);
    app.assert_no_failure();
}

#[test]
fn a_method_of_its_own_draws_anew_when_a_value_it_read_changes() {
    let mut app = TestApp::<League>::named("league-of-legends");
    let backups = Guest { group: Some(group::UPLOADS.into()), ..guest("Backblaze", "Backups") };
    app.has_guests("match", [guest("Notes", "Notes"), backups]);
    assert_eq!(placed(app.page("own").tree()), ["notes/notes", "backblaze/backups"]);
    app.addon(|own| own.is_grouped.set(true));
    assert_eq!(placed(app.page("own").tree()), ["backblaze/backups", "notes/notes"]);
}

/// Regression: a group each add-on has of its own was the same one when they called it the same.
#[test]
fn a_group_of_its_own_is_nobody_elses() {
    let mut app = TestApp::<League>::named("league-of-legends");
    let in_group =
        |addon: &str, group: Group| Guest { group: Some(group.into()), ..guest(addon, "Numbers") };
    let own = || Group::own("numbers", "Numbers");
    app.has_guests(
        "match",
        [
            in_group("Alpha", own()),
            in_group("Beta", own()),
            in_group("Gamma", Group::named("alpha/numbers", "Numbers")),
            in_group("League of Legends", own()),
        ],
    );
    let placed_now = placed(app.page("whose").tree()).join(" ");
    assert_eq!(placed_now, "league-of-legends/numbers alpha/numbers gamma/numbers");
}

#[test]
fn a_component_arranges_others_with_a_method_of_its_own() {
    let mut app = TestApp::<League>::named("league-of-legends");
    app.has_guests("match", [guest("Build tips", "Tips"), guest("Notes", "")]);
    assert_eq!(placed(app.page("component").tree()), ["build-tips/tips", "notes/"]);
    app.assert_no_failure();
}

#[test]
fn who_does_not_own_the_place_arranges_nobody_in_it() {
    let mut app = TestApp::<League>::named("league-of-legends");
    let page = app.page("foreign").tree().clone();
    assert!(page.children.iter().all(|own| !matches!(own.kind, Kind::Arranged(_))));
    let page = app.page("nowhere").tree().clone();
    assert_eq!(page.kind, Kind::Nothing);
    let said = app.logged();
    let has = |words: &str| said.iter().any(|(_, line)| line.contains(words));
    assert!(has("this view replaces none"), "{said:?}");
}

#[derive(Default)]
struct Coach;

impl Addon for Coach {
    fn setup(app: &mut Setup<Self>) {
        app.replace(area::PLAYER_DETAILS, "Details as tabs", Self::details);
        app.replace(area::PLAYER_CONTROLS, "Twice", Self::twice);
        app.replace(area::PLAYER, "Late", Self::late);
        app.settings_page("Rank", Self::ladder).when(Self::is_ranked);
        app.wrap(area::PLAYER_TIMELINE, "Ruler", Self::ruler);
        app.beside(area::PLAYER_TIMELINE, Self::notes).title("Notes").when(Self::has_notes);
        app.player_details("Rank", Self::rank).when(Self::is_ranked).order(2);
    }
}

impl Coach {
    fn details(&self) -> View {
        added().with(original().titled("Clip")).arrange(Self::beside).into_view()
    }

    fn beside(&self, parts: &Parts) -> View {
        row(parts.iter().map(|part| column((heading(part.title()), part.view()))))
    }

    fn twice(&self) -> View {
        column((added(), added()))
    }

    /// Its own part comes after what says how all of them stand, which is said twice.
    fn late(&self) -> View {
        let own = added().arrange(Self::beside).titled().arrange(Self::beside);
        own.with(original().titled("Clip")).into_view()
    }

    fn ladder(&self) -> View {
        text("Gold")
    }

    fn ruler(&self) -> View {
        column((original(), added()))
    }

    fn notes(&self, clip: &Clip) -> View {
        text(clip.title.clone())
    }

    fn has_notes(&self, clip: &Clip) -> bool {
        !clip.title.is_empty()
    }

    fn rank(&self, _: &Clip) -> View {
        text("Gold")
    }

    fn is_ranked(&self) -> bool {
        false
    }
}

#[test]
fn what_stands_instead_of_an_area_has_the_others_among_its_own_parts() {
    let mut app = TestApp::<Coach>::named("coach");
    let clip = app.clip(clip("cs2"));
    app.has_guests(area::PLAYER_DETAILS, [guest("Tags", "Tags")]);
    let view = app.replaced(area::PLAYER_DETAILS, clip);
    assert!(view.has_original());
    assert_eq!(view.tree().kind, Kind::Added);
    let own = Kind::Titled { title: "Clip".to_owned() };
    assert_eq!(view.tree().children[0].kind, own);
    assert_eq!(placed(view.tree()), ["#0", "tags/tags"], "its own part goes first");
    assert!(view.sees("Tags") && view.sees("Clip"));
}

/// Regression: the method was called with the parts there were when it was named, so one that came
/// after it stood nowhere, and a second method stood below the first.
#[test]
fn the_order_of_the_words_does_not_change_how_they_stand() {
    let mut app = TestApp::<Coach>::named("coach");
    let clip = app.clip(clip("cs2"));
    app.has_guests(area::PLAYER, [guest("Tags", "Tags")]);
    let view = app.replaced(area::PLAYER, clip);
    assert_eq!(placed(view.tree()), ["#0", "tags/tags"]);
    let own = arranged(view.tree());
    assert_eq!((own.known.len(), own.is_titled), (2, true));
}

#[test]
fn only_what_stands_instead_of_an_area_has_the_others_in_it() {
    let mut app = TestApp::<Coach>::named("coach");
    let clip = app.clip(clip("cs2"));
    let view = app.wrapped(area::PLAYER_TIMELINE, clip);
    let kinds: Vec<_> = view.tree().children.iter().map(|own| own.kind.clone()).collect();
    assert_eq!(kinds, [Kind::Original, Kind::Nothing]);
    assert!(app.logged()[0].1.contains("this view replaces none"), "{:?}", app.logged());
}

#[test]
fn the_others_stand_in_a_view_once() {
    let mut app = TestApp::<Coach>::named("coach");
    let clip = app.clip(clip("cs2"));
    app.replaced(area::PLAYER_CONTROLS, clip);
    let said = app.logged();
    let is_said = |line: &str| line.contains("added()") && line.contains("twice");
    assert!(said.iter().any(|(_, line)| is_said(line)), "{said:?}");
}

#[test]
fn a_contribution_says_cheaply_whether_it_is_there_at_all() {
    let mut app = TestApp::<Coach>::named("coach");
    let titled = app.clip(Clip { title: "Ace".to_owned(), ..clip("cs2") });
    let bare = app.clip(Clip { title: String::new(), ..clip("cs2") });
    assert!(app.has_beside(area::PLAYER_TIMELINE, titled));
    assert!(!app.has_beside(area::PLAYER_TIMELINE, bare));
    assert!(app.beside(area::PLAYER_TIMELINE, titled).sees("Ace"));
    assert_eq!(app.beside(area::PLAYER_TIMELINE, bare).tree().words(), [""; 0]);
    assert!(!app.player_details(titled).sees("Gold"), "it is not there however it is asked");
    assert!(!app.has_settings_page("Rank"), "a page of the settings says it too");
}
