# Add-ons

An add-on is one struct with plain methods. `setup` says where it adds something, the methods do it, and Backspin draws it with its own widgets, so it looks and behaves like the rest of the app without a line about looks. When you want your own, [design.md](design.md) has the words for it.

| Page | What it answers |
|---|---|
| This page | From nothing to an add-on in your Backspin, in five minutes |
| [places.md](places.md) | Where an add-on can add something, with the line that does it |
| [regions.md](regions.md) | How you add to a part of Backspin itself, wrap it or show it your own way, and how others add to yours |
| [views.md](views.md) | How a view is built, and why it is always up to date |
| [components.md](components.md) | Parts of a view that you use again: a function, or a component with inputs, outputs and a state |
| [design.md](design.md) | Your own look: states such as hover, motion, layout, every kind of click, controls and drawings of your own |
| [player.md](player.md) | A player in your view: play, stop, go to a place, know the time |
| [reference.md](reference.md) | What a `Clip`, a `Heading`, an error and the others hold, and the names of the icons |
| [games.md](games.md) | What each game writes on its clips, and how you read it |
| [cookbook.md](cookbook.md) | Settings, the internet, long work, videos, other add-ons, tests |
| [languages.md](languages.md) | Your words in English, German and Spanish |
| [for-prism-people.md](for-prism-people.md) | The same ideas under the names you know from WPF and Prism |

## Your first add-on

You need Backspin 0.8 or later, open, and Rust ([rustup.rs](https://rustup.rs)). Two commands set it up for add-ons; the second builds the tool and takes a few minutes:

```
rustup target add wasm32-wasip1
cargo install --git https://github.com/Crasius/backspin backspin-tool
```

Then, in any folder:

```
cargo backspin new clip-goal page
cd clip-goal
cargo backspin test
cargo backspin dev
```

Backspin now has an entry `Clip goal` in its navigation, which opens your page. Leave `dev` running, open `src/lib.rs`, change something in it and save: the page changes a moment later. Its words are in `locales/en.json`, and a changed word shows as fast.

In Backspin's own repository the tool is there already: `cd addons`, then `.\backspin.cmd dev clip-goal`, with the name of the add-on.

This is all of it:

```rust
use backspin::prelude::*;

#[derive(Default)]
pub struct ClipGoal {
    /// `Saved` is still there tomorrow. A view that reads it is drawn again when it changes.
    goal: Saved<Goal>,
}

#[data]
struct Goal {
    clips: u16,
}

impl Default for Goal {
    fn default() -> Self {
        Self { clips: 10 }
    }
}

impl Addon for ClipGoal {
    /// What it adds to Backspin. Nothing runs here; it is asked once, when the package is made.
    fn setup(app: &mut Setup<Self>) {
        app.page("week", t!("addon.name"), Self::page).icon(Icon::TARGET);
    }
}

impl ClipGoal {
    fn page(&self) -> View {
        let week = clips::find().since(app::now() - hours(24 * 7)).all();
        let goal = self.goal.get().clips;
        column((
            title(t!("week", clips = week.len(), goal)),
            progress(week.len() as f32 / f32::from(goal)),
            row((
                button(t!("less")).quiet().on_click(Self::one_less),
                button(t!("more")).on_click(Self::one_more),
            )),
            clip_grid(week.iter().map(|clip| clip.id)),
        ))
    }

    fn one_more(&self) {
        self.goal.update(|goal| goal.clips += 1);
    }

    fn one_less(&self) {
        self.goal.update(|goal| goal.clips = goal.clips.saturating_sub(1).max(1));
    }
}

backspin::export!(ClipGoal);
```

| In the code | What it is |
|---|---|
| `#[data]` | A struct that can be saved |
| `Saved<Goal>` | A value that is still there after a restart |
| `t!("week", ..)` | The words with the key `week` in `locales/en.json`, with their values filled in |
| `clips::find()` | Asks the library for clips |
| `column`, `title`, `button` | Widgets. A method that returns a `View` puts them together |
| `backspin::export!` | Says which struct the add-on is |

What you did not have to write: nobody registers the page anywhere else, nobody tells it to redraw, nobody loads or saves the goal. Save a clip while the page is open and the number goes up. The words are in `locales`, so the page speaks German to a German user.

## Three rules

1. **A view only reads.** Change things in a handler. Backspin tells you in the terminal when a view does more.
2. **`?` is enough.** An error of a handler becomes one line for the user, and the terminal has the rest.
3. **What you hold, you hold.** A job, a recording or an offer ends when it is dropped, and everything ends with the add-on.

## The tool

Every command begins with `cargo backspin`. Without a name it works on the add-on whose folder you are in.

| Command | What it does |
|---|---|
| `cargo backspin new <name>` | A new add-on that already does something, with its test. It asks what it starts with: a `page`, groups on the `wall`, an entry in a `clip`'s menu, a `command` with a key, or a `theme`. `--title "KD tracker"` says what the user reads, where the folder's name is not it |
| `cargo backspin dev [name]` | Builds on every save and hands the result to the running Backspin. The add-on's log and its errors stand in the terminal |
| `cargo backspin test [name..]` | Runs its tests, and names what a language lacks. No Backspin, no game, no internet, no waiting |
| `cargo backspin preview [name..]` | A window with every view a test hands over with `.shot("a name")`, new on every save, and with the kit's components. Backspin does not have to run |
| `cargo backspin shot [name..]` | Draws the same views into `target/shots`, dark or with `--light` |
| `cargo backspin check [name..]` | Says what is wrong with it, whom it needs, what it adds, and what of that this Backspin does not show yet. Makes no package |
| `cargo backspin pack [name..]` | Makes one file you can give to others, `clip-goal-0.1.0.bspaddon`, and says what it adds, under which ids, and what it may do. They open it with "Install from a file" under Settings, Add-ons |

### See a view without Backspin

A test already has the clips and the state that make a view worth a look. Hand it over there with `app.page("week").shot("a full week")`, once for each way it can stand: `app.page("week").sized(380.0, 700.0).hovers("One more").shot("narrow")`.

It is drawn as it stands in the test: with the room `sized` gives it, the pointer where `hovers` puts it, the keyboard where `focuses` puts it, and every clock where `passes` left it.

`cargo backspin preview` keeps these views open while you work:

- **On a save** it builds and shows the new ones, about a second later. If the build fails, the view before stays and the error stands over it.
- **Widths and Dark/Light** are in the head. Pull the edge of the view for any other width.
- **States** puts every state the view can be in side by side: hover, pressed, focus, disabled and what else it answers to.
- **Inspect** (F12) says of what is under the pointer where you wrote it, how large it is and which line of its look counts. A click holds it.
- **Several add-ons at once** stand together: `cargo backspin preview league-of-legends build-tips` shows in the regions of the one what the other's tests show there, in tabs or whatever its owner chose. A save of either is seen in both. `cargo backspin shot` draws them the same way.
- **A click in the view** says at the foot what your add-on would get. The kit's components answer it.

For pictures of the same, `cargo backspin shot --states hover,focus --widths 380,1100` draws one of each: `narrow-0380-hover.png`.

## What is in the folder

```
clip-goal/
  Cargo.toml        its version, its icon and the version of the SDK
  locales/en.json   its words, with its name and its sentence
  locales/de.json   the same in German, and es.json in Spanish
  src/lib.rs        the add-on and its tests
  pictures/         pictures it shows: asset("pictures/ahri.png")
```

`[package.metadata.backspin]` in `Cargo.toml` holds one of the app's icons. Everything else about it stands in `setup`; there is no second list to keep in step.

## A theme needs no code

`cargo backspin new my-colors theme` makes a folder with one file, `addon.json`. It names the colours it changes, for dark and light, and the rest stays as it is. `addons/examples/theme-hearth` and `addons/examples/theme-blueprint` are two of them.

## What an add-on may do

It runs in a sandbox of its own, in a program apart from the app and the recorder. A view that takes long never holds up a frame, and an add-on that crashes is started again with what it had saved. After three crashes in ten minutes it pauses until the user starts it.

It has no access to the PC beyond what `setup` asks for with a reason the user reads:

```rust
app.may_reach("discord.com", "to send the clip");
app.may(Permission::SendClips, "when you pick Send to Discord");
```

A password or a key is a `Secret`: Windows keeps it, and it goes into a request at the moment it is sent. The add-on itself never sees it.

## While Backspin runs

Nothing about an add-on needs a restart. The app stays open and a recording goes on.

| What happens | What it means for yours |
|---|---|
| Switched on | It starts with the first thing it is needed for |
| Switched off | Its views, jobs and requests end at once |
| Replaced by a new version, or saved under `cargo backspin dev` | The new version is checked beside the old one and then takes its place. An event the old one had not heard yet reaches the new one |
| A permission taken back | It holds from that moment on |
| Crashed | It starts again by itself |
| Removed | It is gone from the app at once |

What is `Saved`, its settings and its facts outlast all of these, a removal too. What stood in a `State` begins anew.

That holds for a game too: the recorder takes new rules over while the game runs ([games.md](games.md#who-finds-a-moment)).
