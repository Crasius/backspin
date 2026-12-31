//! What a component is given and begins with: a value of somebody else that it changes, what can be
//! left out, and what it remembers.

use std::cell::Cell;
use std::rc::Rc;

use backspin::contract::message::Level;
use backspin::prelude::*;
use backspin::test::TestApp;

fn logged<T: Addon>(app: &TestApp<T>) -> Vec<&str> {
    let bad = app.logged().iter().filter(|(level, _)| *level >= Level::Warning);
    bad.map(|(_, text)| text.as_str()).collect()
}

// ---- A value of somebody else --------------------------------------------------------------------

/// The names of a team, which whoever uses it keeps.
#[component]
struct Team {
    names: Binding<Vec<String>>,
}

impl Component for Team {
    fn view(&self) -> View {
        let count = self.names.read(Vec::len);
        column((text(format!("{count} play")), button("Add Cem").on_click(Self::add)))
    }
}

impl Team {
    fn add(&self) {
        self.names.update(|names| names.push("Cem".into()));
    }
}

/// Two teams that are one.
#[component]
struct Teams {
    names: Binding<Vec<String>>,
}

impl Component for Teams {
    fn view(&self) -> View {
        column((Team::new(&self.names), text(self.names.get().join(", "))))
    }
}

#[test]
fn a_binding_is_read_and_changed_where_it_is_however_often_it_is_handed_on() {
    let names = State::new(vec!["Ana".to_owned(), "Ben".to_owned()]);
    let mut teams = TestApp::component(Teams::new(&names));
    assert!(teams.sees("2 play"));
    teams.click("Add Cem");
    assert!(teams.sees("3 play") && teams.sees("Ana, Ben, Cem"));
    assert_eq!(names.read(Vec::len), 3);
}

/// How loud something is.
#[component]
struct Volume {
    volume: Binding<f64>,
}

impl Component for Volume {
    fn view(&self) -> View {
        row((slider(&self.volume, 0.0..=1.0), button("Mute").on_click(Self::mute)))
    }
}

impl Volume {
    fn mute(&self) {
        self.volume.set(0.0);
    }
}

/// Keeps how loud it is only while it is on the screen.
#[component]
struct Player {}

impl Component for Player {
    fn view(&self) -> View {
        Volume::new(&value("volume", 0.5, 0.0..=1.0)).into_view()
    }
}

#[test]
fn a_handler_that_cannot_change_a_value_of_the_app_says_so() {
    let mut player = TestApp::component(Player::new());
    player.click("Mute").outside(|app| {
        let [told] = logged(app)[..] else { panic!("said once: {:?}", app.logged()) };
        assert!(told.contains("`volume` lives in the app"), "{told}");
    });
}

// ---- What can be left out ------------------------------------------------------------------------

/// Something that plays, unless it cannot.
#[component]
struct Track {
    name: String,
    trouble: Option<String>,
    badge: Option<View>,
    volume: Option<Binding<f64>>,
    plays: Option<u32>,
}

impl Component for Track {
    fn view(&self) -> View {
        let volume = self.volume.as_ref().map(|volume| format!("Volume {}", volume.get()));
        row((
            text(&self.name),
            text(self.trouble.as_deref().unwrap_or("Plays")),
            self.badge.clone(),
            text(if self.badge.is_some() { "Has a badge" } else { "Has none" }),
            volume,
            self.plays.map(|plays| format!("Played {plays} times")),
        ))
    }
}

fn track() -> Track {
    Track::new("Friends")
}

#[test]
fn what_can_be_left_out_takes_a_value_or_an_option_of_it() {
    let trouble = String::from("The file is gone");
    let is_said = [
        track().trouble("The file is gone"),
        track().trouble(&trouble),
        track().trouble(Some("The file is gone")),
        track().trouble(Some(&trouble)),
        track().trouble(Some(trouble.clone())),
        track().trouble(trouble),
    ];
    for own in is_said {
        assert!(TestApp::component(own).sees("The file is gone"));
    }
    assert!(TestApp::component(track().trouble(None::<String>)).sees("Plays"));

    let volume = State::new(0.5);
    let full = track().badge(chip("New")).volume(&volume).plays(3);
    let full = TestApp::component(full);
    assert!(full.sees("New") && full.sees("Has a badge") && full.sees("Volume 0.5"));
    assert!(full.sees("Played 3 times"));

    let nothing: Option<&State<f64>> = None;
    let empty = track().badge(None::<View>).volume(nothing).plays(None::<u32>);
    let empty = TestApp::component(empty);
    assert_eq!(empty.text(), TestApp::component(track()).text());
    assert!(empty.sees("Has none"));
}

// ---- What it begins with -------------------------------------------------------------------------

/// Counts from somewhere.
#[component]
struct Counter {
    start: Option<u32>,
    #[default(start.unwrap_or(1))]
    count: State<u32>,
}

impl Component for Counter {
    fn view(&self) -> View {
        button(format!("Count {}", self.count.get())).on_click(Self::add)
    }
}

impl Counter {
    fn add(&self) {
        self.count.update(|count| *count += 1);
    }
}

#[test]
fn a_state_begins_with_an_input_and_goes_its_own_way() {
    assert!(TestApp::component(Counter::new()).sees("Count 1"));
    let mut counter = TestApp::component(Counter::new().start(5));
    counter.click("Count 5").click("Count 6");
    assert!(counter.sees("Count 7"), "{}", counter.text());
}

/// Says the sum of something that takes long to add up.
#[component]
struct Total {
    numbers: Binding<Vec<u32>>,
    worked: Rc<Cell<u32>>,
    is_open: State<bool>,
    sum: Memo<u32>,
}

impl Component for Total {
    fn view(&self) -> View {
        let sum = self.sum.get(|| {
            self.worked.set(self.worked.get() + 1);
            self.numbers.read(|numbers| numbers.iter().sum())
        });
        let is_open = self.is_open.get();
        column((
            button(if is_open { "Less" } else { "More" }).on_click(Self::flip),
            text(format!("Sum {sum}")),
        ))
    }
}

impl Total {
    fn flip(&self) {
        self.is_open.update(|is_open| *is_open = !*is_open);
    }
}

#[test]
fn a_memo_of_a_component_stays_while_the_component_does() {
    let (numbers, worked) = (State::new(vec![1, 2]), Rc::new(Cell::new(0)));
    let mut sum = TestApp::component(Total::new(&numbers, Rc::clone(&worked)));
    sum.click("More").click("Less");
    assert!(sum.sees("Sum 3"));
    assert_eq!(worked.get(), 1, "worked out once");
    sum.outside(|app| app.addon(|_| numbers.update(|numbers| numbers.push(4))));
    assert!(sum.sees("Sum 7"), "{}", sum.text());
    assert_eq!(worked.get(), 2);
}

// ---- What whoever uses it says of it -------------------------------------------------------------

/// Around a component, saying things of it that are its own.
#[component]
struct Around {}

impl Component for Around {
    fn view(&self) -> View {
        column((Counter::new().into_view().trailing("3"), Counter::new().into_view().grow()))
    }
}

#[test]
fn what_stands_in_a_component_is_its_own() {
    TestApp::component(Around::new()).outside(|app| {
        let [told] = logged(app)[..] else { panic!("said once: {:?}", app.logged()) };
        assert!(told.contains(".trailing(..)"), "{told}");
        assert!(told.contains("does nothing on `Counter::new(..)`"), "{told}");
    });
}
