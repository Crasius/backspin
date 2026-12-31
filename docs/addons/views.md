# Views

A view is a method that returns what is there right now. Backspin calls it again when something it read has changed, and draws the result with its own widgets.

```rust
impl Component for Matches {
    fn view(&self) -> View {
        let matches = self.matches.get();
        column((
            row((title("Matches"), spacer(), button("Reload").quiet().on_click(Self::reload))),
            matches.iter().map(|this_match| self.line(this_match)).collect::<Vec<_>>(),
        ))
    }
}
```

The struct has what the page remembers, and `setup` says where it stands:

```rust
#[component]
struct Matches {
    matches: State<Vec<Match>>,
    search: State<String>,
    only_wins: State<bool>,
}
```

```rust
app.page("matches", "Matches", Matches::new);
```

A page that remembers nothing, or shows only what the add-on holds, can be a method of the add-on: `app.page("week", "This week", Self::page)`.

## Building blocks

| For | Functions |
|---|---|
| Order | `row`, `column`, `wrap`, `grid`, `split`, `scroll`, `stack`, `spacer`, `divider` |
| Blocks | `card`, `section`, `table`, `setting` |
| Words | `text`, `small`, `label`, `heading`, `title`, `display`, `chip`, `stat` |
| Pictures | `icon`, `picture`, `asset("pictures/a.png")`, `letters("Ahri")`, `drawing`, `qr` |
| Input | `button`, `link`, `toggle`, `switch`, `check`, `field`, `number`, `slider`, `select`, `segments`, `tabs`, `menu`, `picker`, `board` |
| Many things | `list`, `keyed_list`, `item` |
| Of the app | `clip_grid`, `player`, `region`, `original` |
| Ready made | `kit::chart`, `kit::ring`, `kit::avatar`, `kit::tiles`, `kit::rating`, `kit::feed` and [more](design.md#the-kit) |
| Meanwhile | `progress`, `skeleton`, `empty` |

Children are a tuple, an array, a `Vec` or an `Option`. An `Option` that is `None` is simply not there:

```rust
fn line(&self, this_match: &Match) -> View {
    column((title(&this_match.champion), this_match.note.as_ref().map(|note| text(note))))
}
```

What follows a dot changes one thing about it: `.muted()`, `.strong()`, `.tone(Tone::Good)`, `.gap(Space::Small)`, `.grow()`, `.hint("..")`, `.disabled("why")`, `.menu([..])`. The [reference](reference.md#widgets) has every widget with what it takes, and everything that can follow one. Looks of your own, states such as `Hover`, motion, every kind of click and controls nobody has built yet are on a page of their own: [design.md](design.md).

- Rows of `setting(..)` share one card. In a `card(..)` put them straight into it, `card((setting(..), setting(..)))`: in a `column` between them they would have a card of their own.
- `column(empty(..)).align(Align::Center)` puts what an empty page says into its middle.
- A method whose ways are of different types says `.into_view()` in each: `Some(clip) => Desk::new(clip).into_view()`.

## State

| Type | Lives | For |
|---|---|---|
| `State<T>` | while the user looks at the add-on, or it works | what is typed, picked, just loaded |
| `State<T>` in a [component](components.md) | while the component is shown | what one row or one card remembers |
| `Saved<T>` | for good | one value of the add-on |
| `SavedMap<T>` | for good | values by a key; a change draws only the views that read that key |
| A `#[fact]` struct | with the clip | what the add-on knows about a clip; it moves with the clip |

What is half typed on a [page of its own](components.md#a-page-of-its-own) is still there when the user comes back to it. [Who forgets when](components.md#who-forgets-when) stands in one table.

All of them change through `&self`: `self.goal.set(..)`, `self.goal.update(|goal| goal.clips += 1)`. A `SavedMap` takes the key first: `self.notes.set(&id, note)`, `self.notes.update(&id, |note| note.stars += 1)`, `self.notes.get(&id)`.

While a handler waits at an `await`, others run. So never read a value, wait and write it back: `update` changes it as it is now, and `try_update` leaves it alone when the change is refused.

When no view of it is open, nothing it started goes on and no game of its own runs, an add-on rests about 12 seconds later: it takes no memory until it is needed again, and begins with a fresh `State`. Once the user did something in it, it stays for as long as a window of Backspin is open, so what they typed an hour ago is still there. What an add-on changes by itself does not keep it, and neither does opening its page. Try a new start with `app.started_again()` in a test. Whatever should be there tomorrow is a `Saved`.

A view only reads. What it finds missing it does not fetch itself: a handler, an event or the `run` of a component does. `cargo backspin pack` and `cargo backspin dev` show every place once and name the view that breaks this.

`app::now()` is a snapshot: time alone draws nothing again. A view that says "three minutes ago" says it until something else it read changes.

Three changes in one handler are one drawing. A view that comes out as before costs a few bytes.

### A saved struct gets a new field

What was saved before lacks the field, so say `#[serde(default)]` above it:

```rust
#[data]
struct Goal {
    clips: u16,
    /// New. In what was saved without it, it is empty.
    #[serde(default)]
    note: String,
}
```

Without that line the old value cannot be read. The add-on then begins with a fresh one, the old one is kept beside it as `Goal.unreadable`, and the log says so. A `#[fact]` that cannot be read is not there: `clip.fact()` gives `None`.

A value is saved under the name of its struct. When you rename the struct, `Saved::named("Goal")` in the add-on's `Default` finds the old one.

## Parts the user arranges

`board` shows parts the user takes, moves and sizes. The app does the dragging, the lines they land on and the arrow keys, and tells you where a part ends:

```rust
let parts = self
    .keys
    .get()
    .into_iter()
    .map(|key| board_part((&key.id, &key.name), key.at, key.size, key.drawing()));
board([660.0, 264.0], parts)
    .step(11.0)
    .picked(self.chosen.get())
    .on_pick(Self::choose)
    .on_change(Self::placed)
```

`placed` gets a `Placed` with the part's key, corner and size. Keep them and show the part there; a place you do not keep springs back.

## Input that belongs to a value

```rust
row((field(&self.search).placeholder("Search"), toggle(&self.only_wins)))
```

A field writes into its `State` by itself, and every view that reads it follows. Take `.on_change(Self::typed)` when there is more to do.

## Handlers

```rust
button("Reload").on_click(Self::reload),
button("Open").on_click(Self::open.with(this_match.id)),
item(&this_match.champion, ()).on_rename(Self::rename.with(this_match.id)),
```

The methods get what stands in the brackets, and behind it what the user did: `fn reload(&self)`, `fn open(&self, id: Id)`, `fn rename(&self, id: Id, name: String)`.

A handler may be `async`, may return `Result`, and may leave out what it does not need. While an `async` one waits, everything else goes on.

## Long lists

`list(count, height, |at| ..)` asks only for the rows that are on the screen, so a thousand matches cost what twenty do. Make it in the `view` that shows it: one from a `Memo`, from a handler or from the page behind a dialog never gets more than its first 40 rows, and the log says so. Hand over a component that makes the list instead.

## Look things up once

A view is made anew when something it read has changed. What every line needs is best gathered once before the lines are made, and handed to each of them. The rail of `organise` asks which names are already taken:

| The rail with | Every line searches | Gathered once |
|---|---|---|
| 20 collections | 0.5 to 1 ms | 0.5 ms |
| 50 collections | 4.5 to 8 ms | 1.4 ms |
| 300 collections | 0.8 to 1.3 s | 9 ms |

The time of one drawing of the rail, on a desktop PC. With twenty collections nobody sees the difference, so try a view with hundreds of lines too.
