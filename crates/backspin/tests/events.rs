//! Every event of a view takes the same: a method with or without what it brings, also `async`, one
//! that has a value already, a closure, an output.
#![expect(
    clippy::needless_pass_by_value,
    reason = "a handler takes what the event brings, whether it keeps it or not"
)]

use backspin::contract::view::{On, Value};
use backspin::prelude::*;
use backspin::test::TestApp;

#[derive(Default)]
struct Coach {
    heard: State<Vec<String>>,
}

impl Addon for Coach {
    fn setup(app: &mut Setup<Self>) {
        app.page("fields", "Fields", Self::fields);
        app.page("others", "Others", Self::others);
    }
}

impl Coach {
    fn fields(&self) -> View {
        let search = || field(&State::new(String::new()));
        let (heard, typed) = (self.heard.clone(), self.heard.clone());
        column((
            search().hint("method").on_change(Self::typed),
            search().hint("without the value").on_change(Self::clicked),
            search().hint("async").on_change(Self::typed_slowly),
            search().hint("with a value").on_change(Self::typed_in.with("name")),
            search().hint("closure").on_change(move |text: String| say(&typed, text)),
            search().hint("closure without it").on_change(move || say(&heard, "closure")),
            search().hint("output").on_change(Output::to(Self::typed)),
        ))
    }

    /// Events of other kinds, each with a closure or a method that does not want its value.
    fn others(&self) -> View {
        let (stars, words) = (self.heard.clone(), self.heard.clone());
        column((
            chip("Smoke").on_remove(Self::clicked),
            tokens(["Ace"]).on_remove(move |tag: String| say(&words, tag)),
            slider(&State::new(0.0), 0.0..=5.0)
                .hint("Stars")
                .on_change(move |count: f64| say(&stars, count)),
            text("Account").on_arrive(Self::opened).on_return(Self::came_back),
        ))
    }

    fn opened(&self) {
        say(&self.heard, "opened");
    }

    fn came_back(&self) {
        say(&self.heard, "came back");
    }

    fn typed(&self, text: String) {
        say(&self.heard, text);
    }

    async fn typed_slowly(&self, text: String) -> Result {
        app::sleep(secs(1)).await?;
        say(&self.heard, format!("{text}, a second later"));
        Ok(())
    }

    fn typed_in(&self, name: &str, text: String) {
        say(&self.heard, format!("{name}: {text}"));
    }

    fn clicked(&self) {
        say(&self.heard, "something");
    }
}

fn say(heard: &State<Vec<String>>, words: impl ToString) {
    heard.update(|heard| heard.push(words.to_string()));
}

fn heard(app: &mut TestApp<Coach>) -> Vec<String> {
    app.addon(|coach| coach.heard.take())
}

#[test]
fn an_event_takes_every_kind_of_handler() {
    let mut app = TestApp::<Coach>::new();
    for (name, says) in [
        ("method", "Ace"),
        ("without the value", "something"),
        ("async", "Ace, a second later"),
        ("with a value", "name: Ace"),
        ("closure", "Ace"),
        ("closure without it", "closure"),
        ("output", "Ace"),
    ] {
        app.page("fields").types_in(name, "Ace");
        app.passes(secs(1));
        assert_eq!(heard(&mut app), [says], "{name}");
    }
}

#[test]
fn what_an_event_brings_can_be_left_out_everywhere() {
    let mut app = TestApp::<Coach>::new();
    let mut page = app.page("others");
    page.does("Smoke", On::Remove, Value::None);
    page.does("Ace", On::Remove, Value::Text("Ace".into()));
    page.set("Stars", Value::Number(3.0));
    assert_eq!(heard(&mut app), ["something", "Ace", "3"]);
}

#[test]
fn the_first_look_at_a_view_and_a_return_to_it_are_two_events() {
    let mut app = TestApp::<Coach>::new();
    app.page("others").does("Account", On::Arrive, Value::Bool(true));
    assert_eq!(heard(&mut app), ["opened"]);
    app.page("others").does("Account", On::Arrive, Value::Bool(false));
    assert_eq!(heard(&mut app), ["came back"]);
}
