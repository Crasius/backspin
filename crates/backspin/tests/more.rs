//! What an add-on keeps by a key, what it hears of itself, and the menus it makes for clips.

#![expect(
    clippy::unused_self,
    clippy::needless_pass_by_value,
    reason = "handlers and views are methods that take what they are handed, as in any add-on"
)]

use backspin::prelude::*;
use backspin::test::{TestApp, clip};

#[data]
#[derive(Default)]
struct Note {
    text: String,
}

/// What a clip was saved in.
#[fact]
struct Played {
    map: String,
}

#[derive(Settings)]
struct Prefs {
    /// Loud
    loud: bool,
}

#[derive(Default)]
struct Notebook {
    notes: SavedMap<Note>,
    heard: State<Vec<String>>,
    drawn: std::cell::Cell<u32>,
}

impl Addon for Notebook {
    fn setup(app: &mut Setup<Self>) {
        app.look(Theme::dark([("frame", "#0a1420"), ("accent", "#c8aa6e")]));
        app.settings::<Prefs>();
        app.page("mirage", "Mirage", Self::mirage).when(Self::has_mirage);
        app.clip_entries("Note", Self::entries).one_clip();
        app.clip_menu("Forget", Self::forget)
            .changes_clip()
            .for_many(|count| format!("Forget {count} clips"))
            .in_selection_bar("Forget", "Forget them", |count| match count {
                1 => "Forget the clip".to_owned(),
                _ => format!("Forget the {count} clips"),
            });
        app.wall("cs2", "By map", Self::map_of, Self::over);
        app.page("nuke", "Nuke", Self::nuke);
        app.on(Self::starts);
        app.on(Self::settings_changed);
        app.may(Permission::Game, "to say what was played");
    }
}

impl Notebook {
    fn mirage(&self) -> View {
        self.drawn.set(self.drawn.get() + 1);
        text(self.notes.get("mirage").map_or("nothing".to_owned(), |note| note.text))
    }

    fn nuke(&self) -> View {
        let note = self.notes.get("nuke").map_or("nothing".to_owned(), |own| own.text);
        column((text(note), button("More").on_click(Self::more)))
    }

    fn more(&self) {
        self.notes.update("nuke", |note| note.text.push('!'));
        assert!(self.notes.get("nuke").is_some_and(|own| own.text.ends_with('!')), "at once");
    }

    fn has_mirage(&self) -> bool {
        self.notes.get("mirage").is_some()
    }

    fn map_of(&self, clip: &Clip) -> Option<String> {
        clip.fact::<Played>().map(|own| own.map)
    }

    fn over(&self, clips: &[&Clip]) -> Heading {
        Heading::new("Mirage").line(format!("{} clips", clips.len()))
    }

    fn entries(&self, clips: &[Clip]) -> Vec<Entry> {
        let one = clips.first().and_then(ClipExt::fact::<Played>);
        one.map(|own| entry(format!("Note on {}", own.map), Self::write.with(own.map)))
            .into_iter()
            .collect()
    }

    fn forget(&self, clips: Vec<Clip>) {
        self.heard.update(|heard| heard.push(format!("{} forgotten", clips.len())));
    }

    fn write(&self, map: String) {
        self.notes.set(&map, &Note { text: format!("about {map}") });
    }

    fn starts(&self, _: Started) {
        self.heard.update(|heard| heard.push("started".to_owned()));
    }

    fn settings_changed(&self, _: SettingsChanged) {
        self.heard.update(|heard| heard.push(format!("loud: {}", settings::<Prefs>().loud)));
    }
}

#[test]
fn a_view_is_drawn_again_when_the_value_of_its_key_changes_and_not_for_another() {
    let mut app = TestApp::<Notebook>::new();
    assert!(app.page("mirage").sees("nothing"));
    app.addon(|own| own.write("nuke".to_owned()));
    app.addon(|own| assert_eq!(own.drawn.get(), 1, "another key's value is nothing to it"));
    app.addon(|own| own.write("mirage".to_owned()));
    assert!(app.page("mirage").sees("about mirage"));
    app.addon(|own| own.notes.remove("mirage"));
    assert!(app.page("mirage").sees("nothing"));
    let mut app = app.started_again();
    assert!(app.page("mirage").sees("nothing"), "what is removed is gone from the disk");
}

#[test]
fn a_view_shows_what_a_click_kept_under_a_key_in_the_same_turn() {
    let mut app = TestApp::<Notebook>::new();
    let mut page = app.page("nuke");
    page.click("More");
    assert!(page.sees("!"));
    page.click("More");
    assert!(page.sees("!!"));
}

#[test]
fn an_entry_made_for_a_clip_does_its_work_with_what_the_recorder_wrote_on_it() {
    let mut app = TestApp::<Notebook>::new();
    let plain = app.clip(clip("cs2"));
    app.addon(|_| recorder::now(&Played { map: "mirage".to_owned() }));
    let played = app.saves_clip(clip("cs2"));
    app.pick_entry("Note on mirage", [played]);
    app.addon(|own| assert_eq!(own.notes.get("mirage").unwrap().text, "about mirage"));
    assert!(app.clip_now(plain).facts.is_empty(), "a clip from before is left alone");
}

#[test]
fn it_hears_that_it_starts_and_that_its_settings_changed() {
    let mut app = TestApp::<Notebook>::new();
    app.settings(&Prefs { loud: true });
    app.addon(|own| assert_eq!(own.heard.get(), ["started", "loud: true"]));
    assert!(app.setup().listens.is_empty(), "the host has nothing to tell it");
}

#[test]
fn a_heading_is_about_the_clips_that_stand_under_it() {
    let mut app = TestApp::<Notebook>::new();
    app.addon(|_| recorder::now(&Played { map: "mirage".to_owned() }));
    let clips: Vec<ClipId> = (0..3).map(|_| app.saves_clip(clip("cs2"))).collect();
    assert_eq!(app.wall("cs2")[0].heading.line, "3 clips");
    let part = app.wall_part([clips[0], clips[2]]);
    assert_eq!((part.len(), part[0].heading.line.as_str()), (1, "2 clips"));
}

#[test]
fn the_colours_of_its_own_pages_stand_in_the_package() {
    let app = TestApp::<Notebook>::new();
    let setup = app.setup();
    let look = setup.look.expect("a look");
    assert_eq!(look.dark["accent"], "#c8aa6e");
    assert!(look.light.is_empty(), "the light half stays the app's");
    assert!(setup.theme.is_none(), "nothing the user could pick for the whole app");
}

#[test]
fn a_page_is_there_once_it_has_something_to_show() {
    let mut app = TestApp::<Notebook>::new();
    assert!(!app.has_page("mirage"));
    let note = Note { text: "smoke the window".to_owned() };
    app.addon(|own| own.notes.set("mirage", &note));
    assert!(app.has_page("mirage"));
    app.addon(|own| assert_eq!(own.drawn.get(), 0, "the page itself is not drawn for that"));
}

#[test]
fn an_entry_for_a_selection_has_its_words_with_the_place_of_the_count() {
    let setup = TestApp::<Notebook>::new().setup();
    let of = |title: &str| setup.contributions.iter().find(|own| own.title == title).unwrap();
    assert!(of("Note").one_clip);
    let forget = of("Forget");
    assert!(forget.changes_clip && !forget.one_clip);
    assert_eq!(forget.title_of_many, "Forget {count} clips");
    let button = forget.in_selection_bar.as_ref().unwrap();
    assert_eq!(button.name_of_one, "Forget the clip");
    assert_eq!(button.name_of_many, "Forget the {count} clips");
}
