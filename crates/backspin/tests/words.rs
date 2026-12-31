//! The languages of an add-on. The words are the SDK's own: what a test says with `t!` stands in
//! the files beside this folder.

use backspin::prelude::*;
use backspin::test::{TestApp, clip};
use backspin::words::{self, Value};

const TODAY: Text = text!("month.december");

#[derive(Default)]
struct Diary {
    month: State<Option<Text>>,
}

impl Addon for Diary {
    fn setup(app: &mut Setup<Self>) {
        app.page("diary", t!("month.may"), Self::page);
        app.wall("cs2", "By day", |_, clip| Some(clip.created.day()), Self::heading);
    }

    fn started(&self) {
        self.month.set(Some(TODAY));
    }
}

impl Diary {
    fn page(&self) -> View {
        column((
            text(self.month.get().map_or("", Text::get)),
            text(t!("http.answered", host = "example.com", status = 1234)),
            text(app::now().when()),
        ))
    }

    #[expect(clippy::unused_self, reason = "a wall asks the add-on for its headings")]
    fn heading(&self, clips: &[&Clip]) -> Heading {
        Heading::new(clips[0].created.day().name()).line(words::decimal(1234.5, 1))
    }
}

#[test]
fn what_is_shown_follows_the_language_and_what_is_kept_has_none() {
    let mut app = TestApp::<Diary>::new();
    app.clip(clip("cs2"));
    let page = app.page("diary").tree().clone();
    assert_eq!(page.words(), ["December", "example.com answered 1234", "Today 22:13"]);
    let wall = app.wall("cs2");
    let day = wall[0].key.clone();
    assert_eq!((day.as_str(), wall[0].heading.line.as_str()), ("2023-11-14", "1,234.5"));

    assert_eq!(message!("http.answered"), "{host} answered {status}", "for the app to fill");

    app.speaks("de");
    let page = app.page("diary");
    assert!(page.sees("Dezember") && page.sees("example.com hat mit 1234 geantwortet"));
    assert!(page.sees("Heute 22:13"));
    let wall = app.wall("cs2");
    assert_eq!(wall[0].heading.title, "Dienstag, 14. November");
    assert_eq!((&wall[0].key, wall[0].heading.line.as_str()), (&day, "1.234,5"));

    app.speaks("es");
    assert_eq!(app.wall("cs2")[0].heading.title, "Martes, 14 de noviembre");
    app.addon(|_| assert_eq!(words::in_english(|| TODAY.get()), "December"));

    app.speaks("pl");
    assert!(app.page("diary").sees("Today 22:13"), "a language nobody wrote is English");
}

/// A message only looks at its values, as `format!` does, and takes one that is worked out there.
#[test]
fn a_message_takes_what_is_worked_out_and_leaves_the_rest_to_its_owner() {
    let (month, day) = ("May".to_owned(), 3);
    assert_eq!(t!("day.short", day = day + 1, month), "4 May");
    assert_eq!(t!("day.short", day, month = &month), "3 May");
}

#[test]
fn every_language_has_every_word_of_the_sdk() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let read = |tag: &str| {
        std::fs::read_to_string(folder.join("locales").join(format!("{tag}.json"))).unwrap()
    };
    let files = ["en", "de", "es"].map(|tag| (tag, read(tag)));
    let files = files.each_ref().map(|(tag, text)| (*tag, text.as_str()));
    let (calls, _) = backspin_words::check::sources(&folder.join("src")).unwrap();
    let forms = |tag: &str, by| Some(backspin_words::rules::forms(tag, by).to_vec());
    let faults = backspin_words::check::faults(&files, &calls, &forms, &|_| false);
    assert!(faults.is_empty(), "{}", faults.join("\n"));
    assert_eq!(Value::from(TODAY), Value::from(TODAY));
}
