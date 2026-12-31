//! The examples of `design.md`.

use backspin::contract::view::{On, Value};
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
        column(each(
            self.matches.get(),
            |this_match| this_match.id,
            |this_match| self.card(&this_match),
        ))
    }

    fn card(&self, this_match: &Match) -> View {
        row((
            picture(letters(&this_match.champion)).size(40.0),
            label(&this_match.champion).grow(),
            button("Play").hidden().when(within("match", Hover | FocusWithin), Painted::shown),
        ))
        .group("match")
        .pad(Space::Medium)
        .corners(Corners::Card)
        .fill(Color::Surface)
        .edge(1.0, Color::Line)
        .when(this_match.is_won, |look| look.edge(1.0, Tone::Good))
        .when(Hover, |look| look.fill(Color::HOVER))
        .when(Pressed, |look| look.scale(0.99))
        .when(narrow(420.0), |look| look.pad(Space::Small))
        .eases(120)
        .on_click(Self::open.with(this_match.id))
    }

    fn dashboard(&self) -> View {
        grid(1, self.cards()).cells_from(280.0).gap(Space::Medium)
    }

    fn cards(&self) -> Vec<View> {
        vec![stat(14, "Kills"), stat(6, "Deaths")]
    }

    fn beside(&self) -> View {
        column((self.list(), self.details()))
            .when(wide(760.0), |look| look.across().gap(Space::Large))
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
            let star = |stars: u8| {
                let is_on = at.at_least(stars);
                icon(Icon::STAR).ink(Color::Faint).when(is_on, |look| look.ink(Tone::Warning))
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
                .when(Checked, |look| look.edge(2.0, Tone::Accent));
            pickable(name, self.mode.get() == at, tile).on_click(Self::pick.with(at))
        };
        walk(
            Walk::Across,
            row(["Fast", "Good"].into_iter().enumerate().map(one).collect::<Vec<_>>()),
        )
    }

    fn map(&self) -> View {
        drawing(Drawing::new(200.0, 200.0)).area("a", |shape| {
            shape
                .polygon([[20.0, 20.0], [90.0, 24.0], [80.0, 90.0]])
                .fill(Color::Tone(Tone::Accent).faded(0.2))
                .when(Hover, |look| look.fill(Color::Tone(Tone::Accent).faded(0.4)))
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
            let on_this_day = self.matches.get().into_iter().filter(|played| played.day == name);
            let cards = each(
                on_this_day,
                |this_match| this_match.id,
                |this_match| self.movable(&this_match),
            );
            column((title(name), cards))
                .takes_items(format!("Move to {name}"), Self::moved_to.with(name))
                .when(DropOver, |look| look.fill(Color::HOVER))
        };
        row((day("Saturday"), day("Sunday")))
    }

    fn movable(&self, this_match: &Match) -> View {
        card(label(&this_match.champion))
            .drags(this_match.id)
            .drags_with(self.picked.get())
            .drags_as(chip(&this_match.champion))
            .takes_order("Move here", Self::moved_beside.with(this_match.id))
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
            .when(Hover | Pressed | Focus | FocusSeen | FocusWithin, |look| look.opacity(0.9))
            .when(Dragged | CanDrop | DropOver | DropRefused, |look| look.opacity(0.9))
            .when(Checked | Mixed | Open | Empty | Renaming | Unsent, |look| look.opacity(0.9))
            .when(Selected | Disabled | Busy | Invalid | ReadOnly, |look| look.opacity(0.9))
            .when(narrow(520.0) | wide(900.0) | low(300.0) | high(900.0), |look| look.pad(4.0))
            .when(Light | Dark | LessMotion | WindowBehind | GameRuns | HostGone, |look| {
                look.pad(4.0)
            })
            .when(Hover & !Selected, |look| look.opacity(1.0))
            .eases(Ease::spring(240))
            .appears(160, |look| look.opacity(0.0));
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
    fn moved_beside(&self, target: Id, carried: Carried) {
        info(format!("{} {:?} {target}", carried.item, carried.spot));
    }
    fn open(&self, _: Id) {}
    fn add(&self, _: Id) {}
    fn pick(&self, at: usize) {
        self.mode.set(at);
    }
    fn site(&self, _: &'static str) {}
    fn zoom(&self, _: HandAt) {}
}

/// A match that is opened, played later, renamed and removed by hand.
#[component]
struct MatchCard {
    this_match: Match,
    on_open: Output,
    on_remove: Output,
    is_renaming: State<bool>,
    is_queued: State<bool>,
}

impl Component for MatchCard {
    fn view(&self) -> View {
        card(self.name_line())
            .named(&self.this_match.champion)
            .on(Click, &self.on_open)
            .on(Click.middle(), Self::play_later)
            .on(DoubleClick, Self::rename)
            .on(Key::DELETE, &self.on_remove)
    }
}

impl MatchCard {
    fn name_line(&self) -> View {
        let later = self.is_queued.get().then(|| chip("Later"));
        let typing = self.is_renaming.get().then(|| text_field(&self.this_match.champion));
        row((label(&self.this_match.champion).grow(), typing, later))
    }

    fn play_later(&self) {
        self.is_queued.set(true);
    }

    fn rename(&self) {
        self.is_renaming.set(true);
    }
}

fn tile(style: Style) -> Style {
    style.pad(Space::Medium).corners(Corners::Card).fill(Color::Surface)
}

fn player(name: &str, kills: u32) -> View {
    row((picture(letters(name)).round().size(28.0), label(name).grow(), text(kills).number()))
        .styled(tile)
        .when(Hover, |look| look.fill(Color::HOVER))
}

fn counter(name: &str) -> View {
    let count = local(name, 0);
    let more = count.clone();
    button(format!("{name}: {}", count.get())).on_click(move || more.update(|count| *count += 1))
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

/// A highlight of a clip, with its time where that is known.
#[component]
struct Highlight {
    title: String,
    time: Option<Span>,
    #[default(Tone::Neutral)]
    tone: Tone,
}

impl Component for Highlight {
    fn view(&self) -> View {
        let time = self.time.map(|time| small(format!("{} s", time.secs())));
        row((label(&self.title).tone(self.tone).grow(), time))
    }
}

/// The words of a note, to change.
#[component]
struct NoteEditor {
    note: Note,
    #[default(note.text.clone())]
    new_text: State<String>,
    on_save: Output<String>,
}

impl Component for NoteEditor {
    fn view(&self) -> View {
        row((field(&self.new_text).grow(), button("Save").on_click(Self::save)))
    }
}

impl NoteEditor {
    fn save(&self) {
        self.on_save.send(self.new_text.get());
    }
}

/// The players of a team. Whoever uses it keeps their names.
#[component]
struct Team {
    names: Binding<Vec<String>>,
}

impl Component for Team {
    fn view(&self) -> View {
        let count = self.names.read(Vec::len);
        let new_name = text_field("").placeholder("Add a player").on_submit(Self::add);
        column((text(format!("Players: {count}")), new_name))
    }
}

impl Team {
    fn add(&self, name: String) {
        self.names.update(|names| names.push(name));
    }
}

/// How many of thousands of matches were won.
#[component]
struct Wins {
    matches: Binding<Vec<Match>>,
    won: Memo<usize>,
}

impl Component for Wins {
    fn view(&self) -> View {
        let count = |matches: &Vec<Match>| matches.iter().filter(|played| played.is_won).count();
        stat(self.won.get(|| self.matches.read(count)), "Won")
    }
}

/// What stands around the parts above.
#[derive(Default)]
struct Season {
    names: State<Vec<String>>,
    matches: State<Vec<Match>>,
}

impl Addon for Season {
    fn setup(app: &mut Setup<Self>) {
        app.page("season", "Season", Self::page);
    }
}

impl Season {
    fn page(&self) -> View {
        let team = Team::new(&self.names);
        column((team, Wins::new(&self.matches), self.moments(None)))
    }

    fn moments(&self, ace: Option<Span>) -> View {
        column((
            Highlight::new("Round starts"),
            Highlight::new("First pick").time(secs(47)),
            Highlight::new("Ace").time(ace).tone(Tone::Good),
        ))
    }
}

#[test]
fn what_a_part_changes_belongs_to_whoever_uses_it() {
    let mut app = TestApp::<Season>::new();
    let played = |id, is_won| {
        let (champion, day) = ("Ahri".into(), "Saturday".into());
        Match { id, champion, is_won, day }
    };
    app.addon(|season| season.matches.set(vec![played(1, true), played(2, false)]));
    let mut page = app.page("season");
    assert!(page.sees("Players: 0") && page.sees("1") && page.sees("47 s"));
    page.change(On::Submit, Value::Text("Ana".into()));
    assert!(page.sees("Players: 1"));
    app.addon(|season| season.matches.update(|matches| matches[1].is_won = true));
    assert!(app.page("season").sees("2"));
}

#[test]
fn an_editor_begins_with_the_words_of_its_note() {
    let saved = Received::default();
    let note = Note { id: 1, text: "Smoke late".into() };
    let mut editor = TestApp::component(NoteEditor::new(note).on_save(&saved));
    editor.click("Save");
    assert_eq!(saved.all(), ["Smoke late"]);
}

#[test]
fn play_appears_under_the_pointer() {
    let mut app = backspin::test::TestApp::<Matches>::new();
    let mut page = app.page("matches");
    let ahri = Match { id: 1, champion: "Ahri".into(), is_won: true, day: "Saturday".into() };
    page.outside(|app| app.addon(|addon| addon.matches.set(vec![ahri])));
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
    let match_of = |id, name: &str| {
        let (champion, day) = (name.to_owned(), "Saturday".to_owned());
        Match { id, champion, is_won: true, day }
    };
    app.addon(|addon| addon.matches.set(vec![match_of(1, "Ahri"), match_of(2, "Jinx")]));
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
fn a_match_answers_each_kind_of_click_once() {
    let (opened, removed) = (Received::default(), Received::default());
    let ahri = Match { id: 1, champion: "Ahri".into(), is_won: true, day: "Saturday".into() };
    let card = MatchCard::new(ahri).on_open(&opened).on_remove(&removed);
    let mut card = TestApp::component(card);
    card.by_hand("Ahri", Click.middle());
    assert!(card.sees("Later") && opened.all().is_empty());
    card.by_hand("Ahri", Click);
    card.focuses("Ahri").by_hand("Ahri", Key::DELETE);
    assert_eq!((opened.all().len(), removed.all().len()), (1, 1));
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

/// Looks at a round, and makes folders for them.
#[derive(Default)]
struct Review {
    folders: State<Vec<String>>,
}

impl Addon for Review {
    fn setup(app: &mut Setup<Self>) {
        app.page("rounds", "Rounds", Self::rounds);
    }
}

impl Review {
    fn rounds(&self) -> View {
        column((
            each(self.folders.get(), String::clone, text),
            button("New folder").on_click(Self::open_new_folder),
            button("Look at the round").on_click(Self::open_round),
        ))
    }

    fn open_new_folder(&self) {
        sheet::open("New folder", NewFolder::new().on_create(Self::create));
    }

    fn create(&self, name: String) {
        self.folders.update(|folders| folders.push(name));
    }

    fn open_round(&self) {
        sheet::stage("Old Mill, 8 : 5", Round::new());
    }
}

#[component]
struct NewFolder {
    name: State<String>,
    on_create: Output<String>,
}

impl Component for NewFolder {
    fn view(&self) -> View {
        field(&self.name).hint("Name of the folder").into_view()
    }
}

impl Sheet for NewFolder {
    fn foot(&self) -> View {
        row((
            button("Cancel").on_click(sheet::close),
            button("Create").primary().on_click(Self::create),
        ))
    }
}

impl NewFolder {
    fn create(&self) {
        self.on_create.send(self.name.get());
        sheet::close();
    }
}

#[component]
struct Round {
    note: State<String>,
}

impl Component for Round {
    fn view(&self) -> View {
        row((surface(self.scene()).grow(), surface(self.notes()).width(348.0)))
    }
}

impl Sheet for Round {
    fn foot(&self) -> View {
        button("Save").primary().on_click(Self::save)
    }

    fn unsaved(&self) -> Option<String> {
        (!self.note.get().is_empty()).then(|| "Your note is not saved.".to_owned())
    }
}

impl Round {
    fn scene(&self) -> View {
        small("Two players against three, 32 seconds left")
    }

    fn notes(&self) -> View {
        field(&self.note).hint("New note").into_view()
    }

    fn save(&self) {
        self.note.set(String::new());
    }
}

#[test]
fn a_folder_is_made_in_the_foot_of_its_dialog() {
    let mut app = TestApp::<Review>::new();
    app.page("rounds").click("New folder");
    app.sheet().types("Clutches").click("Create");
    assert!(app.page("rounds").sees("Clutches"));
    app.page("rounds").click("New folder");
    app.sheet().click("Cancel");
    assert!(app.did().iter().any(|op| matches!(op, backspin::test::Op::CloseSheet { .. })));
}

#[test]
fn a_note_that_is_not_saved_is_asked_about() {
    let mut app = TestApp::<Review>::new();
    app.page("rounds").click("Look at the round");
    let mut round = app.sheet();
    assert!(round.unsaved().is_none());
    round.types("Hold the ramp");
    assert_eq!(round.unsaved(), Some("Your note is not saved."));
    round.click("Save");
    assert!(round.unsaved().is_none());
}
