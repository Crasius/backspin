//! The examples of `design.md`.

use backspin::prelude::*;
use backspin::test::{Place, Received, TestApp, clip};

type Id = u32;

#[data]
struct Match {
    id: Id,
    champion: String,
    is_won: bool,
    day: String,
}

#[derive(Default)]
struct Matches {
    matches: State<Vec<Match>>,
    gain: State<f64>,
    stars: State<f64>,
    mode: State<usize>,
    is_open: State<bool>,
    picked: State<Vec<Id>>,
    color: State<[f64; 2]>,
}

impl Addon for Matches {
    fn setup(app: &mut Setup<Self>) {
        app.page("matches", "Matches", Self::page);
        app.page("words", "Words", Self::words);
        app.page("dropped", "Dropped", Self::dropped);
        app.page("week", "Week", Self::week);
    }
}

impl Matches {
    fn page(&self) -> View {
        column(each(self.matches.get(), |own| own.id, |own| self.card(&own)))
    }

    fn card(&self, own: &Match) -> View {
        row((
            picture(letters(&own.champion)).size(40.0),
            label(&own.champion).grow(),
            button("Play").hidden().when(within("match", Hover | FocusWithin), Painted::shown),
        ))
        .group("match")
        .pad(Space::Medium)
        .corners(Corners::Card)
        .fill(Color::Surface)
        .edge(1.0, Color::Line)
        .when(own.is_won, |look| look.edge(1.0, Tone::Good))
        .when(Hover, |look| look.fill(Color::HOVER))
        .when(Pressed, |look| look.scale(0.99))
        .when(narrow(420.0), |look| look.pad(Space::Small))
        .eases(120)
        .on_click(Self::open.with(own.id))
    }

    fn dashboard(&self) -> View {
        grid(1, self.cards()).cells_from(280.0).gap(Space::Medium)
    }

    fn cards(&self) -> Vec<View> {
        vec![stat(14, "Kills"), stat(6, "Deaths")]
    }

    fn beside(&self) -> View {
        column((self.list(), self.details()))
            .when(wide(760.0), |own| own.across().gap(Space::Large))
    }

    fn list(&self) -> View {
        text("list").width(share(0.4))
    }

    fn details(&self) -> View {
        text("details").grow()
    }

    fn cover(&self) -> View {
        stack((
            picture(asset("pictures/map.png")).width(share(1.0)),
            chip("Ace").at(1.0, 0.0).shift(-8.0, 8.0),
            title("Mirage").at(0.0, 1.0).shift(12.0, -12.0),
        ))
        .ratio(16.0 / 9.0)
        .corners(Corners::Card)
        .cuts()
    }

    fn more(&self) -> View {
        let more = flag("more");
        column((
            button("Details").on_click(more.flip()),
            self.details().when(more.is_off(), Roomed::gone).eases(160),
        ))
    }

    fn pulse(&self) -> View {
        let beat = clock("beat", millis(1200)).repeats();
        icon(Icon::RECORD).opacity(beat.over(1.0, 0.3))
    }

    fn clicks(&self, own: &Match) -> View {
        self.card(own)
            .on(Click, Self::open.with(own.id))
            .on(Click.ctrl(), Self::add.with(own.id))
            .on(Click.middle(), Self::queue.with(own.id))
            .on(DoubleClick, Self::rename.with(own.id))
            .on(Key::DELETE, Self::remove.with(own.id))
    }

    fn strip(&self) -> View {
        drawing(Drawing::new(600.0, 40.0)).on(Drag, Self::scrub).on(Wheel.ctrl(), Self::zoom)
    }

    fn scrub(&self, hand: HandAt) {
        if hand.phase == Phase::End {
            info(format!("from {} to {}", hand.from[0], hand.at[0]));
        }
    }

    fn filter(&self) -> View {
        let open = flag("filter").of(&self.is_open);
        button("Filter").opens(&open, self.list()).on_click(open.flip())
    }

    fn stars(&self) -> View<f64> {
        range("How good was it?", &self.stars, 0.0..=5.0).step(1.0).by(Turn::Cells(5)).face(|at| {
            let star = |own: u8| {
                let is_on = at.at_least(own);
                icon(Icon::STAR).ink(Color::Faint).when(is_on, |own| own.ink(Tone::Warning))
            };
            row((1..=5).map(star).collect::<Vec<_>>())
        })
    }

    fn modes(&self) -> View {
        let one = |(at, name): (usize, &'static str)| {
            let tile = label(name)
                .pad(Space::Medium)
                .corners(Corners::Card)
                .edge(1.0, Color::Line)
                .when(Checked, |own| own.edge(2.0, Tone::Accent));
            pickable(name, self.mode.get() == at, tile).on_click(Self::pick.with(at))
        };
        walk(
            Walk::Across,
            row(["Fast", "Good"].into_iter().enumerate().map(one).collect::<Vec<_>>()),
        )
    }

    fn map(&self) -> View {
        drawing(Drawing::new(200.0, 200.0)).area("a", |own| {
            own.polygon([[20.0, 20.0], [90.0, 24.0], [80.0, 90.0]])
                .fill(Color::Tone(Tone::Accent).faded(0.2))
                .when(Hover, |own| own.fill(Color::Tone(Tone::Accent).faded(0.4)))
                .named("Site A, 14 kills")
                .on_click(Self::site.with("a"))
        })
    }

    fn crosshair(&self, days: Vec<String>, kills: Vec<f32>) -> View {
        let over = pointer("kills").steps(days.len());
        stack((
            kit::spark(kills),
            divider().at(over.x().over(0.0, 1.0), 0.0),
            text(over.names(days)).at(0.0, 0.0),
        ))
        .group("kills")
        .named("Kills a day")
    }

    fn week(&self) -> View {
        let day = |name: &'static str| {
            let all = self.matches.get().into_iter().filter(|own| own.day == name);
            column((title(name), each(all, |own| own.id, |own| self.movable(&own))))
                .takes_items(format!("Move to {name}"), Self::moved_to.with(name))
                .when(DropOver, |own| own.fill(Color::HOVER))
        };
        row((day("Saturday"), day("Sunday")))
    }

    fn movable(&self, own: &Match) -> View {
        card(label(&own.champion))
            .drags(own.id)
            .drags_with(self.picked.get())
            .drags_as(chip(&own.champion))
            .takes_order("Move here", Self::moved_beside.with(own.id))
    }

    /// Each word of the tables, as it stands there.
    fn words(&self) -> View {
        let looks = column((
            card("one")
                .fill(Tone::Good)
                .edge(1.0, Color::Line)
                .corners(8.0)
                .raised()
                .ink(Tone::Bad),
            card("two")
                .fill(Fill::along(90.0, [Color::Surface, Color::HOVER]))
                .edge(Sides::bottom(1.0), Color::Line)
                .corners(Corners::Control)
                .floating(),
            card("three").fill([Fill::from(Color::Surface), Fill::from(Tone::Good)]),
            card("four")
                .fill(Fill::around([0.5, 0.5], 1.0, [Tone::Good, Tone::Bad]))
                .corners(Corners::Round),
            card("five").fill(Color::Tone(Tone::Accent).faded(0.2)).opacity(0.5).scale(0.9),
            card("six").turn(3.0).shift(1.0, 2.0).cuts().part(0.0, 0.0, 0.5, 1.0),
            text("seven").letters(Letters::default().size(20.0).weight(600).spacing(-0.02)),
        ));
        let states = card("states")
            .when(Hover | Pressed | Focus | FocusSeen | FocusWithin, |own| own.opacity(0.9))
            .when(Dragged | CanDrop | DropOver | DropRefused, |own| own.opacity(0.9))
            .when(Checked | Mixed | Open | Empty | Renaming | Unsent, |own| own.opacity(0.9))
            .when(Selected | Disabled | Busy | Invalid | ReadOnly, |own| own.opacity(0.9))
            .when(narrow(520.0) | wide(900.0) | low(300.0) | high(900.0), |own| own.pad(4.0))
            .when(Light | Dark | LessMotion | WindowBehind | GameRuns | HostGone, |own| {
                own.pad(4.0)
            })
            .when(Hover & !Selected, |own| own.opacity(1.0))
            .eases(Ease::spring(240))
            .appears(160, |own| own.opacity(0.0));
        let layout = column((
            row((text("a"), text("b")))
                .gap(8.0)
                .pad(4.0)
                .align(Align::Center)
                .spread(Spread::Between),
            wrap((text("a"), text("b"))),
            grid(1, vec![text("a").span(2), text("b")]).cells_from(280.0),
            table((row((text("a"), text("b"))), row((text("c"), text("d"))))),
            row((text("a"), text("b"), text("c"))).columns([
                Column::Points(40.0),
                Column::Share(1.0),
                Column::Fit,
            ]),
            stack((text("under"), text("over").at(1.0, 0.0))).width(240.0).ratio(16.0 / 9.0),
            text("half").width(share(0.5)).min_width(20.0).max_width(200.0),
            scroll((text("a head").sticks(), text("more"))).height(80.0),
            scroll((text("a lane"), text("more"))).scrolls(Scrolls::across()),
            stack(text("a sign").at(0.4, 0.2).by(0.5, 0.0)),
            list(2000, 32.0, |at| text(at)).head(text("Round")).height(80.0),
        ));
        column((looks, states, layout, self.hands(), self.values(), self.controls()))
    }

    fn hands(&self) -> View {
        card("hands")
            .on(Click.right(), Self::add.with(1))
            .on(Click.middle(), Self::add.with(1))
            .on(Click.back(), Self::add.with(1))
            .on(Click.forward(), Self::add.with(1))
            .on(Click.ctrl(), Self::add.with(1))
            .on(Click.shift(), Self::add.with(1))
            .on(Click.alt(), Self::add.with(1))
            .on(SingleClick.alone(), Self::add.with(1))
            .on(DoubleClick, Self::add.with(1))
            .on(Press, Self::add.with(1))
            .on(Release, Self::add.with(1))
            .on(Hold.ms(900), Self::add.with(1))
            .on(Drag.with_path(), Self::zoom)
            .on(Wheel, Self::zoom)
            .on(PointerOver, Self::over)
            .on(Key::DELETE, Self::add.with(1))
            .on(Key::S.ctrl(), Self::add.with(1))
    }

    fn values(&self) -> View {
        let more = flag("words more");
        let gain = value("words gain", 40.0, 0.0..=100.0);
        let time = clock("words time", secs(2)).repeats();
        let over = pointer("words chart").steps(7);
        let spot = place("words spot", [0.5, 0.5], [0.0..=1.0, 0.0..=1.0]);
        let count = local("words count", 0);
        let flags = row((
            button("Flip").on_click(more.flip()),
            button("On").on_click(more.on()),
            button("Off").on_click(more.off()),
            text("shown").when(more.is_off(), Roomed::gone),
            text("hidden").when(more.is_on(), Roomed::gone),
        ));
        column((
            flags,
            text(gain.says("{} %")).turn(gain.over(-135.0, 135.0)),
            text("beat").opacity(time.along([(0.0, 0.2), (1.0, 1.0)])),
            text("where")
                .group("words chart")
                .opacity(over.x().over(0.0, 1.0))
                .on(Click, over.picks(Self::pick)),
            text("lit").when(anywhere("words chart", Hover), Painted::shown),
            text("hot").fill(gain.colors([(50.0, Tone::Good), (90.0, Tone::Bad)])),
            point("Spot", &spot, [0.0..=1.0, 0.0..=1.0])
                .face(|x, _| text("a spot").opacity(x.over(0.2, 1.0))),
            range("Time", &time, 0.0..=1.0).face(|_| text("wound")),
            text(count.get().to_string()),
        ))
    }

    fn controls(&self) -> View {
        let face = || text("face");
        column((
            pressable("Open match", face()).on_click(Self::open.with(1)),
            toggleable("Loud", &self.is_open, face()),
            walk(Walk::Across, (pickable("Fast", true, face()), pickable("Slow", false, face()))),
            range("Gain", &self.gain, 0.0..=100.0).face(|_| face()),
            point("Colour", &self.color, [0.0..=1.0, 0.0..=1.0]).face(|_, _| face()),
        ))
    }

    fn dropped(&self) -> View {
        card("everything")
            .drags(7)
            .drags_with(self.picked.get())
            .drags_as(chip("short"))
            .takes_items("Move to Sunday", Self::moved_to.with("Sunday"))
            .takes_beside("Move here")
            .refuses([7], None, "It cannot go into itself")
            .refuses([8], None, "")
            .takes_clips(|count| format!("Add {count}"), Self::clips)
    }

    fn over(&self, _: bool) {}
    fn clips(&self, _: Vec<ClipId>) {}
    fn moved_to(&self, _: &'static str, _: Carried) {}
    fn moved_beside(&self, to: Id, own: Carried) {
        info(format!("{} {:?} {to}", own.item, own.spot));
    }
    fn open(&self, _: Id) {}
    fn add(&self, _: Id) {}
    fn queue(&self, _: Id) {}
    fn rename(&self, _: Id) {}
    fn remove(&self, _: Id) {}
    fn pick(&self, at: usize) {
        self.mode.set(at);
    }
    fn site(&self, _: &'static str) {}
    fn zoom(&self, _: HandAt) {}
}

fn tile(own: Style) -> Style {
    own.pad(Space::Medium).corners(Corners::Card).fill(Color::Surface)
}

fn player(name: &str, kills: u32) -> View {
    row((picture(letters(name)).round().size(28.0), label(name).grow(), text(kills).number()))
        .styled(tile)
        .when(Hover, |own| own.fill(Color::HOVER))
}

fn counter(name: &str) -> View {
    let count = local(name, 0);
    let more = count.clone();
    button(format!("{name}: {}", count.get())).on_click(move || more.update(|own| *own += 1))
}

fn note_line(note: &Note, on_delete: Output) -> View {
    row((text(&note.text).grow(), button("Delete").on_click(on_delete)))
}

type NoteId = u32;

#[data]
struct Note {
    id: NoteId,
    text: String,
}

#[derive(Default)]
struct Coach {
    notes: State<Vec<Note>>,
    tags: State<Vec<String>>,
}

impl Addon for Coach {
    fn setup(app: &mut Setup<Self>) {
        app.page("notes", "Notes", Self::notes);
        app.page("tags", "Tags", Self::tags);
        app.page("lines", "Lines", Self::lines);
    }
}

/// One note. The user can change its words or delete it.
#[component]
struct NoteRow {
    note: Note,
    on_save: Output<String>,
    on_delete: Output,
    is_editing: State<bool>,
    new_text: State<String>,
}

impl Component for NoteRow {
    fn view(&self) -> View {
        if self.is_editing.get() {
            row((field(&self.new_text).grow(), button("Save").on_click(Self::save)))
        } else {
            row((
                text(&self.note.text).grow(),
                button("Edit").on_click(Self::edit),
                button("Delete").on_click(&self.on_delete),
            ))
        }
    }
}

impl NoteRow {
    fn edit(&self) {
        self.new_text.set(self.note.text.clone());
        self.is_editing.set(true);
    }

    fn save(&self) {
        self.on_save.send(self.new_text.get());
        self.is_editing.set(false);
    }
}

impl Sheet for NoteRow {}

impl Coach {
    fn notes(&self) -> View {
        let row_of = |note: Note| {
            let id = note.id;
            NoteRow::new(note)
                .on_save(Self::change_note.with(id))
                .on_delete(Self::delete_note.with(id))
        };
        column(each(self.notes.get(), |note| note.id, row_of))
    }

    fn change_note(&self, id: NoteId, text: String) {
        self.notes.update(|notes| {
            if let Some(note) = notes.iter_mut().find(|note| note.id == id) {
                note.text = text;
            }
        });
    }

    fn delete_note(&self, id: NoteId) {
        self.notes.update(|notes| notes.retain(|note| note.id != id));
    }

    fn tags(&self) -> View {
        row(each(self.tags.get(), String::clone, |name| Tag::new(name).on_remove(Self::remove_tag)))
    }

    fn lines(&self) -> View {
        let line_of = |note: Note| note_line(&note, Output::to(Self::delete_note.with(note.id)));
        column(each(self.notes.get(), |note| note.id, line_of))
    }

    fn remove_tag(&self, name: String) {
        self.tags.update(|tags| tags.retain(|tag| *tag != name));
    }
}

/// A tag of a clip, with a cross to take it off.
#[component]
struct Tag {
    name: String,
    on_remove: Output<String>,
}

impl Component for Tag {
    fn view(&self) -> View {
        let cross = button("").icon(Icon::X).hint("Remove").on_click(Self::remove);
        row((text(&self.name), cross))
    }
}

impl Tag {
    fn remove(&self) {
        self.on_remove.send(self.name.clone());
    }
}

#[test]
fn play_appears_under_the_pointer() {
    let mut app = backspin::test::TestApp::<Matches>::new();
    let mut page = app.page("matches");
    let ahri = Match { id: 1, champion: "Ahri".into(), is_won: true, day: "Saturday".into() };
    page.outside(|app| app.addon(|own| own.matches.set(vec![ahri])));
    assert!(!page.sees("Play"));
    page.hovers("Ahri");
    assert!(page.sees("Play"));
    page.sized(380.0, 700.0).shot("narrow");
    page.by_hand("Ahri", Click.ctrl());
}

#[test]
fn every_word_of_a_test_does_something() {
    let mut app = backspin::test::TestApp::<Matches>::new();
    app.page("words").hovers_at("Kills a day", [0.8, 0.5]).points("Colour", [0.2, 0.9]);
    app.page("words").turns("Gain", 40.0).less_motion().passes(secs(2));
}

#[test]
fn a_match_is_dragged_by_a_word_on_it() {
    let mut app = backspin::test::TestApp::<Matches>::new();
    let own = |id, name: &str| {
        let (champion, day) = (name.to_owned(), "Saturday".to_owned());
        Match { id, champion, is_won: true, day }
    };
    app.addon(|addon| addon.matches.set(vec![own(1, "Ahri"), own(2, "Jinx")]));
    assert_eq!(app.page("week").drag("Ahri", Spot::Before, "Jinx"), Ok(()));
    assert_eq!(app.page("week").drag("Ahri", Spot::On, "Sunday"), Ok(()), "its column takes it");
    assert!(app.logged().iter().any(|(_, text)| text == "1 Before 2"));
}

#[test]
fn every_word_of_the_tables_is_shown_by_the_app() {
    let mut app = backspin::test::TestApp::<Matches>::new();
    assert!(app.page("words").sees("face"));
    assert!(app.page("dropped").sees("everything"));
}

struct League {
    player: State<String>,
}

impl Default for League {
    fn default() -> Self {
        Self { player: State::new("Ana".into()) }
    }
}

impl Addon for League {
    fn setup(app: &mut Setup<Self>) {
        app.page("calendar", "Calendar", Self::calendar);
        app.player_panel("Draft", Draft::new);
    }
}

impl League {
    /// The month the user looks at, in the calendar of one player.
    fn calendar(&self) -> Calendar {
        Calendar::new(self.player.get())
    }
}

/// A page: the months, one after the other.
#[component]
struct Calendar {
    player: String,
    month: State<u32>,
}

impl Component for Calendar {
    fn view(&self) -> View {
        let words = format!("{}, month {}", self.player, self.month.get());
        row((text(words), button("Next").on_click(Self::next)))
    }
}

impl Calendar {
    fn next(&self) {
        self.month.update(|month| *month += 1);
    }
}

/// What the user writes about a clip.
#[component]
struct Draft {
    clip: Clip,
    words: State<String>,
}

impl Component for Draft {
    fn view(&self) -> View {
        column((heading(&self.clip.title), field(&self.words)))
    }
}

#[test]
fn a_page_and_a_panel_are_as_the_user_left_them() {
    let mut app = TestApp::<League>::new();
    let clip = app.clip(clip("league-of-legends"));
    app.page("calendar").click("Next");
    app.player_panel(clip).types("Watch the map");
    for place in [Place::Page, Place::PlayerPanel] {
        app.leaves(&place);
    }
    assert!(app.page("calendar").sees("Ana, month 1"));
    assert!(app.player_panel(clip).sees("Watch the map"));
}

#[test]
fn a_changed_note_is_sent_once_the_user_saves_it() {
    let saved = Received::default();
    let note = Note { id: 1, text: "Smoke late".into() };
    let mut row = TestApp::component(NoteRow::new(note).on_save(&saved));
    row.click("Edit").types("Smoke too late").click("Save");
    assert_eq!(saved.all(), ["Smoke too late"]);
}

#[test]
fn the_rows_and_the_tags_tell_the_view_around_them() {
    let mut app = TestApp::<Coach>::new();
    let note = |id, text: &str| Note { id, text: text.into() };
    app.addon(|coach| {
        coach.notes.set(vec![note(1, "Smoke late"), note(2, "Good call")]);
        coach.tags.set(vec!["Ace".into(), "Clutch".into()]);
    });
    let mut notes = app.page("notes");
    notes.click("Edit").types("Smoke too late").click("Save");
    assert!(notes.sees("Smoke too late") && notes.sees("Good call"));
    notes.click("Delete");
    assert!(!notes.sees("Smoke too late") && notes.sees("Good call"));
    let mut lines = app.page("lines");
    lines.click("Delete");
    assert!(!lines.sees("Good call"));
    let mut tags = app.page("tags");
    tags.click("Remove");
    assert!(!tags.sees("Ace") && tags.sees("Clutch"));
}
