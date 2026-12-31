//! Parts of a view with inputs, outputs and a state of their own.
#![expect(
    clippy::needless_pass_by_value,
    reason = "a handler takes what the output brings, whether it keeps it or not"
)]

use backspin::contract::message::Level;
use backspin::contract::place::Place;
use backspin::prelude::*;
use backspin::test::{Received, TestApp};

/// A note at a moment of a clip.
#[derive(Clone)]
struct Note {
    id: u32,
    text: String,
}

fn note(id: u32, text: &str) -> Note {
    Note { id, text: text.into() }
}

/// One note. The user can change its words or delete it.
#[component]
struct NoteRow {
    note: Note,
    /// The words as the user left them.
    on_save: Output<String>,
    on_delete: Output,
    is_editing: State<bool>,
    new_text: State<String>,
}

impl Component for NoteRow {
    fn view(&self) -> View {
        let text_now = &self.note.text;
        if self.is_editing.get() {
            row((
                field(&self.new_text).hint(format!("Words of {}", self.note.id)),
                button(format!("Suggest {}", self.note.id)).on_click(Self::suggest),
                button(format!("Save {}", self.note.id)).on_click(Self::save),
            ))
        } else {
            row((
                text(text_now),
                button(format!("Edit {}", self.note.id)).on_click(Self::edit),
                button(format!("Open {}", self.note.id)).on_click(Self::open),
                button(format!("Delete {}", self.note.id)).on_click(&self.on_delete),
            ))
        }
    }
}

impl Sheet for NoteRow {}

impl NoteRow {
    fn edit(&self) {
        self.new_text.set(self.note.text.clone());
        self.is_editing.set(true);
    }

    fn save(&self) {
        self.on_save.send(self.new_text.get());
        self.is_editing.set(false);
    }

    /// Better words, which take a moment.
    async fn suggest(&self) -> Result {
        app::sleep(secs(1)).await?;
        self.new_text.update(|words| words.push_str(", again"));
        Ok(())
    }

    /// The same note in a dialog, which tells this row.
    async fn open(&self) -> Result {
        app::sleep(secs(1)).await?;
        sheet::open("Note", Self::new(self.note.clone()).on_save(Self::saved_in_the_dialog));
        Ok(())
    }

    fn saved_in_the_dialog(&self, text: String) {
        self.on_save.send(text);
        sheet::close();
    }
}

/// The notes of a clip, shown in the ways a view can show parts.
struct Notes {
    all: State<Vec<Note>>,
    has_first: State<bool>,
}

impl Default for Notes {
    fn default() -> Self {
        let all = [note(1, "Smoke late"), note(2, "Hold the ramp"), note(3, "Good call")];
        Self { all: State::new(all.into()), has_first: State::new(false) }
    }
}

impl Addon for Notes {
    fn setup(app: &mut Setup<Self>) {
        app.page("notes", "Notes", Self::notes);
        app.page("lines", "Lines", Self::lines);
        app.page("twice", "Twice", Self::twice);
        app.page("handed-over", "Handed over", Self::handed_over);
        app.page("ids", "Ids", Self::ids);
    }
}

impl Notes {
    fn notes(&self) -> View {
        let row_of = |note: Note| {
            let id = note.id;
            NoteRow::new(note)
                .on_save(Self::change_note.with(id))
                .on_delete(Self::delete_note.with(id))
        };
        column(each(self.all.get(), |note| note.id, row_of))
    }

    fn change_note(&self, id: u32, text: String) {
        self.all.update(|all| {
            let changed = all.iter_mut().filter(|note| note.id == id);
            changed.for_each(|note| note.text.clone_from(&text));
        });
    }

    fn delete_note(&self, id: u32) {
        self.all.update(|all| all.retain(|note| note.id != id));
    }

    /// Each row has a line of its own; the first comes and goes.
    fn lines(&self) -> View {
        let first = self.has_first.get().then(|| NoteRow::new(note(7, "First")));
        column((
            button("First").on_click(Self::flip_first),
            first,
            NoteRow::new(note(8, "Second")),
            NoteRow::new(note(9, "Third")),
        ))
    }

    fn flip_first(&self) {
        self.has_first.update(|has_first| *has_first = !*has_first);
    }

    /// All rows are made by the same line, and nothing says which is which.
    fn twice(&self) -> View {
        let row_of = |note: Note| {
            let id = note.id;
            NoteRow::new(note).on_delete(Self::delete_note.with(id))
        };
        column(self.all.get().into_iter().map(row_of))
    }

    /// The same without a line in this file: the standard library calls `new`.
    fn handed_over(&self) -> View {
        column(self.all.get().into_iter().map(NoteRow::new))
    }

    fn ids(&self) -> View {
        let row_of = |note: Note| {
            let id = note.id;
            NoteRow::new(note).on_delete(Self::delete_note.with(id)).id(id)
        };
        column(self.all.get().into_iter().map(row_of))
    }
}

fn texts(app: &mut TestApp<Notes>) -> Vec<String> {
    app.addon(|notes| notes.all.get().into_iter().map(|note| note.text).collect())
}

fn warnings<T: Addon>(app: &TestApp<T>) -> Vec<&str> {
    let warnings = app.logged().iter().filter(|(level, _)| *level == Level::Warning);
    warnings.map(|(_, text)| text.as_str()).collect()
}

// ---- One alone -----------------------------------------------------------------------------------

/// One that others can use, and what it remembers is nobody's business.
#[component]
pub struct LapCounter {
    laps: State<Vec<Lap>>,
}

#[derive(Clone)]
struct Lap {
    number: usize,
}

impl Component for LapCounter {
    fn view(&self) -> View {
        let laps = self.laps.get();
        let last_lap = laps.last().map(|lap| text(format!("Lap {}", lap.number)));
        column((last_lap, button("Next lap").on_click(Self::add_lap)))
    }
}

impl LapCounter {
    fn add_lap(&self) {
        self.laps.update(|laps| laps.push(Lap { number: laps.len() + 1 }));
    }
}

/// Regression: this was `private type in public interface`, with no word of the field.
#[test]
fn a_public_component_can_remember_a_type_that_is_private() {
    let mut counter = TestApp::component(LapCounter::new());
    counter.click("Next lap").click("Next lap");
    assert!(counter.sees("Lap 2"));
}

#[test]
fn a_component_alone_tells_what_the_user_did_to_it() {
    let (saved, deleted) = (Received::default(), Received::default());
    let row = NoteRow::new(note(1, "Smoke late")).on_save(&saved).on_delete(&deleted);
    let mut row = TestApp::component(row);
    row.click("Edit 1").types("Smoke too late").click("Save 1");
    assert_eq!(saved.all(), ["Smoke too late"]);
    assert!(row.sees("Smoke late"), "the row shows its input, which nobody changed");
    row.click("Delete 1").click("Delete 1");
    assert_eq!(deleted.all(), [(), ()]);
}

#[test]
fn nobody_has_to_listen() {
    let mut row = TestApp::component(NoteRow::new(note(1, "Smoke late")));
    row.click("Edit 1").click("Save 1").click("Delete 1");
    assert!(row.sees("Smoke late"));
}

// ---- Whose state, whose handler ------------------------------------------------------------------

#[test]
fn each_row_keeps_its_own_state_when_one_before_it_goes() {
    let mut app = TestApp::<Notes>::new();
    let mut page = app.page("notes");
    page.click("Edit 2").types("Hold it");
    page.outside(|app| app.addon(|notes| notes.delete_note(1)));
    assert!(page.sees("Good call") && !page.sees("Smoke late"));
    page.click("Save 2");
    assert_eq!(texts(&mut app), ["Hold it", "Good call"]);
}

#[test]
fn a_part_that_comes_and_goes_changes_nothing_for_those_after_it() {
    let mut app = TestApp::<Notes>::new();
    let mut page = app.page("lines");
    page.click("Edit 9").types("Mine");
    page.click("First");
    assert!(page.sees("First") && page.sees("Second"));
    page.click("Suggest 9").click("Edit 7").click("First");
    page.outside(|app| app.passes(secs(1)));
    assert!(page.sees("Mine, again"), "{}", page.text());
    page.click("First");
    page.node("Edit 7");
    assert_eq!(warnings(&app), [""; 0], "two lines are two places");
}

#[test]
fn a_handler_that_waited_goes_on_in_the_row_it_began_in() {
    let mut app = TestApp::<Notes>::new();
    let mut page = app.page("notes");
    page.click("Edit 2").click("Suggest 2").click("Edit 3").click("Delete 1");
    page.outside(|app| app.passes(secs(1)));
    page.click("Save 2").click("Save 3");
    assert_eq!(texts(&mut app), ["Hold the ramp, again", "Good call"]);
}

#[test]
fn a_row_that_is_gone_when_its_handler_goes_on_harms_nobody() {
    let mut app = TestApp::<Notes>::new();
    let mut page = app.page("notes");
    page.click("Edit 2").click("Suggest 2").click("Edit 3");
    page.outside(|app| app.addon(|notes| notes.delete_note(2)));
    page.outside(|app| app.passes(secs(1)));
    page.click("Save 3");
    assert_eq!(texts(&mut app), ["Smoke late", "Good call"]);
}

/// The dialog is made by the same type as the row that opens it: the output has to remember which.
#[test]
fn an_output_made_in_a_handler_leads_to_whoever_made_it() {
    let mut app = TestApp::<Notes>::new();
    app.page("notes").click("Open 2").outside(|app| app.passes(secs(1)));
    app.sheet().click("Edit 2").types("Hold it").click("Save 2");
    assert_eq!(texts(&mut app), ["Smoke late", "Hold it", "Good call"]);
}

// ---- Several of the same line --------------------------------------------------------------------

#[test]
fn several_of_one_line_are_told_apart_by_their_order_and_the_author_hears_of_it() {
    let mut app = TestApp::<Notes>::new();
    let mut page = app.page("twice");
    page.click("Edit 2").types("Hold it");
    page.node("Edit 1");
    page.node("Edit 3");
    let [told] = warnings(&app)[..] else { panic!("said once: {:?}", app.logged()) };
    assert!(told.contains("components.rs:"), "{told}");
    assert!(told.ends_with("use `each(..)` or `.id(..)`"), "{told}");
}

#[test]
fn a_component_that_another_function_makes_is_named_by_how_it_was_handed_over() {
    let mut app = TestApp::<Notes>::new();
    app.page("handed-over").node("Edit 3");
    let [told] = warnings(&app)[..] else { panic!("said once: {:?}", app.logged()) };
    assert!(told.contains("handed over as `NoteRow::new`"), "{told}");
    assert!(!told.contains("function.rs"), "{told}");
}

/// Says a player's name and hears a click on it.
#[component]
struct PlayerName {
    name: String,
    on_open: Output<String>,
}

impl Component for PlayerName {
    fn view(&self) -> View {
        button(&self.name).on_click(Self::open)
    }
}

impl PlayerName {
    fn open(&self) {
        self.on_open.send(self.name.clone());
    }
}

/// Everybody in a match.
#[component]
struct Players {
    names: Vec<String>,
    on_open: Output<String>,
}

impl Component for Players {
    fn view(&self) -> View {
        row(self.names.iter().map(|name| PlayerName::new(name).on_open(&self.on_open)))
    }
}

#[test]
fn several_that_remember_nothing_need_no_id() {
    let opened = Received::default();
    let mut players = TestApp::component(Players::new(["Ana", "Ben"]).on_open(&opened));
    players.click("Ben").click("Ana");
    assert_eq!(opened.all(), ["Ben", "Ana"]);
    players.outside(|app| assert_eq!(warnings(app), [""; 0]));
}

#[test]
fn an_id_says_which_is_which() {
    let mut app = TestApp::<Notes>::new();
    let mut page = app.page("ids");
    page.click("Edit 2").types("Hold it").click("Delete 1");
    page.node("Save 2");
    page.node("Edit 3");
    assert_eq!(warnings(&app), [""; 0]);
}

// ---- What it does while it is shown --------------------------------------------------------------

/// Counts the seconds it is shown.
#[component]
struct Clock {
    seconds: Binding<u32>,
    title: String,
}

impl Component for Clock {
    fn view(&self) -> View {
        text(format!("{}: {}", self.title, self.seconds.get()))
    }

    async fn run(&self) -> Result {
        loop {
            app::sleep(secs(1)).await?;
            self.seconds.set(self.seconds.get() + 1);
        }
    }
}

#[derive(Default)]
struct Match {
    seconds: State<u32>,
    is_over: State<bool>,
}

impl Addon for Match {
    fn setup(app: &mut Setup<Self>) {
        app.page("match", "Match", Self::page);
    }
}

impl Match {
    fn page(&self) -> View {
        column((
            (!self.is_over.get()).then(|| Clock::new(&self.seconds, "Played")),
            button("End").on_click(Self::end),
        ))
    }

    fn end(&self) {
        self.is_over.set(true);
    }
}

#[test]
fn what_a_component_does_ends_when_it_is_gone() {
    let mut app = TestApp::<Match>::new();
    let mut page = app.page("match");
    page.outside(|app| app.passes(secs(3)));
    assert!(page.sees("Played: 3"), "drawn anew it is the same one, which counts once");
    page.click("End").outside(|app| app.passes(secs(3)));
    assert_eq!(app.addon(|game| game.seconds.get()), 3);
    assert!(!app.holds(|_| true), "nothing of it is on its way");
}

#[test]
fn it_ends_with_the_view_too_and_begins_anew_with_the_next() {
    let mut app = TestApp::<Match>::new();
    app.page("match").outside(|app| app.passes(secs(2)));
    app.leaves(&Place::Page);
    app.passes(secs(2));
    assert_eq!(app.addon(|game| game.seconds.get()), 2);
    app.page("match").outside(|app| app.passes(secs(2)));
    assert_eq!(app.addon(|game| game.seconds.get()), 4);
}

// ---- What goes in and what comes out -------------------------------------------------------------

/// A box with a title that folds what is in it away.
#[component]
struct Folder {
    title: String,
    is_open: Binding<bool>,
    children: Vec<View>,
    #[default("Nothing in it")]
    placeholder: String,
    #[default(title.len())]
    letters: State<usize>,
    icon: Option<Icon>,
}

impl Component for Folder {
    fn view(&self) -> View {
        let title = format!("{} ({})", self.title, self.letters.get());
        let is_empty = self.children.is_empty();
        column((
            button(title).on_click(Self::flip),
            self.icon.clone().map(icon),
            self.is_open.get().then(|| column(&self.children)),
            is_empty.then(|| text(&self.placeholder)),
        ))
    }
}

impl Folder {
    fn flip(&self) {
        self.is_open.set(!self.is_open.get());
    }
}

/// The notes of one player: a component of components, which hands on what they tell it.
#[component]
struct NotesOf {
    player: String,
    notes: Vec<Note>,
    on_save: Output<String>,
    on_delete: Output<u32>,
    is_open: State<bool>,
}

impl Component for NotesOf {
    fn view(&self) -> View {
        let row_of = |note: Note| {
            let id = note.id;
            NoteRow::new(note).on_save(&self.on_save).on_delete(Self::delete.with(id))
        };
        let rows = each(self.notes.clone(), |note| note.id, row_of);
        Folder::new(&self.player, &self.is_open, rows).into_view()
    }
}

impl NotesOf {
    fn delete(&self, id: u32) {
        self.on_delete.send(id);
    }
}

/// A row as a function: whoever makes it says who hears of a delete.
fn plain_row(note: &Note, on_delete: Output) -> View {
    let is_open = local("is_open", false);
    let more = is_open.clone();
    row((
        text(&note.text),
        is_open.get().then(|| text(format!("Open {}", note.id))),
        button(format!("More {}", note.id)).on_click(move || more.set(true)),
        button(format!("Delete {}", note.id)).on_click(on_delete),
    ))
}

/// Hands on what it is given, as a function in a function does.
fn framed_row(note: &Note, on_delete: Output) -> View {
    card(plain_row(note, on_delete))
}

/// The same rows of functions, in a component that tells what they tell.
#[component]
struct PlainNotes {
    notes: Vec<Note>,
    on_delete: Output<u32>,
    is_each: bool,
}

impl Component for PlainNotes {
    fn view(&self) -> View {
        let row_of = |note: &Note| framed_row(note, Output::to(Self::delete.with(note.id)));
        if self.is_each {
            column(each(&self.notes, |note| note.id, row_of))
        } else {
            column(self.notes.iter().map(row_of))
        }
    }
}

impl PlainNotes {
    fn delete(&self, id: u32) {
        self.on_delete.send(id);
    }
}

#[test]
fn a_function_takes_an_output_and_hands_it_on() {
    let deleted = Received::default();
    let notes = vec![note(4, "Smoke late"), note(5, "Good call")];
    let mut notes = TestApp::component(PlainNotes::new(notes, true).on_delete(&deleted));
    notes.click("Delete 5").click("More 4");
    assert_eq!(deleted.all(), [5]);
    assert!(notes.sees("Open 4") && !notes.sees("Open 5"));
    notes.outside(|app| assert_eq!(warnings(app), [""; 0]));
}

#[test]
fn a_function_that_remembers_and_stands_twice_is_told_to_the_author() {
    let notes = vec![note(4, "Smoke late"), note(5, "Good call")];
    let mut notes = TestApp::component(PlainNotes::new(notes, false));
    notes.click("More 4");
    assert!(notes.sees("Open 4") && notes.sees("Open 5"), "both have the same value");
    notes.outside(|app| {
        let [told] = warnings(app)[..] else { panic!("said once: {:?}", app.logged()) };
        assert!(told.starts_with("`local(\"is_open\", ..)`"), "{told}");
        assert!(told.contains("components.rs:"), "{told}");
    });
}

#[test]
fn a_component_takes_children_and_changes_a_value_of_whoever_uses_it() {
    let is_open = State::new(false);
    let mut folder = TestApp::component(Folder::new("Ana", &is_open, text("Smoke late")));
    assert!(!folder.sees("Smoke late"));
    folder.click("Ana (3)");
    assert!(folder.sees("Smoke late") && is_open.get());
}

#[test]
fn what_can_be_left_out_has_a_method_with_its_name() {
    let is_open = State::new(true);
    let folder = TestApp::component(Folder::new("Ana", &is_open, ()));
    assert!(folder.sees("Nothing in it"));
    let folder = Folder::new("Ana", &is_open, ()).placeholder("No notes").icon(Icon::STAR);
    assert!(TestApp::component(folder).sees("No notes"));
}

#[test]
fn a_component_hands_on_what_one_inside_it_tells() {
    let (saved, deleted) = (Received::default(), Received::default());
    let notes = vec![note(4, "Smoke late"), note(5, "Good call")];
    let notes = NotesOf::new("Ana", notes).on_save(&saved).on_delete(&deleted);
    let mut notes = TestApp::component(notes);
    notes.click("Ana (3)").click("Edit 5").types("Good").click("Save 5").click("Delete 4");
    assert_eq!(saved.all(), ["Good"]);
    assert_eq!(deleted.all(), [4]);
}

/// Words for a note. A state is called like something the note has, and a macro looks at two inputs.
#[component]
struct EditNote {
    note: Note,
    #[default("Note")]
    title: String,
    #[default(note.text.clone())]
    text: State<String>,
    #[default(format!("{title} {}", note.id))]
    heading: State<String>,
}

impl Component for EditNote {
    fn view(&self) -> View {
        column((text(self.heading.get()), field(&self.text).named("Words")))
    }
}

/// Regression: `text` of `note.text` was taken for the state of that name, which did not build.
#[test]
fn a_default_names_the_inputs_and_not_what_they_have() {
    let edit = || EditNote::new(note(4, "Smoke late"));
    let edited = TestApp::component(edit());
    assert!(edited.sees("Note 4") && edited.sees("Smoke late"), "{}", edited.text());

    let is_open = State::new(true);
    let folder = Folder::new("Ana", &is_open, edit().title("About"));
    let folder = TestApp::component(folder);
    assert!(folder.sees("About 4") && folder.sees("Smoke late"), "{}", folder.text());
}

// ---- One in the other, again and again -----------------------------------------------------------

/// An answer to a note, with the answers to it.
#[component]
struct Answer {
    levels_below: u32,
    on_delete: Output<u32>,
    is_open: State<bool>,
}

impl Component for Answer {
    fn view(&self) -> View {
        let below = self.levels_below.checked_sub(1);
        column((
            button(format!("Delete {}", self.levels_below)).on_click(Self::delete),
            self.is_open.get().then(|| text("Open")),
            below.map(|levels| Self::new(levels).on_delete(&self.on_delete)),
        ))
    }
}

impl Answer {
    fn delete(&self) {
        self.on_delete.send(self.levels_below);
    }
}

/// An add-on's stack has 128 KiB. This one has more, as a test is built without any optimisation.
#[test]
fn sixty_components_in_each_other_need_little_stack_and_the_last_one_is_heard() {
    let draw = || {
        let deleted = Received::default();
        let mut first = TestApp::component(Answer::new(60).on_delete(&deleted));
        first.click("Delete 0");
        assert_eq!(deleted.all(), [0]);
    };
    let thread = std::thread::Builder::new().stack_size(1 << 20).spawn(draw);
    thread.expect("a thread").join().expect("it is drawn");
}

// ---- Mistakes ------------------------------------------------------------------------------------

/// Tells something before the user did anything.
#[component]
struct Hasty {
    on_look: Output,
    count: State<u32>,
}

impl Component for Hasty {
    fn view(&self) -> View {
        self.on_look.send(());
        self.count.set(1);
        text("Here")
    }
}

#[test]
fn a_view_that_is_being_drawn_tells_nobody() {
    let looked = Received::default();
    let mut hasty = TestApp::component(Hasty::new().on_look(&looked));
    assert!(hasty.sees("Here"));
    assert_eq!(looked.all(), [(); 0]);
    let mut said = Vec::new();
    hasty.outside(|app| said = app.logged().iter().map(|(_, text)| text.clone()).collect());
    let [output, state] = &said[..] else { panic!("{said:?}") };
    let rest = "while it was being drawn. A view only reads: do it in a handler.";
    assert!(output.contains("sent an `Output`") && output.ends_with(rest), "{output}");
    assert!(state.ends_with(rest), "{state}");
}
