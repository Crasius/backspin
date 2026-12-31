# Components

A part of a view is a function or a component:

| The part | Write |
|---|---|
| shows something | a function that returns a `View` |
| tells one thing the user did, or remembers one value | a function with an `Output` or a `local` |
| has handlers of its own, or remembers and tells more than that | a component |

A function is shorter. Begin with one, and make it a component when it grows.

## A function

It takes what it shows and returns a `View`:

```rust
fn player(name: &str, kills: u32) -> View {
    row((picture(letters(name)).round().size(28.0), label(name).grow(), text(kills).number()))
        .styled(tile)
        .when(Hover, |look| look.fill(Color::HOVER))
}
```

`.styled(tile)` puts a look with a name on anything:

```rust
fn tile(style: Style) -> Style {
    style.pad(Space::Medium).corners(Corners::Card).fill(Color::Surface)
}
```

### It tells something

A function takes an `Output` and puts it where the click is. Whoever calls it says where that leads:

```rust
fn note_line(note: &Note, on_delete: Output) -> View {
    row((text(&note.text).grow(), button("Delete").on_click(on_delete)))
}
```

```rust
let line_of = |note: Note| note_line(&note, Output::to(Self::delete_note.with(note.id)));
column(each(self.notes.get(), |note| note.id, line_of))
```

### It remembers something

`local` is a value that belongs to this place in the view and goes with it:

```rust
fn counter(name: &str) -> View {
    let count = local(name, 0);
    let more = count.clone();
    button(format!("{name}: {}", count.get())).on_click(move || more.update(|count| *count += 1))
}
```

Every row of an `each(..)` has its own. Elsewhere `scope("left", || ..)` gives one more room for its names, and the log names the line if you forget.

## A component

A component is a struct. Its fields say what goes in, what comes out and what it remembers:

```rust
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
```

`#[component]` writes `NoteRow::new(..)` with the inputs, and a method for everything that can be left out. So a view uses it like any other part:

```rust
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
```

`Self::edit` in the row runs on the row the user clicked, and only that one opens. After a handler the whole view is drawn again, and every row keeps what it remembers.

## What a field is

The type of a field says what it is:

| A field | is | Whoever uses it writes |
|---|---|---|
| `note: Note` | something it needs | `NoteRow::new(note)`, in the order of the fields |
| `time: Option<Span>` | something it can do without | `.time(secs(47))`, an `Option` of it, or nothing |
| `#[default(3)] lines: u32` | the same, with a value to begin with | `.lines(5)`, or nothing |
| `on_save: Output<String>` | something it tells | `.on_save(Self::change_note)`, or nothing |
| `is_editing: State<bool>` | something it remembers; `#[default(true)]` says how it begins | nothing |
| `won: Memo<usize>` | something it worked out from what it reads | nothing |
| `volume: Binding<f64>` | a value of somebody else that it changes | `&self.volume` |
| `children: Vec<View>` | what stands in it | what `column(..)` takes too |
| `names: Vec<String>` | several words | `["Mon", "Tue"]`, or an iterator |

`#[component]` knows these types by their names.

What you give a component must be `Clone`, because the same part can stand in two views, each with a state of its own. `#[data]` and `#[derive(Clone)]` do that, and the compiler names the field if you forget.

### It can be left out

```rust
/// A highlight of a clip, with its time where that is known.
#[component]
struct Highlight {
    title: String,
    time: Option<Span>,
    #[default(Tone::Neutral)]
    tone: Tone,
}
```

A method with the field's name takes the value, or an `Option` when you do not know whether there is one:

```rust
fn moments(&self, ace: Option<Span>) -> View {
    column((
        Highlight::new("Round starts"),
        Highlight::new("First pick").time(secs(47)),
        Highlight::new("Ace").time(ace).tone(Tone::Good),
    ))
}
```

### It begins with something

A `State` can begin with an input. Name the field in its `#[default(..)]`:

```rust
/// The words of a note, to change.
#[component]
struct NoteEditor {
    note: Note,
    #[default(note.text.clone())]
    new_text: State<String>,
    on_save: Output<String>,
}
```

From then on it goes its own way: what the user typed stays when the component is given a changed note.

### It changes a value of somebody else

A `Binding` is read and changed like a `State`, with `get`, `read`, `set` and `update`. The value stays where it is, and everybody who shows it follows:

```rust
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
```

Whoever uses it hands over the `State` itself, `Team::new(&self.names)`. What `.get()` brings would be a copy, and the compiler says so.

### It works something out

A `Memo` is worked out when it is first read, and kept until a value it was made from changes:

```rust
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
```

It notices a `State`, a `Saved`, a `Binding`, the clips and the settings. A plain input such as `note: Note` it does not notice, so take what it is worked out from as a `Binding`. Or say which one the part is about, with an `.id(..)` that changes with the input: then it is another part, and its states begin anew too.

Keep data in a `State`, never a `View`: `view` makes the view of it each time. One that stands in a `State` can hold on to the component that made it, and then neither ever goes.

## What an output brings

An output can bring what it is about. The part then has a handler that says so:

```rust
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
```

```rust
fn tags(&self) -> View {
    row(each(self.tags.get(), String::clone, |name| Tag::new(name).on_remove(Self::remove_tag)))
}
```

Let the output bring it when every user of the component would add the same `.with(..)`. Leave it out when they want to know different things. Two values are one tuple: `on_move: Output<(NoteId, Spot)>` calls `fn moved(&self, (id, spot): (NoteId, Spot))`.

An output without a value goes wherever a handler goes: `.on_click(&self.on_delete)`, `.on(Key::DELETE, &self.on_delete)`.

What the user did always arrives. They open a dialog from a row, the row goes meanwhile, they save: the row's handler still runs, and what it tells is heard. Only what the row itself remembered is gone with it.

Nobody has to listen. Telling does no harm then, and `self.on_delete.is_heard()` says it, for a button that is better left out.

## Which is which

A component is known by the line that makes it, so what comes and goes before it changes nothing. In a list `each(..)` tells them apart. Where one line makes several without it, as in a long `list(..)`, say `.id(..)`; the log names the line if you forget. What the part remembers and what the user typed in it go with the id. A whole page with another id is another page.

## Who forgets when

| What remembers | Forgets |
|---|---|
| `State` and `Memo` in a component, `local` | when that part is no longer shown, such as a row that scrolls out of a `list(..)` |
| `State` in a page that `setup` names, or in the add-on's struct | when the add-on rests: about 12 seconds after it has nothing left to show or to do, and once the user did something in it, not before the last window of Backspin closes |
| `Saved`, `SavedMap`, a clip's facts | never |

## A page of its own

A page can be a component as a whole, and so can any other place. Name it in `setup`, or a method that returns it when it has inputs:

```rust
fn setup(app: &mut Setup<Self>) {
    app.page("calendar", "Calendar", Self::calendar);
    app.player_panel("Draft", Draft::new);
}
```

```rust
/// The month the user looks at, in the calendar of one player.
fn calendar(&self) -> Calendar {
    Calendar::new(self.player.get())
}
```

```rust
/// What the user writes about a clip.
#[component]
struct Draft {
    clip: Clip,
    words: State<String>,
}
```

It is the add-on's then. When the user leaves the page and comes back, the month and the words are as they left them. A panel beside the player remembers this for the clip that was open last.

## Work of its own

`NoteRow::new(..)` only says what is to stand there. The part lives while a view shows it: `async fn run(&self) -> Result` in `impl Component` begins when it appears and ends when it goes. That is the place for a picture to load or a number to count up.

What is in a closed folder starts nothing, what you make for a dialog starts with the dialog, and a page works only while it is open.

What a button starts and the end of the part stops is `spawn(..)` with `.while_shown()`: [long work](cookbook.md#work-that-a-dialog-starts-and-ends).

`run` keeps the inputs it began with; with another `.id(..)` it is another component, which begins anew.

## In a dialog

`impl Sheet for NoteRow {}` makes it the content of a dialog, which `sheet::open("Note", ..)` opens. The same row can stand on a page as well. A dialog begins anew each time it opens, so what it begins with goes into its inputs or a `#[default(..)]`.

## Test one alone

A test opens a component without an add-on around it, and `Received` listens to it:

```rust
#[test]
fn a_changed_note_is_sent_once_the_user_saves_it() {
    let saved = Received::default();
    let note = Note { id: 1, text: "Smoke late".into() };
    let mut row = TestApp::component(NoteRow::new(note).on_save(&saved));
    row.click("Edit").types("Smoke too late").click("Save");
    assert_eq!(saved.all(), ["Smoke too late"]);
}
```

## The words you know

| Here | Blazor | React | Angular |
|---|---|---|---|
| A field | `[Parameter]` | A prop | `input()` |
| `Output` | `EventCallback` | A callback prop | `output()` |
| `State` | A private field | `useState` | `signal()` |
| `Binding` | `@bind-Value` | A value and a callback | `model()` |
| `Vec<View>` | `RenderFragment` | `children` | `<ng-content>` |
| The id in `each(..)` | `@key` | `key` | `track` |
| `run` | `OnInitializedAsync` and `Dispose` | `useEffect` with its cleanup | `ngOnInit` and `ngOnDestroy` |
| `inject` | `@inject` | A context | `inject()` |

| Here | SwiftUI | Jetpack Compose | GPUI |
|---|---|---|---|
| A field | A `let` | A parameter | A field |
| `Output` | A closure | A lambda | `EventEmitter`, `cx.emit` |
| `State` | `@State` | `remember { mutableStateOf(..) }` | A field and `cx.notify()` |
| `Binding` | `@Binding` | A value and `onValueChange` | `Entity` |
| `Vec<View>` | `@ViewBuilder` | A `content` lambda | `ParentElement` |
| The id in `each(..)` | The `id` of `ForEach` | `key(..)` | `ElementId` |
| `run` | `.task { }` | `LaunchedEffect` | `cx.spawn` |
| `inject` | `@Environment` | `CompositionLocal` | `Global` |

You never say that something changed, and a part that comes out as before is not sent again.

## From React's hooks

| React | Here |
|---|---|
| Props | The parameters of the function |
| `useState` | `local("count", 0)`. It goes by its name, not by the order of the calls, so it may stand in an `if` |
| `useReducer` | A `State` and methods that change it, in a component |
| `useEffect` | `run`, in a component |
| `useContext` | `inject::<Riot>()`: one for the add-on, wherever the part stands |
| `useMemo` | A `Memo`, in a component or in the add-on's struct. It finds out by itself what it was made from |
| `useCallback`, `memo` | Nothing |
| `useRef` for an element | Nothing: a view is a value, and there is no element to hold |
| `key` | The id in `each(..)` |
| A hook of your own | A function that calls `local` |
