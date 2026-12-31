# A player in your view

`player(clip)` is Backspin's player with a clip, on a page, in a panel or in a dialog of yours. You can take it as it is, or put its parts where you want them and steer it with buttons of your own.

```rust
fn whole(&self) -> View {
    player(self.clip).into_view()
}
```

That is the picture with the app's controls below it: play, one picture back and on, the time, the speed and the volume.

A clip whose video is only in the user's storage plays from there, and the picture says so while it waits. `is_here` tells you which ones those are:

```rust
fn with_its_place(&self, clip: &Clip) -> View {
    let is_in_storage = !clip.is_here;
    column((player(clip.id), is_in_storage.then(|| small("Plays from your storage"))))
}
```

## Its parts

Call `player(clip)` once and ask it for what you need. All parts belong to the same player:

```rust
fn view(&self) -> View {
    let player = player(self.clip);
    column((
        player.picture().grow().on_click(player.play_or_pause()),
        player.strip(),
        row((player.play_button(), text(player.time_text()).number())),
    ))
}
```

| Part | What the user sees |
|---|---|
| `player.picture()` | The picture alone. A click on it does what you say |
| `player.strip()` | The clip's pictures in a row, with the playhead they drag |
| `player.controls()` | The app's bar, as below the whole player |
| `player.play_button()` | The round button of that bar |

## Steer it

Each of these goes where a handler goes: on a click, a key or an entry of a menu.

| Write | What it does |
|---|---|
| `player.play()`, `player.pause()`, `player.play_or_pause()` | Plays or stands still |
| `player.go_to(secs(12))` | Goes there, and plays on if it plays |
| `player.step(1)`, `player.step(-1)` | One picture on or back. It stands there |
| `player.speed(0.5)` | Half as fast. The app takes the nearest speed it has, from 0.25 to 2 |

Two things on one click stand in brackets. A note that goes to its place and plays from there:

```rust
fn note_line(&self, note: &Note, player: &Player) -> View {
    let jump = (player.go_to(note.time), player.play());
    row((button(note.time.to_string()).quiet().on_click(jump), text(&note.text).grow()))
}
```

The app does all of it by itself, so it answers at once, also while your add-on is busy.

**Only the user starts a clip.** There is no call that plays one by itself, neither when a page opens nor from a handler that waited. A pointer that only comes over something starts none either: `go_to` shows the picture at that time then.

## Ask for its time

A handler learns where the clip is when the user does something: a click, a key, an entry of a menu, the pointer that comes over a view. `with_time` hands it the time they see at that moment:

```rust
fn new_note(&self, player: &Player) -> View {
    button("New note").on_click((player.pause(), player.with_time(Self::begin_note)))
}

fn begin_note(&self, time: Span) {
    self.new_note_at.set(Some(time));
}
```

## Follow its time

What only looks different while the clip plays needs no handler. The app draws it with every picture, and your code does not run for it:

| Write | What follows |
|---|---|
| `text(player.time_text())` | The time as words, `0:24`. With `.decimals(2)` it is `0:24.15` |
| `.when(player.is_playing(), ..)` | A look while it plays |
| `.when(player.is_between(start, end), ..)` | A look while it is in that part |
| `.at(player.time().over(0.0, 1.0), 0.0)` | A place, a width or a colour that goes with the clip |

The line of a scene lights up while the scene plays, and a click on it plays the scene:

```rust
fn scene_line(&self, scene: &Scene, player: &Player) -> View {
    let line = row((text(&scene.name).grow(), text(time_text(scene.start)).number()));
    pressable(&scene.name, card(line))
        .when(player.is_between(scene.start, scene.end), |look| look.edge(2.0, Tone::Accent))
        .on_click((player.go_to(scene.start), player.play()))
}
```

A time that stands still is `time_text`. It is written as the user's language writes it, here `0:11.00` or `0:11,00`:

```rust
fn part_length(&self) -> View {
    let length = self.end.get() - self.start.get();
    text(("You keep ", time_text(length).decimals(2)))
}
```

## A timeline of your own

A [`range`](design.md#your-own-controls) over the player is a timeline: a drag on it goes through the clip, and its face follows while the clip plays.

```rust
fn timeline(&self, player: &Player, length: Span) -> View {
    range("Time", player, 0.0..=length.secs())
        .face(|time| {
            let so_far = column(()).width(share(time.over(0.0, 1.0))).height(6.0);
            stack(so_far.fill(Tone::Accent)).width(share(1.0)).fill(Color::Line)
        })
        .into_view()
}
```

## Play one part again and again

Say it where you make the player. The part is a value of yours, so two buttons are enough to set it:

```rust
fn part_player(&self) -> Player {
    player(self.clip).repeats(self.start.get()..self.end.get())
}
```

```rust
row((
    button("Set start").on_click(player.with_time(Self::set_start)),
    button("Set end").on_click(player.with_time(Self::set_end)),
))
```

- The user can still go beyond the part. The clip stands there, and playing begins at the start of the part again.
- A part that ends before it starts is none: the whole clip plays.
- `.starts_at(time)` says where the clip stands at first. When the time you say there changes, the player goes to it.
- `.tracks(&[Track::Game])` plays only these tracks of its sound.

## Hear of it

| Write | Your method hears |
|---|---|
| `.on_reach(times, Self::enter_scene)` | That playing came to one of these times, and which: `fn enter_scene(&self, index: usize)` |
| `.on_settle(Self::show_scene_at)` | Where the picture stands after the user paused, took a step or let go of the timeline: `fn show_scene_at(&self, time: Span)` |

What the user drags over by hand does not count for `on_reach`. One player tells of up to 256 times.

## Beside the clip that is open

In the panel, the details or a view in the place of the player, `player(clip.id)` is the player the user already sees. Your buttons steer that one, and a click on a note there goes to its place in the big picture. The clip, the part it keeps and its sound are the user's there, so `starts_at`, `repeats` and `tracks` change nothing. `addons/examples/coach` is made this way. A stage over the app has a player of its own, as in `addons/examples/workbench/src/trim.rs`, which cuts a clip.

## More than one

- **One plays at a time.** When the user starts another one, the first stands still and keeps its place. That goes for the clip viewer too.
- **The same clip is the same player**, however often a view asks for it, so a method can return it. For the same clip twice beside each other, put each into a room of its own: `scope("left", || player(clip))`.
- A view has up to 8 players. A clip opens when the user first plays it, and closes with your view.
- How loud clips are is the user's own setting, the same everywhere.
- When a clip cannot be played, the picture says why, and the next click tries again.

A component takes a player like any other input, as `player: Player`.

## In a test

Nothing in a test waits for a real clip:

```rust
let ace = app.clip(Clip { length: secs(20), ..clip("cs2") });
let mut page = app.player_panel(ace);
page.player_at(secs(12)).click("New note");
page.plays(secs(3));
assert_eq!(page.player_time(), secs(15));
```

| Write | The user |
|---|---|
| `.player_at(secs(12))` | goes to this time |
| `.plays(secs(3))` | plays it for so long and pauses it |
| `.player_time()` | sees it stand here |
