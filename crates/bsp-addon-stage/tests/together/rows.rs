//! What the user did in a row stays with the row, in the add-on and on the screen alike: a component
//! with an id is the same one wherever it stands, and another one is new.

use backspin::prelude::*;
use bsp_addon_stage::Stage;

use crate::page::Page;

/// Room for a note on a player, which only the app knows until it is sent.
#[component]
struct Player {
    name: String,
    on_seen: Output,
    on_change: Output,
}

impl Component for Player {
    fn view(&self) -> View {
        let note = field(&String::new()).hint(format!("Note on {}", self.name));
        let change = button(format!("Change {}", self.name)).on_click(&self.on_change);
        row((text(&self.name), note, change)).on_arrive(&self.on_seen)
    }
}

/// Whoever is looked at, and nothing else: all it shows is another component.
#[component]
struct Chosen {
    name: &'static str,
    on_change: Output,
}

impl Component for Chosen {
    fn view(&self) -> View {
        Player::new(self.name).on_change(&self.on_change).id(self.name).into_view()
    }
}

/// How the players of a team stand on its page.
type Way = u8;
const COLUMN: Way = 0;
const LIST: Way = 1;
const PAGE: Way = 2;
const CHOSEN: Way = 3;
const CHOSEN_PAGE: Way = 4;
const TOOL: Way = 5;
const POPOVER: Way = 6;

#[derive(Default)]
struct Team<const WAY: Way> {
    /// Cem plays for Ana.
    is_changed: State<bool>,
    /// The first one is gone.
    is_shorter: State<bool>,
    seen: State<Vec<&'static str>>,
}

impl<const WAY: Way> Addon for Team<WAY> {
    fn setup(app: &mut Setup<Self>) {
        app.page("team", "Team", Self::page);
    }
}

impl<const WAY: Way> Team<WAY> {
    fn page(&self) -> View {
        let names = self.names();
        match WAY {
            COLUMN => {
                let players = names.into_iter().map(|name| self.player(name));
                column((self.buttons(), column(players)))
            }
            LIST => {
                let players = list(names.len(), 40.0, |at| self.player(names[at]));
                column((self.buttons(), players.height(200.0)))
            }
            CHOSEN => column((self.buttons(), Chosen::new(names[0]).on_change(Self::change))),
            CHOSEN_PAGE => Chosen::new(names[0]).on_change(Self::change).into_view(),
            TOOL => {
                let chosen = Chosen::new(names[0]).on_change(Self::change);
                section("Players", text("The team")).tools(chosen)
            }
            POPOVER => {
                let (is_open, chosen) = (flag("is open").starts_on(), Chosen::new(names[0]));
                column(button("Player").opens(&is_open, chosen.on_change(Self::change)))
            }
            _ => self.player(names[0]).into_view(),
        }
    }

    fn names(&self) -> Vec<&'static str> {
        let first = if self.is_changed.get() { "Cem" } else { "Ana" };
        let names = [first, "Ben"].into_iter();
        names.skip(usize::from(self.is_shorter.get())).collect()
    }

    fn player(&self, name: &'static str) -> Player {
        Player::new(name).on_seen(Self::saw.with(name)).on_change(Self::change).id(name)
    }

    fn saw(&self, name: &'static str) {
        self.seen.update(|seen| seen.push(name));
    }

    fn buttons(&self) -> View {
        row((
            button("Drop the first").on_click(Self::drop_first),
            text(format!("Seen: {}", self.seen.get().join(", "))),
        ))
    }

    fn change(&self) {
        self.is_changed.set(true);
    }

    fn drop_first(&self) {
        self.is_shorter.set(true);
    }
}

fn page<const WAY: Way>() -> Page {
    Page::open(|stage: Stage| stage.with::<Team<WAY>>("team", "Team", "users"))
}

fn stays_with_its_row(mut page: Page) {
    assert!(page.says("Seen: Ana, Ben"));
    page.types("Note on Ben", "Smoke late");
    page.click("Drop the first");
    assert_eq!(page.typed("Note on Ben"), "Smoke late");
}

fn is_new(page: &mut Page) {
    page.types("Note on Ana", "Hold the ramp");
    page.click("Change Ana");
    assert_eq!(page.typed("Note on Cem"), "");
}

#[test]
fn what_is_typed_stays_with_its_row_when_the_one_above_goes() {
    stays_with_its_row(page::<COLUMN>());
    stays_with_its_row(page::<LIST>());
}

#[test]
fn a_row_in_the_place_of_another_is_new() {
    for mut page in [page::<COLUMN>(), page::<LIST>()] {
        is_new(&mut page);
        assert!(page.says("Seen: Ana, Ben, Cem"));
    }
    is_new(&mut page::<PAGE>());
}

/// Regression: a component that shows another one and nothing else hid from the app which one that is, so
/// the words for the one player were there for the next.
#[test]
fn whom_a_component_hands_the_place_to_is_new_too() {
    is_new(&mut page::<CHOSEN>());
    is_new(&mut page::<CHOSEN_PAGE>());
}

/// Regression: a tool of a section and what opens over a button were known by their places alone.
#[test]
fn who_stands_in_a_tool_or_a_popover_is_new_too() {
    is_new(&mut page::<TOOL>());
    is_new(&mut page::<POPOVER>());
}
