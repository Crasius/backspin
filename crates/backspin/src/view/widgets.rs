//! The widgets, a function each.

use backspin_contract::clip::{ClipId, Moment};
use backspin_contract::drawing::Drawing;
use backspin_contract::view::{
    BoardPart, Choice, Figure, Icon, Kind, On, Phrase, PickRow, Picture, Sizing, TextStyle, Weight,
};

use super::rich::styled;
use super::{Children, Entry, IntoView, Picked, Placed, View, Words};
use crate::action::{Action, Handler, erase};
use crate::run::{self, Step};
use crate::settings::Secret;
use crate::state::Bind;

#[track_caller]
fn parent(kind: Kind, children: impl Children) -> View {
    View::around(kind, children.into_views())
}

/// Side by side.
#[track_caller]
pub fn row(children: impl Children) -> View {
    parent(Kind::Row, children)
}

/// Below each other.
#[track_caller]
pub fn column(children: impl Children) -> View {
    parent(Kind::Column, children)
}

/// Side by side, going on in the next line. A `.height(..)` is that of the first line, in whose
/// middle they stand.
#[track_caller]
pub fn wrap(children: impl Children) -> View {
    parent(Kind::Wrap, children)
}

/// In so many columns, line after line.
#[track_caller]
pub fn grid(columns: u16, children: impl Children) -> View {
    parent(Kind::Grid { columns }, children)
}

/// Rows below each other whose parts line up in columns, each as wide as it needs to be:
/// `table(players.iter().map(|player| row((label(&player.name), text(player.kda)))).collect::<Vec<_>>())`.
/// The rows of a [`list`] line up by themselves.
#[track_caller]
pub fn table(rows: impl Children) -> View {
    parent(Kind::Table, rows)
}

/// Over each other.
#[track_caller]
pub fn stack(children: impl Children) -> View {
    parent(Kind::Stack, children)
}

/// Two parts with a handle between them; the first gets this share of the width.
#[track_caller]
pub fn split(share: f32, first: impl IntoView, second: impl IntoView) -> View {
    let kind = Kind::Split { share, is_down: false, least: [0.0; 2] };
    parent(kind, [first.into_view(), second.into_view()])
}

/// Two halves of a page of settings, side by side; below each other where one of them would get
/// less than `least`. The first keeps to its half while there is no second.
#[track_caller]
pub fn columns(least: f32, first: impl IntoView, second: impl IntoView) -> View {
    parent(Kind::Columns { least }, [first.into_view(), second.into_view()])
}

/// Scrolls when it is higher than its space.
#[track_caller]
pub fn scroll(children: impl Children) -> View {
    parent(Kind::Scroll, children).grow()
}

/// A surface with padding; rows of [`setting`] go straight into it: `card((setting(..), setting(..)))`.
/// In a `column` they have a card of their own, and it would stand in this one.
#[track_caller]
pub fn card(children: impl Children) -> View {
    parent(Kind::Card, children)
}

/// One of the cards that stand over the app like those of the clip viewer, for a
/// [`stage`](crate::sheet::stage). It fills its room: `row((surface(film).grow(),
/// surface(notes).width(348.0)))`. The last one of a stage has the title, the X and the stage's foot.
#[track_caller]
pub fn surface(children: impl Children) -> View {
    parent(Kind::Surface, children)
}

/// A headed part of a page.
#[track_caller]
pub fn section(title: impl Into<String>, children: impl Children) -> View {
    parent(Kind::Section { title: title.into() }, children)
}

/// A line of a settings page: its name on the left, the control on the right. `.hint(..)` says
/// more below the name. Rows under each other share one card.
#[track_caller]
pub fn setting(label: impl Into<String>, control: impl IntoView) -> View {
    parent(Kind::Setting { label: label.into() }, control)
}

/// In a card of settings, a line about the rows above it with the sign of its tone:
/// `message(t!("test.failed")).tone(Tone::Bad)`. [`View::fix`] puts a button at its end.
#[track_caller]
pub fn message(text: impl Into<String>) -> View {
    View::of(Kind::Message { text: text.into() })
}

/// In a card of settings, big numbers over what they count, in even columns:
/// `figures([figure(3, "Waiting"), figure(None, "Uploaded")])`.
#[track_caller]
pub fn figures(figures: impl IntoIterator<Item = Figure>) -> View {
    View::of(Kind::Figures(figures.into_iter().collect()))
}

/// A number of [`figures`]; `None` while it is not known.
#[track_caller]
pub fn figure(value: impl Into<Option<u32>>, label: impl Into<String>) -> Figure {
    let value = value.into().map(|own| crate::words::integer(own.into()));
    Figure { value, label: label.into() }
}

/// In a card of settings, how far something is, 0 to 1, below words that say it. `.detail(..)`
/// puts quieter ones at the end.
#[track_caller]
pub fn meter(part: f32, text: impl Into<String>) -> View {
    View::of(Kind::Meter { text: text.into(), detail: String::new(), part })
}

/// In a card of settings, how much of something is used, 0 to 1. `.hint(..)` says it in words.
#[track_caller]
pub fn level(part: f32) -> View {
    View::of(Kind::Level(part))
}

/// A word that shows for a moment with a check mark, whenever `times` has risen: `Saved`. Leave
/// `text` empty to take it away at once.
#[track_caller]
pub fn flash(text: impl Into<String>, times: u32) -> View {
    View::of(Kind::Flash { text: text.into(), times })
}

/// Pushes its neighbours apart.
#[track_caller]
pub fn spacer() -> View {
    View::of(Kind::Spacer)
}

/// A thin line between two parts.
#[track_caller]
pub fn divider() -> View {
    View::of(Kind::Divider)
}

/// Words, over as many lines as they need. With more than one look they are a tuple of
/// [`piece`](super::piece)s: `text(("Won ", piece("14").strong(), " of 20"))`.
#[track_caller]
pub fn text(text: impl Words) -> View {
    styled(text, TextStyle::Body)
}

/// Words that explain, a size smaller.
#[track_caller]
pub fn small(text: impl Words) -> View {
    styled(text, TextStyle::Small)
}

/// The name of a row.
#[track_caller]
pub fn label(text: impl Words) -> View {
    styled(text, TextStyle::Label)
}

/// The head of a card.
#[track_caller]
pub fn heading(text: impl Words) -> View {
    styled(text, TextStyle::Heading)
}

/// The head of a sheet.
#[track_caller]
pub fn lead(text: impl Words) -> View {
    styled(text, TextStyle::Lead)
}

/// The head of a page.
#[track_caller]
pub fn title(text: impl Words) -> View {
    styled(text, TextStyle::Title)
}

/// One big number.
#[track_caller]
pub fn display(text: impl Words) -> View {
    styled(text, TextStyle::Display)
}

/// One of the app's icons: `icon(Icon::TROPHY)`.
#[track_caller]
pub fn icon(icon: Icon) -> View {
    View::of(Kind::Icon(icon))
}

/// The sign of something that happens in a clip, in the colour it has on the timeline:
/// `sign(moment)`.
#[track_caller]
pub fn sign(moment: &Moment) -> View {
    icon(moment.icon.clone().unwrap_or(Icon::CIRCLE)).tone(moment.tone)
}

/// A picture: `picture(asset("pictures/ahri.png")).size(48.0)`.
#[track_caller]
pub fn picture(picture: Picture) -> View {
    View::of(Kind::Picture(picture))
}

/// A picture of the package: `asset("pictures/ahri.png")`.
#[track_caller]
pub fn asset(path: impl Into<String>) -> Picture {
    Picture::Asset(path.into())
}

/// The first letters of a name, for a face whose picture is not here (yet):
/// `picture(letters("Ahri")).round()`.
#[track_caller]
pub fn letters(name: impl Into<String>) -> Picture {
    Picture::Letters(name.into())
}

/// A small rounded word.
#[track_caller]
pub fn chip(text: impl Into<String>) -> View {
    View::of(Kind::Chip { text: text.into(), icon: None })
}

/// A big number and what it counts.
#[track_caller]
pub fn stat(value: impl ToString, label: impl Into<String>) -> View {
    View::of(Kind::Stat { value: value.to_string(), label: label.into() })
}

/// How far something is, 0 to 1; `None` only runs.
#[track_caller]
pub fn progress(part: impl Into<Option<f32>>) -> View {
    View::of(Kind::Progress(part.into()))
}

/// Stands for content that is on its way.
#[track_caller]
pub fn skeleton() -> View {
    View::of(Kind::Skeleton)
}

/// Nothing here yet, and what to do about it; `column(empty(..)).align(Align::Center)` puts it into the
/// middle.
#[track_caller]
pub fn empty(icon: Icon, title: impl Into<String>, text: impl Into<String>) -> View {
    View::of(Kind::Empty { icon, title: title.into(), text: text.into() })
}

/// A QR code, dark on light in every theme.
#[track_caller]
pub fn qr(data: impl Into<String>) -> View {
    View::of(Kind::Qr(data.into()))
}

/// A drawing of your own, scaled to the space it gets.
#[track_caller]
pub fn drawing(drawing: Drawing) -> View {
    View::of(Kind::Drawing(drawing))
}

/// Does something: `button("Reload").on_click(Self::reload)`.
#[track_caller]
pub fn button(label: impl Into<String>) -> View {
    let (icon, weight, is_busy) = (None, Weight::Normal, false);
    View::of(Kind::Button { label: label.into(), icon, weight, is_busy })
}

/// Opens an address in the browser.
#[track_caller]
pub fn link(label: impl Into<String>, url: impl Into<String>) -> View {
    let url = url.into();
    let open = Handler::new(move |_| {
        crate::app::open_url(url.as_str());
        None
    });
    View::of(Kind::Link { label: label.into() }).handled(On::Click, open)
}

/// A switch that follows a value of the add-on. This and every control below also takes a plain
/// value, `toggle(&is_on).on_change(Self::switched)`, for what is kept somewhere else.
#[track_caller]
pub fn toggle(value: &impl Bind<bool>) -> View<bool> {
    let is_on = value.bound();
    View::of(Kind::Toggle { label: String::new(), is_on }).follows(value)
}

/// A switch without a value of its own: `switch(is_on).on_change(Self::switched)`.
#[track_caller]
pub fn switch(is_on: bool) -> View<bool> {
    View::of(Kind::Toggle { label: String::new(), is_on })
}

/// A box to check that follows a value.
#[track_caller]
pub fn check(label: impl Into<String>, value: &impl Bind<bool>) -> View<bool> {
    let is_on = value.bound();
    View::of(Kind::Check { label: label.into(), is_on }).follows(value)
}

/// A line to type in that follows a value. The app keeps the text while the user types, so
/// typing never waits for the add-on.
#[track_caller]
pub fn field(value: &impl Bind<String>) -> View<String> {
    text_field(value.bound()).follows(value)
}

/// A line to type in without a value of its own; [`View::on_submit`] gets the text.
#[track_caller]
pub fn text_field(text: impl Into<String>) -> View<String> {
    View::of(Kind::Field {
        text: text.into(),
        placeholder: String::new(),
        is_secret: false,
        lines: 0,
        suggestions: Vec::new(),
        takes_focus: false,
        icon: None,
    })
}

/// Where the user types a secret on a page of your own. What is typed never comes to the add-on:
/// `on_change` hears whether something stands there, and a button with [`View::keeps`] keeps it.
///
/// ```ignore
/// setting(t!("key"), secret_field(&prefs.key).on_change(Self::typed_key)),
/// button(t!("save")).keeps([&prefs.key]).on_click(Self::save),
/// ```
#[track_caller]
pub fn secret_field(secret: &Secret) -> View<bool> {
    let (name, placeholder) = (secret.name(), String::new());
    View::of(Kind::Secret { name, placeholder, is_shown: false })
}

/// A rate in bits a second that follows a value; the user picks the unit beside it.
#[track_caller]
pub fn rate(value: &impl Bind<f64>, range: std::ops::RangeInclusive<f64>) -> View<f64> {
    let ((min, max), value_now) = (range.into_inner(), value.bound());
    View::of(Kind::Rate { value: value_now, min, max }).follows(value)
}

/// A time of the day by whole hours, in minutes from midnight; `on_change` gets the new one.
#[track_caller]
pub fn hour(minute: u16) -> View<f64> {
    View::of(Kind::Hour(minute))
}

/// A number with its two arrows that follows a value.
#[track_caller]
pub fn number(value: &impl Bind<f64>, range: std::ops::RangeInclusive<f64>) -> View<f64> {
    let (min, max) = range.into_inner();
    let value_now = value.bound();
    View::of(Kind::Number { value: value_now, min, max, step: 1.0, unit: String::new() })
        .follows(value)
}

/// A slider that follows a value.
#[track_caller]
pub fn slider(value: &impl Bind<f64>, range: std::ops::RangeInclusive<f64>) -> View<f64> {
    let (min, max) = range.into_inner();
    let value_now = value.bound();
    View::of(Kind::Slider { value: value_now, min, max, step: 1.0, unit: String::new() })
        .follows(value)
}

/// What a list of choices starts with.
fn all_of(choices: impl IntoIterator<Item = impl Into<Choice>>) -> Vec<Choice> {
    choices.into_iter().map(Into::into).collect()
}

fn place(at: usize) -> u32 {
    u32::try_from(at).unwrap_or(u32::MAX)
}

/// One of several, from a list that opens; the value is the place in the choices.
#[track_caller]
pub fn select(
    choices: impl IntoIterator<Item = impl Into<Choice>>,
    chosen: impl Into<Option<usize>>,
) -> View<usize> {
    View::of(Kind::Select { choices: all_of(choices), chosen: chosen.into().map(place) })
}

/// One of a few, side by side.
#[track_caller]
pub fn segments(
    choices: impl IntoIterator<Item = impl Into<Choice>>,
    value: &impl Bind<usize>,
) -> View<usize> {
    let chosen = Some(place(value.bound()));
    View::of(Kind::Segments { choices: all_of(choices), chosen }).follows(value)
}

/// The heads of a page's parts; the value is the place of the open one.
#[track_caller]
pub fn tabs(
    choices: impl IntoIterator<Item = impl Into<Choice>>,
    value: &impl Bind<usize>,
) -> View<usize> {
    View::of(Kind::Tabs { choices: all_of(choices), chosen: place(value.bound()) }).follows(value)
}

/// A button that opens entries.
#[track_caller]
pub fn menu(label: impl Into<String>, entries: impl IntoIterator<Item = Entry>) -> View {
    View::of(Kind::Menu { label: label.into(), icon: None, entries: Vec::new() }).menu(entries)
}

/// Many rows of one height. Only those in view are made: `list(all.len(), 56.0, |at| row(..))`.
#[track_caller]
pub fn list<I: IntoView>(count: usize, row_height: f32, make: impl Fn(usize) -> I) -> View {
    keyed_list("list", count, row_height, make)
}

/// [`list`] with a name, for a view with more than one.
#[track_caller]
pub fn keyed_list<I: IntoView>(
    key: &str,
    count: usize,
    row_height: f32,
    make: impl Fn(usize) -> I,
) -> View {
    // What a row remembers and what the app asked for are this list's own.
    let this = run::List::here(key);
    let (first, wanted) = this.rows();
    let first = (first as usize).min(count);
    let rows = first..count.min(first + wanted as usize);
    let step = Step::List(key).to_string();
    let row = |at: usize| {
        let number = Step::Numbered(at).to_string();
        let mut row = run::in_step(&number, || make(at).into_view());
        // Its number is another one when a row comes before it, so what is known by a key or an id goes
        // by that.
        let which = match &row.component {
            _ if !row.key.is_empty() => Step::Keyed(&row.key).to_string(),
            Some(component) if component.has_id() => String::new(),
            _ => number,
        };
        row.rows = format!("{step}{which}{}", row.rows);
        row
    };
    let rows: Vec<View> = run::in_step(&step, || rows.map(row).collect());
    let kind = Kind::List {
        count: place(count),
        row_height,
        first: place(first),
        heights: Vec::new(),
        heads: Vec::new(),
        has_head: false,
    };
    let handler = this.handler();
    let mut list = parent(kind, rows).key(key).grow().handled(On::Change, handler);
    list.list = Some(this);
    list
}

impl View {
    /// Stays at the top of a [`list`] while the rows pass below it: the names of its columns. It is
    /// as high as a row unless it says a height itself. The rows keep their numbers.
    #[must_use]
    #[track_caller]
    pub fn head(mut self, head: impl IntoView) -> Self {
        let Kind::List { count, row_height, first, heights, heads, has_head } = &mut self.kind
        else {
            self.misused("head", "`list(..)`");
            return self;
        };
        let head = head.into_view();
        if !*has_head {
            heights.push((1, *row_height));
            heads.push(0);
            (*count, *first, *has_head) = (*count + 1, *first + 1, true);
            self.children.insert(0, head);
        }
        self
    }

    /// What the `×` does that stands on a [`chip`] then.
    #[must_use]
    pub fn on_remove<T: 'static, M: 'static>(self, action: impl Action<T, (), M>) -> Self {
        self.handled(On::Remove, erase(action))
    }
}

/// A line of a list or a tree; `lines` are the lines below it, which the app folds.
#[track_caller]
pub fn item(label: impl Into<String>, lines: impl Children) -> View {
    let (icon, trailing, starts_closed) = (None, String::new(), false);
    parent(Kind::Item { label: label.into(), icon, trailing, starts_closed }, lines)
}

/// The list of a rail when its lines are what the user sorts by ([`Shelf`]): the app's filter
/// offers them too, and its own buttons call them by their name. Put the tools of the title and a
/// menu whose keys work on the whole page after it.
#[track_caller]
pub fn shelf(names: Shelf, lines: impl Children) -> View {
    let Shelf { one, all, show, hide, naming } = names;
    parent(Kind::Shelf { one, all, show, hide, naming }, lines)
}

/// What the app calls the lines of a [`shelf`], in the user's language.
#[derive(Clone, Debug, Default)]
pub struct Shelf {
    /// `Collection`
    pub one: String,
    /// `All collections`
    pub all: String,
    /// `Show collections`
    pub show: String,
    /// `Hide collections`
    pub hide: String,
    /// `Collection name`: the field over the name of one.
    pub naming: String,
}

/// One thing among others that is switched as a whole: a folder the clip is in.
/// `.on_change(..)` gets whether it is on now.
#[track_caller]
pub fn tick(label: impl Into<String>, is_on: bool) -> View<bool> {
    let (icon, hue, by_itself) = (None, None, String::new());
    View::of(Kind::Tick { label: label.into(), icon, is_on, hue, by_itself })
}

/// A line in a frame that reads as one sentence whose values open their choices (`.on_pick(..)`
/// gets the phrase's key): `sentence("Clips", phrases)`. What stands at its end goes into `end`.
#[track_caller]
pub fn sentence(
    start: impl Into<String>,
    phrases: impl IntoIterator<Item = Phrase>,
    end: impl Children,
) -> View<Picked> {
    let kind =
        Kind::Sentence { icon: None, start: start.into(), phrases: phrases.into_iter().collect() };
    View::around(kind, end.into_views())
}

/// A part of a [`sentence`]: `from Counter-Strike 2`, and what the value is called.
#[track_caller]
pub fn phrase(
    key: impl ToString,
    (lead, value): (impl Into<String>, impl Into<String>),
    name: impl Into<String>,
) -> Phrase {
    let (key, lead, value) = (key.to_string(), lead.into(), value.into());
    Phrase { key, lead, value, name: name.into(), hint: String::new() }
}

/// Small words in one box with a field behind them: `.on_remove(..)` and `.on_submit(..)`.
#[track_caller]
pub fn tokens(words: impl IntoIterator<Item = impl Into<String>>) -> View<String> {
    let tokens = words.into_iter().map(Into::into).collect();
    View::of(Kind::Tokens { tokens, placeholder: String::new(), takes_focus: false })
}

/// Looks like a search field and opens something when it is clicked; `key` does the same.
#[track_caller]
pub fn opener(label: impl Into<String>, key: impl Into<String>) -> View {
    View::of(Kind::Opener { label: label.into(), key: key.into() })
}

/// A field that follows a value, over what it finds: `lines`, best first. `.on_submit(..)` is Enter
/// before the user walked to a line. The tools stand between the field and the lines.
#[track_caller]
pub fn finder(value: &impl Bind<String>, lines: impl Children) -> View<String> {
    let kind = Kind::Finder { text: value.bound(), placeholder: String::new() };
    View::around(kind, lines.into_views()).follows(value)
}

/// Parts the user moves and sizes, on a board of `size` in units of your own. The app does the
/// dragging, and `.on_change(..)` gets where a part ends: keep the place and show the part there.
#[track_caller]
pub fn board(size: [f32; 2], parts: impl IntoIterator<Item = BoardPart>) -> View<Placed> {
    let parts = parts.into_iter().collect();
    let (picked, may_overlap) = (String::new(), false);
    View::of(Kind::Board { size, step: 0.0, parts, picked, may_overlap })
}

/// A part of a [`board`]: its key, what a screen reader calls it, its corner, its size and what it
/// looks like.
#[track_caller]
pub fn board_part(
    (key, label): (impl Into<String>, impl Into<String>),
    at: [f32; 2],
    size: [f32; 2],
    drawing: Drawing,
) -> BoardPart {
    let (key, label) = (key.into(), label.into());
    BoardPart { key, label, at, size, least: size, sizing: Sizing::No, drawing }
}

/// Rows to pick from while typing. The app narrows them, so typing never waits.
#[track_caller]
pub fn picker(
    placeholder: impl Into<String>,
    rows: impl IntoIterator<Item = PickRow>,
) -> View<Picked> {
    let rows = rows.into_iter().collect();
    let (create, most, is_one) = (None, 0, false);
    View::of(Kind::Picker { rows, placeholder: placeholder.into(), create, most, is_one })
}

/// A few rows to pick from, without a field.
#[track_caller]
pub fn options(rows: impl IntoIterator<Item = PickRow>) -> View<Picked> {
    picker("", rows)
}

/// A row of a [`picker`] that is something to do: it has no box.
#[track_caller]
pub fn pick_action(key: impl ToString, label: impl Into<String>) -> PickRow {
    let (key, label) = (key.to_string(), label.into());
    PickRow { key, label, is_on: Some(false), is_action: true, ..PickRow::default() }
}

/// A row of a [`picker`] with a few choices side by side; `.on_set(..)` gets the place.
#[track_caller]
pub fn pick_choice(
    key: impl ToString,
    label: impl Into<String>,
    choices: impl IntoIterator<Item = impl Into<String>>,
    chosen: usize,
) -> PickRow {
    let choices = choices.into_iter().map(Into::into).collect();
    PickRow { choices, chosen: place(chosen), ..pick_action(key, label) }
}

/// A row of a [`picker`]; `is_on` is `None` when it holds for some of what this is about.
#[track_caller]
pub fn pick_row(
    key: impl ToString,
    label: impl Into<String>,
    is_on: impl Into<Option<bool>>,
) -> PickRow {
    let (key, label, is_on) = (key.to_string(), label.into(), is_on.into());
    PickRow { key, label, is_on, ..PickRow::default() }
}

/// Clips as the library shows them, with their pictures and menus.
#[track_caller]
pub fn clips(clips: impl IntoIterator<Item = ClipId>) -> View {
    View::of(Kind::Clips { clips: clips.into_iter().collect(), in_one_line: false })
}

/// `6 clips`: how many the wall shows now, with what the user narrowed. For what stands over it.
#[track_caller]
pub fn shown_count() -> View {
    View::of(Kind::ShownCount)
}
