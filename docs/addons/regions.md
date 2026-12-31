# Areas and regions

Every part of Backspin is an area with a name: the player, its picture, its timeline, a page of the settings. An add-on can stand beside one, around it or instead of it, and what it shows there can hold other areas again. A view of your own can open regions, and other add-ons do the same with those.

| Line | What the user sees |
|---|---|
| `app.beside(area::PLAYER_CONTROLS, Self::again)` | Yours beside what is there |
| `app.wrap(area::PLAYER_CONTROLS, "Key guide", Self::keys)` | What is there, with yours around it |
| `app.replace(area::PLAYER, "Coach", Self::player)` | Yours instead of it, once the user picked it |

All areas stand in the [reference](reference.md#the-areas-of-the-app), with what each takes. Type `area::` and the editor lists them. A line an area does not take does not compile: the picture is wrapped, never replaced.

What stands beside an area has no title to show there. Say one all the same, `app.beside(..).title("Build tips")`: the user reads it where only the name of yours fits, as behind "More".

## Around an area

`original()` is what stood there before. Put it where it goes, and yours beside, above or over it:

```rust
fn keys(&self) -> View {
    column((original(), small("Space plays, I and O set the ends")))
}
```

What several add-ons put around one area lies in each other. Whatever comes later in a `stack` lies over what is before it, for the eye and for the pointer.

## Instead of an area

The title is what the user picks it by. Your view can put every area that lies inside the one it replaces wherever it wants it, and leave out the rest:

```rust
fn player(&self, clip: &Clip) -> View {
    row((
        column((self.notes(clip), region(area::PLAYER_DETAILS).grow())).width(300.0),
        column((region(area::PLAYER_PICTURE).grow(), region(area::PLAYER_TIMELINE))).grow(),
    ))
}
```

- The areas are the app's own. Playing, cutting, the keys and the screen reader work as before, and what other add-ons have in an area comes with it.
- Say `.grow()` for a part that takes the room there is, as the picture does.
- What others have in an area you leave out stands behind a small "More" at the end of yours.
- `original()` works here too: a banner over the player as it was.
- An add-on that is switched on gets the areas nobody has. Where another one has it, yours waits, and gets it when that one is switched off or removed.

`addons/examples/coach` is a whole player of this kind.

## When you have nothing to say

Return `None`, and the area is as it was. The same happens while your add-on has not answered yet, when it stops, and when the user switches it off. So there is no loading state to draw.

```rust
fn after_an_ace(&self, clip: &Clip) -> Option<View> {
    let is_ace = clip.moments.iter().any(|moment| moment.is("ace"));
    is_ace.then(|| column((heading("Ace"), original().grow())))
}
```

## Regions of your own

Open one in `setup`, and put it into a view. `.about(..)` says what it is about, `.or(..)` what stands there by itself:

```rust
region("match").about(&this_match.id).or(self.scoreboard(this_match))
```

Anybody can now add to it, wrap it or replace it, and you do nothing more for that:

```rust
app.beside("league-of-legends/match", Self::tips);
app.replace("league-of-legends/match", "Bracket", Self::bracket);
```

```rust
fn bracket(&self, id: MatchId) -> View {
    column((title(format!("Match {id}")), original()))
}
```

- You write the short name, everybody else the one with your add-on's id before it.
- What it is about arrives as a value of its own type; a method that does not need it leaves it out.
- `match/below` is a region inside `match`. Whoever replaces `match` can put it into their view.
- Which of them other add-ons use you cannot see, so a name stays once it is out.

## How the others stand

What add-ons put beside each other stands one below the other. Whoever opens a region says it differently with one line, and the app does the rest at once:

```rust
region("match").about(&this_match.id).arrange(Arrange::Tabs)
```

| Way | How they stand |
|---|---|
| `Arrange::Below` | One below the other, as without the line |
| `Arrange::Beside` | In one row, each with the same width |
| `Arrange::Flow` | Beside each other, and on in the next line where the room ends |
| `Arrange::Grid(2)` | In so many columns |
| `Arrange::Tabs` | One at a time, with a tab for each; the one the user picked stays |
| `Arrange::Fold` | A line for each, which opens it |

`.titled()` puts the title of each over it. For anything else take a method. It belongs to the struct whose view opens the region, the add-on or a component, gets what the parts are called and puts each where it goes:

```rust
fn two_columns(&self, parts: &Parts) -> View {
    grid(2, parts.iter().map(|part| column((heading(part.title()), part.view()))))
}
```

```rust
region("match").about(&this_match.id).arrange(Self::two_columns)
```

- It runs again when an add-on comes or goes, and when a value it reads changes.
- `part.addon()`, `part.icon()` and `part.is_in(group::UPLOADS)` say more about a part. `Group::own(..)` there is a group of your own add-on; one of another is `Group::named("alpha/numbers", ..)`. What is in it nobody but the app sees.
- Which tab stands open is the user's to pick. `.tab(&self.tab)` lets you open one too: a `State<String>` with the `part.id()` it is of, which follows what the user picks.
- A part you leave out stands behind "More", one you gave yourself too. What is in a line the user closed or behind a tab has its place there.
- A key works for what the user can see: not in a closed line, not behind a tab.
- The heading goes with its part: while that has nothing to show, neither is there.

What stands instead of an area can do the same with what others put there. `added()` is where they go, and `.with(..)` adds parts of your own before them:

```rust
fn details(&self) -> View<Others> {
    added().with(original().titled("Clip")).arrange(Arrange::Tabs)
}
```

Tags and every other part of the details have a tab then, each from the add-on that had it.

A tab that opens on nothing helps nobody. When yours has something to say only now and then, tell the app with a method that is quick to answer:

```rust
app.beside(area::PLAYER_DETAILS, Self::notes).title("Notes").when(Self::has_notes);
```

```rust
fn has_notes(&self, clip: &Clip) -> bool {
    self.notes.get(clip.id.to_string()).is_some()
}
```

It has the arguments of your view. As long as it says no, there is no tab, no line and no heading, and the view is not asked.

## Values instead of views

A region takes views, and each add-on draws its own. When you want to draw what the others know, such as their marks on your timeline, open a point: a place for values of one type. It is a line in a small crate that all sides use, and says what it is about and what each add-on gives:

```rust
#[point("league-of-legends.match-marks/1")]
pub type MatchMarks = fn(MatchId) -> Vec<Mark>;
```

Whoever has some says so in `setup`, with a method of these types:

```rust
app.gives::<MatchMarks>(Self::marks);
```

```rust
fn marks(&self, id: MatchId) -> Vec<Mark> {
    self.wards.get(id.to_string()).unwrap_or_default()
}
```

You read it in a view, one `Gift` for each add-on that is on:

```rust
fn marks_of_others(&self, id: MatchId) -> View {
    let line = |gift: &Gift<Vec<Mark>>| match gift.value() {
        Some(marks) => text(format!("{}: {}", gift.addon(), marks.len())),
        None => small(format!("{} is on its way", gift.addon())).muted(),
    };
    column(gifts::<MatchMarks>(&id).iter().map(line))
}
```

- It works like a `State`: your view is drawn again when somebody answers, comes or goes, and when a value that the other method reads changes.
- Nobody waits for anybody. Whoever has not answered yet is there without a value.
- An add-on that is switched off or stops takes its own values with it, and nothing else.
- When you change the type, raise the number: `match-marks/2`. Whoever still gives to the old one is left out, and `cargo backspin dev` says so to both of you.
- 2,000 elements and 256 KB are the most one add-on gives, all its methods for a point together. Whoever gives more is left out until it fits, and `cargo backspin dev` says so.
- The method that gives can read other points, and the same one about something else: what lies in a clip may be made of what lies in the clips in it. A reading that leads back to where it began would never end and is refused, and so is a chain of more than eight. `cargo backspin dev` says so.
- You read as many as 64 at once. What there is no room for comes when you read something else no more.

`addons/examples/match-timeline` is a timeline of this kind, and `match-notes` puts notes on it.

## The library

An area of the library is about the wall: how the user narrowed it, how many clips that leaves, and the clips by their places. A list asks for those in view, so it is as quick with ten thousand clips as with ten:

```rust
fn table(&self, wall: &OnWall) -> View {
    list(wall.count, 32.0, |at| wall.clip(at).map(|clip| self.line(&clip).clip(clip.id)))
}
```

`.clip(clip.id)` makes a line, or anything else you draw, that clip to the app. A click opens it, a right click brings its menu with what other add-ons have there, and its keys work on it. Ctrl and Shift pick it with others, and it is dragged onto a collection or out of the window. You write nothing for any of that.

- A picked line is lit. To show that your own way, ask for it: `.when(Selected, ..)`.
- Shift picks every clip between the two lines as they stand on the screen, in whatever order you sort them, and Ctrl+A every clip you show.
- With a `.menu(..)` of its own, a line has that one in place of the clip's.
- `clip_grid(..)` shows the app's own pictures, and each of them is its clip in the same way.
- On a page of your own a click opens the clip too.
- While the wall has no clip, the app says so in its place, with the way on. Your view needs no line for that.

`addons/examples/clip-table` is a wall of this kind.

## In full screen

`area::FULL_SCREEN_TITLE` and `area::FULL_SCREEN_CONTROLS` are the two rows over a clip in full screen. They come with the pointer and go while the clip plays, and yours goes with them; its keys work on.

- Everything there is dark, in the light theme too, and so are the colours of your view.
- A row grows into the picture with what you put around it, up to a third of the screen.
- `area::FULL_SCREEN_END` is what stands there when the clip is over. Replace it, and the next clip does not open by itself.

## In a test

```rust
let player = app.replaced(area::PLAYER, clip);
assert!(player.sees("Notes"));
assert!(player.areas().contains(&"backspin/player/picture"));
assert_eq!(player.leaves_out(), ["backspin/player/controls", "backspin/player/actions"]);
```

`app.wrapped(..)` and `app.beside(..)` look at what stands around an area and beside it, and `.has_original()` says whether the area itself is still in it. For a region of another add-on, say what that is about:

```rust
let bracket = app.replaced("league-of-legends/match", &7);
assert!(bracket.sees("Match 7"));
```

Who stands in a region of yours you say yourself, here in one with tabs:

```rust
app.has_guests("match", [guest("Build tips", "Tips"), guest("Notes", "")]);
assert!(app.page("matches").sees("Tips"));
```

What others give to a point you say yourself too, `None` for what is still on its way, and what yours gives you ask for:

```rust
app.has_gifts::<MatchMarks>(&7, [("Build tips", Some(vec![Mark { at: 62 }])), ("Notes", None)]);
assert!(app.page("matches").sees("Notes is on its way"));
assert_eq!(app.gives::<MatchMarks>(&7), []);
```
