# Your own design

Every widget looks right without a word from you. This page is for the moment you want more: a card that lights up under the pointer, a dial of your own, a map you can click.

Nothing here runs per frame in your add-on. You say what a thing looks like and when, and the app does it, at once and also while your add-on is busy.

| You want | It is |
|---|---|
| Something ready to use | [The kit](#the-kit) |
| Colours, edges, corners, shade | [Looks](#looks) |
| Another look under the pointer, when picked, when narrow | [States](#states) |
| Things that move | [Motion](#motion) |
| Parts side by side, over each other, by the room there is | [Layout](#layout) |
| Click, Ctrl+click, double click, drag, wheel, keys | [Hands](#hands) |
| Put cards in order, move them elsewhere | [Drag and drop](#drag-and-drop) |
| More that opens, folds, follows the pointer | [Values in the app](#values-in-the-app) |
| A control nobody has built yet | [Your own controls](#your-own-controls) |
| A map, a diagram, a wheel | [Drawings](#drawings) |
| The same thing in many places | [Reuse](#reuse) |

## The kit

`kit::` has what many add-ons need, made of nothing but the words on this page. Each is one short file in `crates/backspin/src/view/kit`: read it, copy it, change it.

![The kit](pictures/kit.webp)

| For | Functions |
|---|---|
| Numbers | `chart`, `bars`, `spark`, `ring`, `shares`, `track` |
| Picking | `tiles`, `swatches`, `rating`, `knob`, `steps` |
| People and events | `avatar`, `presence`, `feed`, `counted`, `banner` |
| Room | `foldout`, `carousel`, `compare`, `breadcrumb`, `keycaps` |

`cargo backspin preview` shows them all, with every state side by side.

## Looks

```rust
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
```

What follows a view in this example is all there is to learn: a look is a chain of words, and **the later line wins**.

| Words | What they change |
|---|---|
| `.fill(..)` | The ground: a `Tone`, a `Color`, `Fill::along(90.0, [Color::Surface, Color::HOVER])`, `Fill::around(..)`, a picture, or a list of them over each other |
| `.edge(1.0, Color::Line)` | The line around it; `Sides::bottom(1.0)` for one side |
| `.corners(8.0)` | How round it is; `Corners::Card`, `Corners::Control` and `Corners::Round` follow the app |
| `.raised()`, `.floating()` | Its shadow |
| `.ink(..)` | Its words and icons, and those of all in it |
| `.letters(Letters::default().size(32.0).weight(800))` | Size, weight and spacing of its words |
| `.opacity(0.5)`, `.scale(..)`, `.turn(..)`, `.shift(..)` | It as a whole; nothing around it moves |
| `.cuts()`, `.part(..)` | What stands over its edges, or beyond a share of it, is not drawn |

Colours have names, not numbers: `Tone::Good`, `Color::Surface`, `Color::Tone(Tone::Accent).faded(0.2)`. So your view is right in light and dark, and in every theme the user puts on.

## States

`.when(state, |look| ..)` says what is different while something is so.

| Who knows it | States |
|---|---|
| The pointer and the keyboard | `Hover`, `Pressed`, `Focus`, `FocusSeen`, `FocusWithin`, `Dragged`, `CanDrop`, `DropOver`, `DropRefused` |
| The control | `Checked`, `Mixed`, `Open`, `Empty`, `Renaming`, `Unsent` |
| You, by a word on the view | `Selected`, `Disabled`, `Busy`, `Invalid`, `ReadOnly` |
| The surroundings | `narrow(520.0)`, `wide(..)`, `low(..)`, `high(..)`, `Light`, `Dark`, `LessMotion`, `WindowBehind`, `GameRuns`, `HostGone` |
| Your data | Any `bool`: `.when(this_match.is_won, ..)` |

- Join them with `&`, `|` and `!`: `.when(Hover & !Selected, ..)`.
- `within("match", Hover)` asks the nearest view around it with `.group("match")`. That is how a button appears while the pointer is anywhere on its card.
- `anywhere("Tide", Hover)` asks all that say `.group("Tide")`, wherever they stand: the line of a team in a chart lights up while the pointer is on its name below it, and the other way round.
- A look under the pointer changes paint only. `.when(Hover, |look| look.width(..))` does not compile, because a card that grows would push its neighbour under the pointer.
- `narrow` and `wide` ask for the room this view has, not for the window. The same card is right on a page and in the panel beside the player.

You never write what is always true: the ring around what has the keyboard, the pale look of what is disabled, less motion for who asked Windows for it.

## Motion

`.eases(120)` lets a look run to its new one in so many milliseconds, `.eases(Ease::spring(240))` with a little swing. `.appears(160, |look| look.opacity(0.0))` says where it comes from when it is new. What is `.gone()` folds away when it eases.

What moves by itself follows a `clock`:

```rust
fn pulse(&self) -> View {
    let beat = clock("beat", millis(1200)).repeats();
    icon(Icon::RECORD).opacity(beat.over(1.0, 0.3))
}
```

## Layout

| For | Words |
|---|---|
| Side by side, below each other | `row`, `column`, `wrap`; `.gap(..)`, `.pad(..)`, `.align(..)`, `.spread(..)` |
| As many columns as fit | `grid(1, ..).cells_from(280.0)`; one that takes two: `.span(2)` |
| Rows whose parts line up | `table(..)`, or `.columns([Column::Points(40.0), Column::Share(1.0), Column::Fit])` |
| Over each other | `stack(..)`, each at its place: `.at(1.0, 0.0)` is the top right. `.by(0.5, 0.0)` says which point of it stands there, its middle for a sign over a place on a map |
| How large | `.width(240.0)`, `.width(share(0.5))`, `.grow()`, `.min_width(..)`, `.max_width(..)`, `.ratio(16.0 / 9.0)` |
| Longer than the room | `scroll(..)`, across with `.scrolls(Scrolls::across())`; a head that stays: `.sticks()` |
| Thousands of rows | `list(count, 32.0, \|at\| ..)` makes those in view; `.head(..)` for the names of its columns |

A page that is two columns where there is room and one where there is not:

```rust
fn beside(&self) -> View {
    column((self.list(), self.details()))
        .when(wide(760.0), |look| look.across().gap(Space::Large))
}
```

Words and a badge over a picture, in the corners:

```rust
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
```

## Hands

```rust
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
```

The card is a [component](components.md) that knows its match, so no line has to say which one it is about. Two lines call a method of the card, and two are outputs: whoever made the card hears them.

One of these lines answers, never two: a click with the middle button runs `play_later` alone. A drag is no click any more, and neither is a hold.

Enter and Space click what has the keyboard, unless it has a line of its own for the key. A key is heard once, by the innermost that has it.

The outermost view of a page hears its keys from the start, before the user clicked anything: `column(..).on(Key::N, Self::new_note)`. Whatever has the keyboard goes before it, and what is typed into a field is typed.

| Gesture | Also |
|---|---|
| `Click`, `DoubleClick`, `Press`, `Release` | `.right()`, `.middle()`, `.back()`, `.forward()`, each with `.ctrl()`, `.shift()`, `.alt()`, or `.alone()` for none of them |
| `SingleClick` | A click no second one follows; it comes a moment later |
| `Hold` | `Hold.ms(900)` |
| `Drag` | `Drag.with_path()` for a pen |
| `Wheel` | What is around it does not scroll then |
| `PointerOver` | The handler gets a `bool`: it comes or it goes. For what you want to know, not for a look |
| `Key::DELETE`, `Key::S.ctrl()` | While the view or something in it has the keyboard; on the outermost view of a page also while nothing has it |

The handler gets a `HandAt` when it wants one: the place in points and in shares, where it began, how far it went, the keys, and in `.over` the key of the area it is on: the port a cable is let go over.

```rust
fn strip(&self) -> View {
    drawing(Drawing::new(600.0, 40.0)).on(Drag, Self::scrub).on(Wheel.ctrl(), Self::zoom)
}
```

```rust
fn scrub(&self, hand: HandAt) {
    if hand.phase == Phase::End {
        info(format!("from {} to {}", hand.from[0], hand.at[0]));
    }
}
```

A drag tells you its start, its end, and of what is between them as much as you keep up with. It never floods your add-on.

It ends with `Phase::Cancel` when nothing is meant by it: the user pressed Escape, or what they held is gone. Put back what you moved, and drop what you kept for the drag.

## Drag and drop

What carries a name can be dragged, and what takes it says so. The app does the rest: the picture under the pointer, the words beside it, the neighbours that make room, scrolling at the edge of a list, and the keyboard.

![Two cards on their way into the next column](pictures/drag.webp)

```rust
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
```

```rust
fn movable(&self, this_match: &Match) -> View {
    card(label(&this_match.champion))
        .drags(this_match.id)
        .drags_with(self.picked.get())
        .drags_as(chip(&this_match.champion))
        .takes_order("Move here", Self::moved_beside.with(this_match.id))
}
```

Your handler gets a `Carried`: `.item`, or `.all()` with what was picked and went along, and `.spot`, which is `Before`, `After` or `On`.

| You write | The user can |
|---|---|
| `.drags(this_match.id)` | take it in the hand |
| `.drags_with(picked)` | take all that is picked, when it is one of them |
| `.drags_as(chip(&this_match.champion))` | see past what they carry: this is under the pointer in place of the whole card |
| `.takes_items("Move to Sunday", ..)` | drop on it |
| `.takes_order("Move here", ..)` | drop before and after it |
| both, with `.takes_beside("Move here")` for the order | do either: at the edges beside it, in the middle on it |
| `.refuses([this_match.id], "It cannot go into itself")` | read why not; with `""` it is left to what is around it. `.refuses_on` and `.refuses_beside` say it for one of the two |
| `.takes_clips(\|count\| format!("Add {count}"), ..)` | drop clips from the wall |

- Before and after are above and below in a column, left and right in a row, a `wrap` and a `grid`. You do not say which.
- While a card is over the edge of another, the view is laid out as it will be after the drop: the neighbours glide aside, and the card stands there already, pale. When the user lets go it stays there until your handler has changed the state. If the handler changes nothing, all of it glides back.
- What comes from another view of yours has no card in this one, so a line marks its place.
- Alt and the arrows do the same as a drop: past the neighbour, or into the next column.
- `Dragged`, `CanDrop`, `DropOver` and `DropRefused` are states like any other. Without a word from you what is dragged fades where it stands.
- An `area` of a `drawing` is dragged and takes things with the same words. It stays where it is while it is carried.
- For parts that go anywhere on a surface there is `board`; for a hand of your own, `.on(Drag, ..)`.

In a test, `page.drag("Ahri", Spot::Before, "Jinx")` does it, and says why when it is refused.

## Values in the app

Some things need no add-on at all: whether more is shown, how far a slider stands while the user holds it, where the pointer is. They have a name in the view and live in the app.

```rust
fn more(&self) -> View {
    let more = flag("more");
    column((
        button("Details").on_click(more.flip()),
        self.details().when(more.is_off(), Roomed::gone).eases(160),
    ))
}
```

| Value | For |
|---|---|
| `flag("more")` | On or off: `.flip()`, `.on()`, `.off()` go into `.on_click(..)`, `.is_on()` and `.is_off()` into `.when(..)` |
| `value("gain", 40.0, 0.0..=100.0)` | A number that a `range` turns and other parts follow |
| `place("spot", [0.5, 0.5], [0.0..=1.0, 0.0..=1.0])` | Two of them: a place that a `point` moves; `.x()` and `.y()` |
| `clock("time", secs(2))` | Runs from 0 to 1; `.repeats()`, `.on_end(..)`. A `range` over it winds it while it runs |
| `pointer("chart")` | Where the pointer is over the view with that `.group(..)`; `.steps(7)` lets it stop at seven places, also by the arrow keys, and `.on(Click, over.picks(Self::round))` brings the number of the one it is at |
| `local("count", 0)` | A value of your add-on that belongs to this view and goes with it |

A look follows a value: `.turn(at.over(-135.0, 135.0))`, `.opacity(beat.along([..]))`. Words do too, `text(gain.says("{} %"))`, and colours: `.fill(gain.colors([(50.0, Tone::Good), (90.0, Tone::Bad)]))`.

To keep one for tomorrow, tie it to a `State` or a `Saved`: `flag("filter").of(&self.is_open)`.

What opens over a view hangs on a flag as well. Escape and a click beside it close it, and the keyboard finds in and back:

```rust
fn filter(&self) -> View {
    let open = flag("filter").of(&self.is_open);
    button("Filter").opens(&open, self.list()).on_click(open.flip())
}
```

`.hint("..")` is a tooltip of words, `.tip(view)` one of anything.

## Your own controls

You bring a face, the app does the rest: the pointer, the wheel, the arrow keys, the focus, and the words for a screen reader. The name comes first for that reason.

| Control | Is |
|---|---|
| `pressable("Open match", face)` | A button |
| `toggleable("Loud", &self.is_loud, face)` | A switch |
| `pickable("Fast", is_picked, face)` in a `walk(..)` | One of several |
| `range("Gain", &self.gain, 0.0..=100.0).face(..)` | A number: a knob, a scrubber, stars |
| `point("Colour", &self.color, [0.0..=1.0, 0.0..=1.0]).face(..)` | A place on a surface |

What lies in the face of a `range` goes before it. A mark on a timeline that hears a click is clicked, one with a drag of its own is dragged, and everywhere else the hand turns the number.

Five stars, by mouse, wheel and keyboard, in a dozen lines:

```rust
fn stars(&self) -> View<f64> {
    range("How good was it?", &self.stars, 0.0..=5.0).step(1.0).by(Turn::Cells(5)).face(|at| {
        let star = |stars: u8| {
            let is_on = at.at_least(stars);
            icon(Icon::STAR).ink(Color::Faint).when(is_on, |look| look.ink(Tone::Warning))
        };
        row((1..=5).map(star).collect::<Vec<_>>())
    })
}
```

One of a few tiles. Tab stops once, and the arrows go from tile to tile:

```rust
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
```

## Drawings

A `drawing` has units of its own and scales to its room. An `area` in it can do what a view can: it has a look with states, a name, a click, a drag.

```rust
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
```

Its form is a `.rect(..)`, `.circle(..)`, `.ring(..)`, `.polygon(..)` or a `.path(path([0.0, 40.0]).line([20.0, 10.0]))`. `.trim(0.0, 0.72)` draws a part of its line, as a progress does. What an area is shifted by counts in the units of the drawing.

A line that follows the pointer over a chart, and the day it is on:

```rust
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
```

## Reuse

A part of a view you need twice is a function. It takes what it shows and returns a `View`.

```rust
fn tile(style: Style) -> Style {
    style.pad(Space::Medium).corners(Corners::Card).fill(Color::Surface)
}
```

```rust
fn player(name: &str, kills: u32) -> View {
    row((picture(letters(name)).round().size(28.0), label(name).grow(), text(kills).number()))
        .styled(tile)
        .when(Hover, |look| look.fill(Color::HOVER))
}
```

`.styled(tile)` puts a look with a name on anything.

A part that also tells what the user did, or remembers something, is on a page of its own: [components.md](components.md).

## Dialogs and stages

What an add-on opens over the app is a component too:

| You want | Write |
|---|---|
| a dialog | `sheet::open("New folder", NewFolder::new())` |
| a few lines at what the user just clicked | `sheet::popup("Sort", Sort::new())` |
| all of the window, as the clip viewer has it | `sheet::stage("Old Mill, 8 : 5", Round::new())` |

What stands around its view is said in `impl Sheet`. The title, the X and Esc are there without a word:

```rust
impl Sheet for NewFolder {
    fn foot(&self) -> View {
        row((
            button("Cancel").on_click(sheet::close),
            button("Create").primary().on_click(Self::create),
        ))
    }
}
```

| Method | is | Without it |
|---|---|---|
| `head` | a line over the title | no line |
| `foot` | the buttons at the bottom right, which stay while the view scrolls | a dialog has Close |
| `width` | how wide a dialog is: `Width::Small`, `Normal` or `Wide` | `Normal` |
| `previous`, `next` | the arrows of a stage, each a button that leads on | no arrow |
| `keys` | what keys do while the user does not type; a stage names them at the bottom | only Esc |
| `unsaved` | what the user would lose if it closed now | it closes at once |

The cards of a stage are `surface(..)`. The last one has the title, the X and the foot. A view without one stands on a single card:

```rust
fn view(&self) -> View {
    row((surface(self.scene()).grow(), surface(self.notes()).width(348.0)))
}
```

The app asks before something is lost, with your sentence, whatever the user does to leave: Esc, the X, a click beside the cards, an arrow, closing the window. `sheet::close()` never asks:

```rust
fn unsaved(&self) -> Option<String> {
    (!self.note.get().is_empty()).then(|| "Your note is not saved.".to_owned())
}
```

- There is one stage at a time. Another one takes its place.
- Over the clip viewer the film pauses, and closing the stage leads back to it.
- `app::open(..)` opens a page or a clip under the stage, so close the stage first.
- When the add-on stops while its stage is open, the app says so there and offers to start it again. What was typed is gone then, so a long text belongs in a `Saved`.

A test opens what the user opens, and `app.sheet()` is what stands there:

```rust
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
```

`.shot("a round")` on it makes a picture with everything the app draws around it.

## Look at it, and test it

`cargo backspin preview` shows your views while you write them, in every state and width. `cargo backspin shot` writes them as pictures.

A test has the hands of a user:

```rust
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
```

| You write | The user |
|---|---|
| `.click("Save")`, `.by_hand("Ahri", Click.ctrl())` | does it to what is called so, by its words, its `.named(..)` or its key |
| `.hovers("Ahri")`, `.hovers_at("Gold", [0.8, 0.5])` | rests on it, or on a place of it |
| `.drag("Ahri", Spot::Before, "Jinx")` | carries one to the other and lets go |
| `.drags_over("Ahri", Spot::On, "Sunday")` | still holds it there: for a picture of what is in the hand |
| `.turns("Gain", 40.0)`, `.points("Colour", [0.2, 0.9])` | moves a `range` or a `point` |
| `.types_in("Search", "ahri")` | types into the field of that name |
| `.click("25 MB")`, `.set("Size", "25 MB")` | picks one of `segments`, `tabs` or a `select`; `.set("Loud", true)` and `.set("Length", 15.0)` for the others |
| `.presses(Key::N)` | presses a key: whatever has the keyboard hears it, as in the app |
| `.passes(secs(2))`, `.less_motion()`, `.sized(380.0, 700.0)` | waits, asked Windows for less motion, has so much room |
