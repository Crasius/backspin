# Places

Everything an add-on adds is one line in `setup`. Type `app.` and the editor lists the places below.

```rust
fn setup(app: &mut Setup<Self>) {
    app.page("matches", "Matches", Self::matches).icon(Icon::TROPHY);
    app.clip_menu("Send to Discord", Self::send).needs_video();
}
```

## The window

| Line | What the user sees | Your method |
|---|---|---|
| `app.page("id", "Title", Self::page)` | A page with an entry in the navigation | `fn page(&self) -> View` |
| `app.command("New collection", Self::create).key("Ctrl+N")` | An entry in the command search, and a key | `fn create(&self)` |
| `app.status(Self::status)` | A word or an icon in the head of the window | `fn status(&self) -> View` |
| `app.first_start("Title", Self::step)` | A step when Backspin starts for the first time | `fn step(&self) -> View` |

## The wall of clips

| Line | What the user sees | Your method |
|---|---|---|
| `app.wall("cs2", "By match", Self::key, Self::heading)` | The clips of a game in groups, with a heading over each | `fn key(&self, clip: &Clip) -> Option<K>` and `fn heading(&self, clips: &[&Clip]) -> Heading` |
| `app.wall_head(Self::head).game("cs2")` | A strip above the wall of that game | `fn head(&self, game: &str) -> View` |
| `app.card(Self::card)` | Badges, a title or a line on a clip's card | `fn card(&self, clip: &Clip) -> Option<CardFace>` |
| `app.rail("Collections", Self::rail)` | A section in the list on the left | `fn rail(&self) -> View` |
| `app.shown_head(Self::shown)` | A head above the clips your own list line shows | `fn shown(&self, key: &str) -> View` |
| `app.wall_tool("Save as collection", Self::save)` | A button above the wall | `fn save(&self, clips: Vec<Clip>)` |

## One clip or several

| Line | What the user sees | Your method |
|---|---|---|
| `app.clip_menu("Send", Self::send)` | An entry in a clip's menu | `fn send(&self, clip: Clip)`, or `Vec<Clip>` for a selection |
| `app.clip_entries("Move to", Self::entries)` | Entries that depend on the clips | `fn entries(&self, clips: &[Clip]) -> Vec<Entry>` |
| `app.clip_details("Tags", Self::tags)` | A part of a clip's details beside the wall | `fn tags(&self, clip: &Clip) -> View` |
| `app.group_menu("Make a video", Self::film)` | An entry in the menu of a day or a group | `fn film(&self, clips: Vec<Clip>)` |

`.needs_video()` hides an entry where the video is not on this PC, `.needs_track(Track::Microphone)` where that sound is missing.

## The player

| Line | What the user sees | Your method |
|---|---|---|
| `app.player_panel("Match", Self::panel)` | A panel beside the player | `fn panel(&self, clip: &Clip) -> View` |
| `app.moments(Self::moments)` | More on the timeline, or more words about what is there | `fn moments(&self, clip: &Clip) -> Vec<Mark>` |
| `app.lane("Economy", Self::lane)` | A lane of its own under the timeline | `fn lane(&self, clip: &Clip) -> Vec<Mark>` |
| `app.overlay("id", "Title", Self::paint)` | A layer over the picture, in the player and in an export | `fn paint(&self, clip: &Clip, frame: Frame) -> Drawing` |

## Settings

| Line | What the user sees | Your method |
|---|---|---|
| `app.settings::<Prefs>()` | A page made from a struct | none: `#[derive(Settings)]` |
| `app.settings_page("Title", Self::page)` | A page you build yourself | `fn page(&self) -> View` |
| `app.game_settings("Title", Self::part)` | A part of a game's page | `fn part(&self, game: &str) -> View` |
| `app.quick("Title", Self::row)` | A row of the quick settings | `fn row(&self) -> View` |
| `app.tray("Title", Self::run)` | An entry in the tray's menu | `fn run(&self)` |

## A place of another add-on

An add-on can open places in its own views:

```rust
// league-of-legends opens one and says what it is about
app.opens("match");
region("match").about(&own.id)

// yours fills it, without either of you knowing the other
app.region("league-of-legends/match", Self::tips);
fn tips(&self, id: MatchId) -> View { .. }
```

## Without a place

- `app.on(Self::saved)` hears an event: `fn saved(&self, ClipSaved(clip): ClipSaved)`.
- `app.provide::<Tags>()` does something for other add-ons, `app.needs::<Tags>()` cannot do without it.
- `app.theme(Theme::dark([..]))` brings colours for your own pages.
- `app.works_in_background()` keeps it awake while no window is open.

## Names that stay

What the user moves, hides or gives a key is kept under the id of the place and your method, `clip-menu-send`. The words can change at any time. Before you rename the method, keep the old id: `app.clip_menu("Send", Self::post).id("clip-menu-send")`.
