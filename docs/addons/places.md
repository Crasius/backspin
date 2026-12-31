# Places

Everything an add-on adds is one line in `setup`. Type `app.` and the editor lists the places below. The parts of Backspin itself, to add to, wrap or replace, have a page of their own: [regions.md](regions.md).

```rust
fn setup(app: &mut Setup<Self>) {
    app.page("matches", "Matches", Self::matches).icon(Icon::TROPHY);
    app.clip_menu("Send to Discord", Self::send).needs_video();
```

What can follow such a line, `.icon(..)`, `.key(..)`, `.game(..)`, `.needs_video()` and more, stands in the [reference](reference.md#a-place-after-the-line-that-adds-it).

## The window

| Line | What the user sees | Your method |
|---|---|---|
| `app.page("id", "Title", Self::page).key("Ctrl+Shift+A")` | A page with an entry in the navigation, and a key that opens it | `fn page(&self) -> View` |
| `app.command("New collection", Self::create).key("Ctrl+N")` | An entry in the command search, and a key | `fn create(&self)` |
| `app.status(Self::status)` | A word or an icon in the head of the window | `fn status(&self) -> View` |
| `app.first_start("Title", Self::step)` | A page of its own when Backspin starts for the first time, after the app's own | `fn step(&self) -> View` |

## The wall of clips

<picture>
  <source media="(prefers-color-scheme: light)" srcset="pictures/wall-light.webp">
  <img alt="The wall, with what add-ons put there: app.page, app.wall, app.card, app.rail" src="pictures/wall.webp">
</picture>

| Line | What the user sees | Your method |
|---|---|---|
| `app.wall("cs2", "By match", Self::key, Self::heading)` | The clips of a game in groups, with a heading over each | `fn key(&self, clip: &Clip) -> Option<K>` and `fn heading(&self, clips: &[&Clip]) -> Heading` |
| `app.wall_head(Self::head).game("cs2")` | A strip above the wall of that game | `fn head(&self, game: &str) -> View` |
| `app.card(Self::card)` | Badges, a title or a line on a clip's card | `fn card(&self, clip: &Clip) -> Option<CardFace>` |
| `app.rail("Collections", Self::rail)` | A section in the list on the left; a line of it puts its clips on the wall with `.shows(..)` | `fn rail(&self) -> View` |
| `app.shown_head(Self::shown)` | A head above the clips your own list line shows, which stays while they scroll | `fn shown(&self, key: &str) -> View` |
| `app.wall_tool("Save as collection", Self::save)` | A button above the wall; with `.needs_filter()` one in the filter, there while it narrows the wall; it rests while the add-on's own list beside the wall has no menu | `fn save(&self, clips: Vec<Clip>)`, or `OnWall` with the filter too |

What stands over a group has one form for every game: a title, a line behind it, chips, small pictures and a small drawing.

```rust
fn heading(&self, runs: &[&Clip]) -> Heading {
    let line = Drawing::new(96.0, 24.0).line(vec![[2.0, 21.0], [94.0, 3.0]], 2.0, Tone::Accent);
    Heading::new(runs[0].session("scenario").unwrap_or_default())
        .line(format!("{} runs", runs.len()))
        .drawing(line)
}
```

The points of a drawing begin at its top left, and the clips come newest first. `.single_game_view(..)` puts a view of your own in place of the whole heading while only this game is on the wall.

A line of the rail ends with its count. The method that says its clips is asked once the user comes to the line, and again when they change:

```rust
fn best(&self) -> Vec<ClipId> {
    clips::find().tag("best").all().iter().map(|clip| clip.id).collect()
}

fn rail(&self) -> View {
    item("Best", ()).trailing(self.best().len()).shows("best", "Best clips", Self::best)
}
```

## One clip or several

<picture>
  <source media="(prefers-color-scheme: light)" srcset="pictures/menu-light.webp">
  <img alt="A clip's menu with an entry of app.clip_menu below Play" src="pictures/menu.webp">
</picture>

| Line | What the user sees | Your method |
|---|---|---|
| `app.clip_menu("Send", Self::send)` | An entry in a clip's menu | `fn send(&self, clip: Clip)`, or `Vec<Clip>` for a selection |
| `app.clip_entries("Move to", Self::entries)` | Entries that depend on the clips | `fn entries(&self, clips: &[Clip]) -> Vec<Entry>` |
| `app.clip_details("Tags", Self::tags)` | A part of a clip's details beside the wall | `fn tags(&self, clip: &Clip) -> View` |
| `app.group_menu("Make a video", Self::film)` | An entry in the menu of a day or a group | `fn film(&self, clips: Vec<Clip>)` |

`.needs_video()` keeps an entry from being picked where the video is not on this PC, `.needs_track(Track::Microphone)` where that sound is missing. The menu says why.

Say what an entry belongs to, and it stands where Backspin would have it:

```rust
app.clip_menu("Send to Discord", Self::send).group(group::SHARE);
```

| Group | For an entry that | Stands |
|---|---|---|
| `group::SHARE` | gives it to somebody or to another device | right under Play, with a line below |
| `group::ORGANISE` | sorts the clip | after Rename; in `clip_details` between the name and the facts |
| `group::MAKE` | makes something new from it | after Export and Re-encode |
| `group::ABOUT` | shows what the clip belongs to: its match, its run | above Delete, between two lines |
| `group::UPLOADS` | copies it to another place | one line "Uploads" below what makes something new, which opens them |
| `group::EXPORT` | is a way for an export | under the presets of Export, also in the player and the trim, where it gets the whole clip too |

An entry without a group stands above Delete. The entries of the first four stand in the menu itself, yours below each other in the order you add them. Where several add-ons have some, they fold into one line with the group's word. A key works for an entry that is folded away too. These menus show words alone, so an entry needs no icon.

[Groups of your own](#what-belongs-together) work here as well, and everywhere else where several add-ons meet.

An entry can say more about itself:

```rust
app.clip_menu("Add to collection", Self::collect)
    .key("C")
    .icon(Icon::STACK)
    .group(group::ORGANISE)
    .changes_clip()
    .for_many(|count| format!("Add {count} clips to collection"))
    .in_selection_bar("Collect", "Add to a collection (C)", |count| {
        format!("Add the {count} clips selected to a collection")
    });
```

- `for_many` has its words on a selection: "Add 3 clips to collection".
- `in_selection_bar` gives it a button in the bar that shows while clips are selected. Its key then works on the selection wherever the keyboard is; the key of any other entry needs a clip that has the keyboard.
- `changes_clip` lets it rest while another change of the clip is being saved.
- `one_clip` on `clip_entries` asks about the clip whose menu it is, also in the menu of a selection.
- `key` on `clip_entries` is the key of the first of its entries that does something. The others say their own: `entry("Small", ..).key("Ctrl+M")`. Both work without opening the menu, on the clip that has the keyboard: your method runs as the keyboard comes to it.

An entry of `clip_entries` can run by itself and have its other ways beside it, the one it runs as with a check mark:

```rust
fn links(&self, _: &[Clip]) -> Vec<Entry> {
    let link = entry("Share link", Self::share.with(Quality::Best))
        .variants([
            entry("Original", Self::share.with(Quality::Best)).detail("1080p60").checked(true),
            entry("Small", Self::share.with(Quality::Small)).detail("720p60"),
        ])
        .note("Clips over 10 minutes are cut");
    vec![link]
}
```

What an entry opens with `sheet::popup` stands at the clip it was picked on, and the clip gets the keyboard back when it closes. `app::open_details(clip)` opens the panel with a clip's details; a field in your part of it takes the keyboard when it is `.focused()`.

`clips::tag` and the others that change clips leave it to the app to say when one does not take it. To say it yourself, change them with `clips::change(op).await`: the clips that could take it have it, and `app::tell_failed(words, Some(Target::Folder(clip)), true).await` gives the line a button that opens the clip's folder and one that says `true` when the user wants it tried again.

## What belongs together

A group has a name, and everybody who says it is in it. Nobody makes a menu for the others to join, and nobody needs to know who else is there:

```rust
app.clip_menu("NAS", Self::upload).group(group::UPLOADS).alone("Upload to the NAS");
```

With another storage on, the clip's menu has one line "Uploads" with "NAS" and "S3" in it. While yours is the only one, the line is "Upload to the NAS". It stays so for every clip: an add-on counts while it is on, whether it takes this clip or not.

Make one yourself where Backspin has none:

```rust
let backups = group::UPLOADS.sub("backups", "Backups");
let export = Group::own("export", "Tables").icon(Icon::STACK);
let friends = Group::named("friends", "Friends");
```

| | Who is in it |
|---|---|
| `Group::own("export", ..)` | your add-on alone, whatever others call theirs |
| `Group::named("friends", ..)` | every add-on that says `friends` |
| `group::UPLOADS.sub("backups", ..)` | every add-on that says `backups` below Uploads |

The key decides, never the word: you can translate it. Entries that you make anew for each clip say their group too:

```rust
fn ways(&self, _: &[Clip]) -> Vec<Entry> {
    let backups = group::UPLOADS.sub("backups", "Backups");
    let daily = entry("Every day", Self::plan.with(1));
    vec![backups.of([daily, entry("Every week", Self::plan.with(7))])]
}
```

The place decides how a group looks:

| Place | A group is |
|---|---|
| `clip_menu`, `clip_entries`, `group_menu`, the menus in your own views | a line that opens its entries |
| `page` | one entry of the navigation, with a switch between the pages on top. The matches of the games are one: `.group(group::MATCHES)` |
| `settings_page` | one item of the sidebar, with the switch in its head |
| `wall_tool`, `in_selection_bar` | one button that opens its entries, so the group needs an icon |

The user's order of add-ons is the order in a group, then your `.order(..)`, then the order you add them in.

There is room for everybody: a menu has 500 entries of one add-on at most, with the groups it makes for them, and opens four deep. What is more is left out, and the app's log says why. A package adds up to 256 things.

## The player

<picture>
  <source media="(prefers-color-scheme: light)" srcset="pictures/player-light.webp">
  <img alt="The player with app.overlay, app.moments and app.player_panel" src="pictures/player.webp">
</picture>

| Line | What the user sees | Your method |
|---|---|---|
| `app.player_panel("Match", Self::panel)` | A panel beside the player | `fn panel(&self, clip: &Clip) -> View` |
| `app.player_details("Tags", Self::tags)` | A part of the clip's details beside the player, under a heading of its own | `fn tags(&self, clip: &Clip) -> View` |
| `app.moments(Self::moments)` | More on the timeline, or more words about what is there | `fn moments(&self, clip: &Clip) -> Vec<Mark>` |
| `app.lane("Economy", Self::lane)` | A lane of its own under the timeline | `fn lane(&self, clip: &Clip) -> Vec<Mark>` |
| `app.overlay("id", "Title", Self::paint)` | A layer over the picture, in the player and in an export | `fn paint(&self, clip: &Clip, frame: &Frame) -> Drawing` |
| `app.film("id", "Picture", Film::Picture)` | A picture of their own they can lay over a clip | none |

A panel that has nothing to say about a clip returns `None`, and the whole panel is not there:

```rust
fn panel(&self, clip: &Clip) -> Option<View> {
    let scenario = clip.session("scenario")?;
    let runs = clips::find().game(&clip.game).all();
    let runs = runs.iter().filter(|run| run.session("scenario") == Some(scenario));
    Some(column((heading(scenario), clip_grid(runs.map(|run| run.id)))))
}
```

Every place takes `Option<View>` in the same way.

What the user opened in your part of the details is open for the next clip too, until they close the player. Put it away there:

```rust
app.player_details("Tags", Self::tags).on_close(Self::leave);
```

### A layer the user can change

`app.overlay(..).layer(Layer { .. })` puts a layer into the app's own editor: the user moves it and sizes it on the picture, picks a look and changes its values, for one clip, for a game or for all games. You say what there is, once, in `setup`; the app draws the editor, keeps what was chosen, takes it back and forth, and hands it to you with every frame:

```rust
app.overlay("trail", "Trail", Self::paint).layer(layer());
```

```rust
/// What the user chose: the keys of the values are its fields.
#[data]
#[derive(Default)]
#[serde(default)]
struct Line {
    width: u8,
    colour: String,
}

fn layer() -> Layer {
    let look = |id: &str, width: f64, colour: &str| Look {
        id: id.to_owned(),
        label: id.to_owned(),
        values: [
            ("width".to_owned(), SettingValue::Number(width)),
            ("colour".to_owned(), SettingValue::Text(colour.to_owned())),
        ]
        .into(),
    };
    let width = Slider::new("width", (1.0, 8.0), 0.5).keeps(10.0).shows(1.0, "px");
    let rows = vec![Row::new("Width", width)];
    Layer {
        spot: Spot { x: 9_000, y: 8_100, height: 2_000 },
        looks: vec![look("Thin", 20.0, "#ffffff"), look("Bold", 60.0, "#4f8cff")],
        sections: vec![Section { label: "Line".to_owned(), rows, ..Section::default() }],
        ..Layer::default()
    }
}
```

```rust
fn paint(&self, _: &Clip, frame: &Frame) -> Drawing {
    let line = frame.look::<Line>();
    let [red, green, blue] = from_hex(&line.colour).unwrap_or_default();
    let width = f32::from(line.width) / 10.0 * frame.drawn.scale;
    let ends = vec![[0.0, 0.0], [frame.width, frame.height]];
    let colour = Color::Rgba(red, green, blue, 255);
    Drawing::new(frame.width, frame.height).line(ends, width, colour)
}
```

`frame.width` and `frame.height` are the pixels the layer has there, on the screen or in the video, and `frame.drawn.scale` of them are one point of the look: on a picture 1,080 high exactly one. The names come from `backspin::layer`.

- A **section** holds rows, a **row** a slider, a switch, a choice or colours, each for one value by its key.
- **Pieces** are for a layer that is a group, such as keys or counters: the user shows, hides, moves, sizes and names each. `frame.drawn.pieces` has the ones that are shown and where.
- Shapes are drawn the same on the screen and in a video. What reaches past the layer's own size is drawn too: a glow, the edge of a plate.

### A picture of the user's own

`app.film(..)` lets the user lay files of their own over a clip, over all clips of a game or over every clip, up to eight at once. It has no method: the app takes the file, shows it in the player and in an export, and keeps where it stands, how large it is and when it shows.

```rust
app.film("logo", "Logo", Film::Picture).icon(Icon::IMAGE).layer(Layer {
    spot: Spot { x: 8_800, y: 1_200, height: 1_500 },
    ..Layer::default()
});
```

- The title is the thing the user adds: "Logo", "Picture".
- The spot is where a new one stands until the user moves it. Without one it stands in the middle.
- While your add-on is switched off its pictures are not shown. They stay where the user laid them.

## Settings

| Line | What the user sees | Your method |
|---|---|---|
| `app.settings::<Prefs>()` | A page made from a struct | none: `#[derive(Settings)]` |
| `app.settings_page("Title", Self::page)` | A page you build yourself; only while `.when(Self::is_there)` says so | `fn page(&self) -> View` |
| `app.game_settings("Title", Self::part)` | A part of a game's page | `fn part(&self, game: &str) -> View` |
| `app.quick("Title", Self::row)` | A row of the quick settings | `fn row(&self) -> View` |
| `app.tray("Title", Self::run)` | An entry in the tray's menu | `fn run(&self)` |

The tray's menu is there while no window of Backspin is open. What your method tells the user then,
and what fails in it, comes up at the tray's icon. With a `.group(..)` it stands with those of other
add-ons behind one line, which opens in the menu's place.

## A place of another add-on

An add-on can open places in its own views:

```rust
// league-of-legends opens one ..
app.opens("match");
```

```rust
// .. and says in its view what it is about
region("match").about(&this_match.id)
```

Yours fills it. The other one does not know you, and you say that you build on it, so the user reads why your part is missing without it ([more](cookbook.md#work-with-another-add-on)):

```rust
app.needs("league-of-legends", "1.2", "to show tips beside each match");
app.beside("league-of-legends/match", Self::tips);
```

```rust
fn tips(&self, id: MatchId) -> View {
```

It can be wrapped and replaced as well, as every part of Backspin can: [regions.md](regions.md).

## Without a place

- `app.on(Self::saved)` hears an event: `fn saved(&self, ClipSaved(clip): ClipSaved)`.
- `app.provide::<Tags>()` does something for other add-ons, `app.needs_interface::<Tags>()` cannot do without it.
- `app.gives::<MatchMarks>(Self::marks)` gives values to the view of another add-on, which draws them: [regions.md](regions.md#values-instead-of-views).
- `app.theme(Theme::dark([..]))` brings colours for your own pages.
- `app.works_in_background()` keeps it awake while no window is open, as long as the recorder runs.

## Names that stay

What the user moves, hides or gives a key is kept under the id of the place, your method and the game if you named one: `clip-menu-send`, `wall-key-cs2`. The words can change at any time. When you rename the method, keep the old id; `cargo backspin pack` tells you when one is gone: `app.clip_menu("Send", Self::post).id("clip-menu-send")`.

Entries that do the same share one key when they say so; one of them asks for it, and the user sees one row for both in the settings:

```rust
app.clip_menu("Send", Self::send).action("send").key("Ctrl+Shift+D");
app.command("Send the last clip", Self::send_last).action("send");
```
