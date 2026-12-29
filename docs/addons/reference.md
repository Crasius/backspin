# Reference

What you can call and the types you meet first, written from the code by a test. The editor shows the same words. Every place is a method of `Setup`: [places.md](places.md), or type `app.`.

Lengths of time are written `secs(3)`, `mins(5)`, `hours(24)` and `millis(250)`.

## Widgets

| | |
|---|---|
| `path(from: [f32 ; 2]) -> Path` | Lines and curves that begin here. |
| `pressable(name: impl Into<String>, face: impl IntoView) -> View` | A button that looks like `face`: `pressable("Open match", card).on_click(Self::open)`. |
| `toggleable(name: impl Into<String>, value: &impl Bind<bool>, face: impl IntoView) -> View<bool>` | A switch that looks like `face`; `.when(Checked, ..)` says how it looks when it is on. |
| `pickable(name: impl Into<String>, is_picked: bool, face: impl IntoView) -> View` | One of several of which one is picked, in a `walk`; `.when(Checked, ..)` says how the picked one looks. |
| `walk(way: Walk, children: impl Children) -> View` | One stop for Tab, in which the arrows go from one control to the next: tiles to pick from, a bar of tools, a calendar (`Walk::Both`). |
| `range(name: impl Into<String>, value: &impl Bind<f64>, within: RangeInclusive<f64>) -> Ranging` | A number the user turns, with a face of your own: a knob, a rating, a scrubber. |
| `point(name: impl Into<String>, value: &impl Bind<[f64 ; 2]>, [across, down]: [RangeInclusive<f64> ; 2]) -> Pointing` | A place the user moves on a surface, with a face of your own: a colour, a crop, a target. |
| `avatar(name: impl Into<String>, face: impl Into<Option<Picture>>) -> View` | The face of somebody, or the first letters of the name without a picture: `avatar("Ahri", None)`. |
| `presence(name: impl Into<String>, face: impl Into<Option<Picture>>, tone: Tone) -> View` | An `avatar` of 36 points with a dot that says how somebody is: here, away, in a match. |
| `banner(tone: Tone, title: impl Into<String>, words: impl Into<String>, does: impl Children) -> View` | Something the user should know, across the top of a page, with what can be done about it: `banner(Tone::Warning, "The disk is nearly full", "12 GB are left.", button("Free some"))`. |
| `bars(own: impl IntoIterator<Item =(N, f32)>) -> View` | A bar for each of a few numbers with its name under it, as wide as its room: `bars([("Mon", 3.0), ("Tue", 8.0)])`. |
| `breadcrumb(own: impl Children) -> View` | The way to where the user is, a caret between two of its parts: `breadcrumb((crumb("Games").on_click(Self::games), label("Counter-Strike 2")))`. |
| `crumb(name: impl Into<String>) -> View` | A part of a `breadcrumb` the user can go back to. |
| `carousel(name: impl Into<String>, own: impl Children) -> View` | One thing at a time out of a few, each as wide as the room: `carousel("What is new", pages)`. |
| `chart(name: impl Into<String>) -> Chart` | Lines over the same steps, as wide as its room. |
| `compare(name: impl Into<String>, before: impl IntoView, after: impl IntoView) -> View` | Two of the same size over each other, and a line the user wipes from one to the other: `compare("Before and after", picture(before), picture(after))`. |
| `counted(own: impl IntoView, count: usize) -> View` | Something with how many new ones there are on its corner, `99+` from a hundred on, and as it is without any: `counted(button("").icon(Icon::USERS), self.waiting.get())`. |
| `feed(own: impl IntoIterator<Item = Happened>) -> View` | What happened one after the other, along a line: `feed([happened("1:05", "Ace").tone(Tone::Good)])`. |
| `happened(time: impl Into<String>, title: impl Into<String>) -> Happened` | One line of a `feed`: when, and what. |
| `foldout(title: impl Into<String>, inside: impl Children) -> View` | A line that shows and hides what is below it, without asking the add-on: `foldout("Details", (text(..), text(..)))`. |
| `keycaps(own: impl AsRef<str>) -> View` | Keys as they look on a keyboard: `keycaps("Ctrl+Shift+R")`. |
| `knob(name: impl Into<String>, value: &impl Bind<f64>, within: RangeInclusive<f64>) -> View<f64>` | A knob: a drag up or the wheel turns it, the arrows step, and it says its number. |
| `rating(name: impl Into<String>, value: &impl Bind<f64>, most: u16) -> View<f64>` | How many of a few stars: `rating("How good was it?", &self.stars, 5)`. |
| `ring(name: impl Into<String>, part: f32) -> View` | How far something is, from 0 to 1, as a ring around its number: `ring("Uploaded", 0.72)`. |
| `shares(own: impl IntoIterator<Item =(N, f32, C)>) -> View` | What a whole is made of, as one bar with its words under it: `shares([("Won", 14.0, Tone::Good), ("Lost", 6.0, Tone::Bad)])`. |
| `spark(points: impl IntoIterator<Item = f32>) -> View` | The run of a few numbers without a word, as wide as its room: `spark([3.0, 8.0, 5.0])`. |
| `steps(names: impl IntoIterator<Item = impl Into<String>>, now: usize) -> View` | The steps of something that takes a few, and at which of them the user is, the first at 0: `steps(["Folder", "Quality", "Done"], 1)`. |
| `swatches(value: &impl Bind<usize>, own: impl IntoIterator<Item =(N, C)>) -> View` | One of a few colours, each with its name: `swatches(&self.color, [("Red", RED), ("Blue", BLUE)])`. |
| `tiles(value: &impl Bind<usize>, own: impl IntoIterator<Item = Tile>) -> View` | A few ways side by side, each a tile with words, of which one is picked: They stand under each other where the room is narrow. |
| `tile(title: impl Into<String>) -> Tile` | One of `tiles`. |
| `track(own: impl IntoIterator<Item =(f32, V)>) -> View` | Things at their place along a line, from 0 at its start to 1 at its end: the kills of a match, the rounds of a map. |
| `flag(name: impl ToString) -> Flag` | Something that is on or off in the app: whether more is shown, whether a menu is open. |
| `value(name: impl ToString, start: f64, within: RangeInclusive<f64>) -> Number` | A number in the app, which a `range` turns and looks outside of it follow: |
| `clock(name: impl ToString, length: Span) -> Clock` | Runs from 0 to 1 in this time: a spinner, a title that comes in, a playhead. |
| `pointer(group: impl ToString) -> Pointer` | Where the pointer is over the view or the area that says `.group(name)`, in shares of it: the line of a chart, a picture that is wiped open. |
| `local(name: impl ToString, start: T) -> State<T>` | A value of the add-on that belongs to the view and goes with it, by a name: what a component remembers without a field in your struct. |
| `scope(id: impl ToString, make: impl FnOnce() -> R) -> R` | Gives the names of `flag`, `value`, `clock` and `local` inside a room of their own, so a component can stand in a view twice. |
| `each(items: impl IntoIterator<Item = T>, id: impl Fn(&T) -> K, make: impl Fn(T) -> V) -> Vec<View>` | A view for each of them, each known by what `id` says of it: it keeps what is typed, open and turned in it when others come and go. |
| `entry(label: impl Into<String>, action: impl Action<T,(), M>) -> Entry` | An entry of a menu: `entry("Rename", Self::rename.with(id))`, `entry("Show all", all.flip())`. |
| `submenu(label: impl Into<String>, entries: impl IntoIterator<Item = Entry>) -> Entry` | An entry that opens more of them. |
| `separator() -> Entry` | A line between two groups of a menu's entries. |
| `piece(words: impl Into<String>) -> Piece` | A few words with a look of their own: `piece("Ace").strong().ink(Tone::Good)`. |
| `share(own: impl Into<Amount>) -> Length` | A share of the room something is given: `.width(share(0.5))`. |
| `narrow(below: f32) -> While<Style>` | The room is less than so many points wide. |
| `wide(from: f32) -> While<Style>` | The room is at least so many points wide. |
| `low(below: f32) -> While<Style>` | The place the whole view is in is less than so many points high. |
| `high(from: f32) -> While<Style>` | The place the whole view is in is at least so many points high. |
| `row(children: impl Children) -> View` | Side by side. |
| `column(children: impl Children) -> View` | Below each other. |
| `wrap(children: impl Children) -> View` | Side by side, going on in the next line. |
| `grid(columns: u16, children: impl Children) -> View` | In so many columns, line after line. |
| `table(rows: impl Children) -> View` | Rows below each other whose parts line up in columns, each as wide as it needs to be: `table(players.iter().map(\|own\| row((label(&own.name), text(own.kda)))).collect::<Vec<_>>())`. |
| `stack(children: impl Children) -> View` | Over each other. |
| `split(share: f32, first: impl IntoView, second: impl IntoView) -> View` | Two parts with a handle between them; the first gets this share of the width. |
| `columns(least: f32, first: impl IntoView, second: impl IntoView) -> View` | Two halves of a page of settings, side by side; below each other where one of them would get less than `least`. |
| `scroll(children: impl Children) -> View` | Scrolls when it is higher than its space. |
| `card(children: impl Children) -> View` | A surface with padding. |
| `section(title: impl Into<String>, children: impl Children) -> View` | A headed part of a page. |
| `setting(label: impl Into<String>, control: impl IntoView) -> View` | A line of a settings page: its name on the left, the control on the right. |
| `message(text: impl Into<String>) -> View` | In a card of settings, a line about the rows above it with the sign of its tone: `message(t!("test.failed")).tone(Tone::Bad)`. |
| `figures(own: impl IntoIterator<Item = Figure>) -> View` | In a card of settings, big numbers over what they count, in even columns: `figures([figure(3, "Waiting"), figure(None, "Uploaded")])`. |
| `figure(value: impl Into<Option<u32>>, label: impl Into<String>) -> Figure` | A number of `figures`; `None` while it is not known. |
| `meter(part: f32, text: impl Into<String>) -> View` | In a card of settings, how far something is, 0 to 1, below words that say it. |
| `level(part: f32) -> View` | In a card of settings, how much of something is used, 0 to 1. |
| `flash(text: impl Into<String>, times: u32) -> View` | A word that shows for a moment with a check mark, whenever `times` has risen: `Saved`. |
| `spacer() -> View` | Pushes its neighbours apart. |
| `divider() -> View` | A thin line between two parts. |
| `text(text: impl Words) -> View` | Words, over as many lines as they need. |
| `small(text: impl Words) -> View` | Words that explain, a size smaller. |
| `label(text: impl Words) -> View` | The name of a row. |
| `heading(text: impl Words) -> View` | The head of a card. |
| `lead(text: impl Words) -> View` | The head of a sheet. |
| `title(text: impl Words) -> View` | The head of a page. |
| `display(text: impl Words) -> View` | One big number. |
| `icon(icon: Icon) -> View` | One of the app's icons: `icon(Icon::TROPHY)`. |
| `sign(moment: &Moment) -> View` | The sign of something that happens in a clip, in the colour it has on the timeline: `sign(moment)`. |
| `picture(picture: Picture) -> View` | A picture: `picture(asset("pictures/ahri.png")).size(48.0)`. |
| `asset(path: impl Into<String>) -> Picture` | A picture of the package: `asset("pictures/ahri.png")`. |
| `letters(name: impl Into<String>) -> Picture` | The first letters of a name, for a face whose picture is not here (yet): `picture(letters("Ahri")).round()`. |
| `chip(text: impl Into<String>) -> View` | A small rounded word. |
| `stat(value: impl ToString, label: impl Into<String>) -> View` | A big number and what it counts. |
| `progress(part: impl Into<Option<f32>>) -> View` | How far something is, 0 to 1; `None` only runs. |
| `skeleton() -> View` | Stands for content that is on its way. |
| `empty(icon: Icon, title: impl Into<String>, text: impl Into<String>) -> View` | Nothing here yet, and what to do about it. |
| `qr(data: impl Into<String>) -> View` | A QR code, dark on light in every theme. |
| `drawing(drawing: Drawing) -> View` | A drawing of your own, scaled to the space it gets. |
| `button(label: impl Into<String>) -> View` | Does something: `button("Reload").on_click(Self::reload)`. |
| `link(label: impl Into<String>, url: impl Into<String>) -> View` | Opens an address in the browser. |
| `toggle(value: &impl Bind<bool>) -> View<bool>` | A switch that follows a value of the add-on. |
| `switch(is_on: bool) -> View<bool>` | A switch without a value of its own: `switch(is_on).on_change(Self::switched)`. |
| `check(label: impl Into<String>, value: &impl Bind<bool>) -> View<bool>` | A box to check that follows a value. |
| `field(value: &impl Bind<String>) -> View<String>` | A line to type in that follows a value. |
| `text_field(text: impl Into<String>) -> View<String>` | A line to type in without a value of its own; `View::on_submit` gets the text. |
| `secret_field(secret: &Secret) -> View<bool>` | Where the user types a secret on a page of your own. |
| `rate(value: &impl Bind<f64>, range: std::ops::RangeInclusive<f64>) -> View<f64>` | A rate in bits a second that follows a value; the user picks the unit beside it. |
| `hour(minute: u16) -> View<f64>` | A time of the day by whole hours, in minutes from midnight; `on_change` gets the new one. |
| `number(value: &impl Bind<f64>, range: std::ops::RangeInclusive<f64>) -> View<f64>` | A number with its two arrows that follows a value. |
| `slider(value: &impl Bind<f64>, range: std::ops::RangeInclusive<f64>) -> View<f64>` | A slider that follows a value. |
| `select(own: impl IntoIterator<Item = impl Into<Choice>>, chosen: impl Into<Option<usize>>) -> View<usize>` | One of several, from a list that opens; the value is the place in the choices. |
| `segments(own: impl IntoIterator<Item = impl Into<Choice>>, value: &impl Bind<usize>) -> View<usize>` | One of a few, side by side. |
| `tabs(own: impl IntoIterator<Item = impl Into<Choice>>, value: &impl Bind<usize>) -> View<usize>` | The heads of a page's parts; the value is the place of the open one. |
| `menu(label: impl Into<String>, own: impl IntoIterator<Item = Entry>) -> View` | A button that opens entries. |
| `list(count: usize, row_height: f32, make: impl Fn(usize) -> I) -> View` | Many rows of one height. |
| `keyed_list(key: &str, count: usize, row_height: f32, make: impl Fn(usize) -> I) -> View` | `list` with a name, for a view with more than one. |
| `item(label: impl Into<String>, lines: impl Children) -> View` | A line of a list or a tree; `lines` are the lines below it, which the app folds. |
| `shelf(names: Shelf, lines: impl Children) -> View` | The list of a rail when its lines are what the user sorts by (`Shelf`): the app's filter offers them too, and its own buttons call them by their name. |
| `tick(label: impl Into<String>, is_on: bool) -> View<bool>` | One thing among others that is switched as a whole: a folder the clip is in. |
| `sentence(start: impl Into<String>, phrases: impl IntoIterator<Item = Phrase>, end: impl Children) -> View<Picked>` | A line in a frame that reads as one sentence whose values open their choices (`.on_pick(..)` gets the phrase's key): `sentence("Clips", phrases)`. |
| `phrase(key: impl ToString, (lead, value): (impl Into<String>, impl Into<String>), name: impl Into<String>) -> Phrase` | A part of a `sentence`: `from Counter-Strike 2`, and what the value is called. |
| `tokens(own: impl IntoIterator<Item = impl Into<String>>) -> View<String>` | Small words in one box with a field behind them: `.on_remove(..)` and `.on_submit(..)`. |
| `opener(label: impl Into<String>, key: impl Into<String>) -> View` | Looks like a search field and opens something when it is clicked; `key` does the same. |
| `finder(value: &impl Bind<String>, lines: impl Children) -> View<String>` | A field that follows a value, over what it finds: `lines`, best first. |
| `board(size: [f32 ; 2], parts: impl IntoIterator<Item = BoardPart>) -> View<Placed>` | Parts the user moves and sizes, on a board of `size` in units of your own. |
| `board_part((key, label): (impl Into<String>, impl Into<String>), at: [f32 ; 2], size: [f32 ; 2], drawing: Drawing) -> BoardPart` | A part of a `board`: its key, what a screen reader calls it, its corner, its size and what it looks like. |
| `picker(placeholder: impl Into<String>, rows: impl IntoIterator<Item = PickRow>) -> View<Picked>` | Rows to pick from while typing. |
| `options(rows: impl IntoIterator<Item = PickRow>) -> View<Picked>` | A few rows to pick from, without a field. |
| `pick_action(key: impl ToString, label: impl Into<String>) -> PickRow` | A row of a `picker` that is something to do: it has no box. |
| `pick_choice(key: impl ToString, label: impl Into<String>, choices: impl IntoIterator<Item = impl Into<String>>, chosen: usize) -> PickRow` | A row of a `picker` with a few choices side by side; `.on_set(..)` gets the place. |
| `pick_row(key: impl ToString, label: impl Into<String>, is_on: impl Into<Option<bool>>) -> PickRow` | A row of a `picker`; `is_on` is `None` when it holds for some of what this is about. |
| `clip_grid(clips: impl IntoIterator<Item = ClipId>) -> View` | Clips as the library shows them, with their pictures and menus. |
| `shown_count() -> View` | `6 clips`: how many the wall shows now, with what the user narrowed. |
| `player(clip: ClipId) -> View` | The app's player with a clip. |

## The app and the PC

| | |
|---|---|
| `app::tell(text: impl Into<String>)` | A quiet line at the edge of the window: something is done. |
| `app::note(text: impl Into<String>)` | A quiet line that only says something: nothing was made or changed. |
| `app::tell_warning(text: impl Into<String>)` | The same for something that did not come about, such as a name that is taken. |
| `app::tell_failed(text: impl Into<String>, opens: Option<Target>, can_retry: bool).await -> bool` | Says that something failed, with a button to `opens` and, when it `can_retry`, one to try it again: whether the user wants that. |
| `app::tell_and_open(text: impl Into<String>, opens: Target)` | A quiet line that opens something when it is clicked: a clip that was just made, a page. |
| `app::confirm(title: impl Into<String>, text: impl Into<String>, yes: impl Into<String>).await -> Result` | Asks before something happens; the handler goes on only when the user says yes. |
| `app::confirm_danger(title: impl Into<String>, text: impl Into<String>, yes: impl Into<String>).await -> Result` | `confirm` for something that cannot be taken back. |
| `app::open(target: Target)` | Opens anything the app or Windows can open. |
| `app::open_page(id: &str)` | Opens a page of this add-on. |
| `app::open_clip(clip: ClipId)` | Opens a clip in the player. |
| `app::open_details(clip: ClipId)` | Opens the panel with a clip's details beside the wall. |
| `app::open_clip_at(clip: ClipId, at: Span)` | Opens a clip in the player at a time. |
| `app::open_wall(title: impl Into<String>, clips: impl IntoIterator<Item = ClipId>)` | Shows these clips on the wall under a title. |
| `app::open_url(url: impl Into<String>)` | Opens an address in the browser. |
| `app::copy(text: impl Into<String>)` | Puts words on the clipboard. |
| `app::pick_folder(title: impl Into<String>).await -> Result<Option<String>>` | Lets the user pick a folder; `None` when they close the dialog. |
| `app::sleep(span: Span).await -> Result` | Goes on after a while. |
| `app::now() -> Time` | What time it is. |
| `app::running_game() -> Option<String>` | The game that runs, by its id; the one in front when several do. |
| `app::running_games() -> Vec<GameRun>` | Every game that runs, the one in front first. |
| `app::run_of(game: &str) -> Option<GameRun>` | The run of `game`, while it runs. |

## Clips

| | |
|---|---|
| `clips::get(id: ClipId) -> Option<Clip>` | The clip of an id, if it is still there. |
| `clips::described() -> Described` | What the clips are described by, in the user's language: the kinds of their moments, and what a game said of their sessions. |
| `clips::find() -> Find` | Looks for clips: `clips::find().game("cs2").favourites().all()`. |
| `clips::every() -> Rc<Vec<Clip>>` | Every clip, the newest first, for what is worked out of the whole library. |
| `clips::tag(clips: impl IntoIterator<Item = ClipId>, words: &[impl AsRef<str>])` | Puts words on clips: `clips::tag([clip.id], &["ace", "clutch"])`. |
| `clips::untag(clips: impl IntoIterator<Item = ClipId>, words: &[impl AsRef<str>])` | Takes words off clips. |
| `clips::set_facts(facts: impl IntoIterator<Item =(ClipId, F)>)` | Keeps something about several clips at once, each with its own: one change of the library, not one for every clip. |
| `clips::facts_of(facts: impl IntoIterator<Item =(ClipId, F)>) -> ClipOp` | The change `set_facts` makes, for `change`. |
| `clips::change(op: ClipOp).await -> crate::Result` | Changes clips and waits for it, for whoever has more to do when one does not take it than let the app say so. |
| `clips::delete(clips: Vec<ClipId>).await -> crate::Result` | Moves clips to the bin, after the app asked the user. |

## The recorder

| | |
|---|---|
| `recorder::save_clip().await -> Result` | Saves what just happened as a clip, as the key does. |
| `recorder::save_last(length: Span).await -> Result` | Saves the last `length`. |
| `recorder::bookmark(label: impl Into<String>)` | A mark at this point of whatever is being recorded. |
| `recorder::record(run: &GameRun, title: impl Into<String>).await -> Result<Recording>` | Records this run of a game from now on (`crate::app::run_of`), and never another one: when it is over by then, this is an error. |
| `recorder::now(fact: &F)` | What the game says now. |
| `recorder::no_longer()` | The game no longer says anything of this: the match is over. |
| `recorder::happened(kind: &str, at: Time)` | Something happened in the game: one of the kinds it declared, at a time. |

## Pictures, sound and new videos

| | |
|---|---|
| `media::kept(name: impl Into<String>) -> Picture` | A picture this add-on keeps, by its name. |
| `media::keep_picture(name: impl Into<String>, data: Vec<u8>).await -> Result` | Keeps a picture (PNG or JPEG) under a name, for `kept`. |
| `media::draw(name: impl Into<String>, size: (u32, u32), view: impl IntoView).await -> Result` | Draws a view as a picture and keeps it under a name. |
| `media::compose(title: impl Into<String>) -> Video` | A new video from parts of clips; it lands in the library. |
| `media::portable(clip: &Clip) -> Portable` | A copy any phone and any site can play: H.264 with one stereo track, at most 1080 lines high. |
| `media::sound(clip: &Clip, track: Track) -> Sound` | A track of a clip's sound, to change it. |

## Files, and other devices at home

| | |
|---|---|
| `files::read(root: &str, path: &str).await -> Result<Vec<u8>>` | A file below a folder. |
| `files::read_json(root: &str, path: &str).await -> Result<T>` | A file below a folder that holds JSON, as your own type. |
| `files::list(root: &str, path: &str).await -> Result<Vec<String>>` | The names in a folder. |
| `files::offer(file: impl Into<File>, title: impl Into<String>).await -> Result<Offered>` | Offers a file to other devices at home. |

## Work that takes long

| | |
|---|---|
| `jobs::start(title: impl Into<String>) -> Job` | Starts a line in the activity list. |

## Dialogs

| | |
|---|---|
| `sheet::open(title: impl Into<String>, sheet: S)` | Opens a sheet. |
| `sheet::popup(title: impl Into<String>, sheet: S)` | Opens a small one at what the user just clicked: a list to pick from, one setting. |
| `sheet::close()` | Closes the sheet this is called in: from a handler of its view or from its `run`. |

## Settings

| | |
|---|---|
| `settings() -> S` | The settings as they are now. |
| `settings_for(game: &str) -> S` | The settings as they hold for a game: its own values where it has some. |
| `change_settings(change: impl FnOnce(&mut S))` | Changes the settings: `change_settings(\|prefs: &mut Prefs\| prefs.longest = 30)`. |

## A place for clips: with `app.storage(..)`

| | |
|---|---|
| `storage::state() -> StorageState` | How it goes. |
| `storage::check().await -> Result` | Looks whether the place can be used: writes a small file, reads it back, removes it. |
| `storage::show()` | The user came to the page: what it shows is looked up now. |
| `storage::pause(is_paused: bool)` | Holds the clips that go by themselves, or lets them go on. |
| `storage::try_again()` | Goes on after the place refused, and with the clips that did not go. |
| `storage::measure()` | Tests how fast the line is; `StorageState::speed` has the result. |
| `storage::send(clips: impl IntoIterator<Item = ClipId>)` | Sends clips now, however old they are. |
| `storage::bring_back().await -> Result<u32>` | Puts the clips that lie there and are missing in this library into it; how many. |
| `storage::publish(clip: ClipId, quality: Quality) -> Publish` | Brings what a public link to the clip plays to a `Signed` place: the clip itself when browsers play it, else a copy made for them. |
| `storage::plays(clip: ClipId, account: &str) -> Plays` | What public links to the clip play, before one is made: `account` is that of the `Signed` place. |
| `storage::discard(published: &Published)` | Gives up the files of a link that did not come to be. |
| `storage::recheck().await -> Result` | Files may have been deleted at a `Signed` place, as when a plan ended: takes the copies that lie there no more out of the clips, also while the storage is closed. |
| `storage::only_there().await -> Result<u32>` | How many clips of this library have their video nowhere else. |
| `storage::clips_of(files: Vec<String>).await -> Result<Vec<(String, ClipId)>>` | The clips of this library whose copies these files at the place are. |

## A place, after the line that adds it

`More`: What was just added, to say more about it.

| | |
|---|---|
| `.icon(icon: Icon)` | One of the app's icons. |
| `.for_many(words: impl Fn(u32) -> String)` | Its words on a selection of several, from their number: `.for_many(\|count\| t!("tag_many", count))`. |
| `.on_selection(label: &str, hint: &str, name: impl Fn(u32) -> String)` | A button too in the bar that shows while clips are selected, with the icon of `More::icon`. |
| `.changes_clip()` | It changes the clips, so it rests while another change of them is being saved. |
| `.one_clip()` | Entries about one clip alone: in the menu of a selection they are asked for with the clip the menu was opened on. |
| `.game(game: &str)` | Only for this game: its clips, its page in the settings. |
| `.key(key: &str)` | Its key, `Ctrl+Shift+M`. |
| `.action(name: &str)` | What it does, by a name that stays. |
| `.group(topic: Topic)` | What an entry of a menu belongs to, so it stands with what is alike, of the app and of other add-ons: `.group(Topic::Share)`; `Topic` says where. |
| `.submenu(name: &str)` | The submenu it stands in; entries of several add-ons can share one. |
| `.order(order: i32)` | Before others when lower; zero says nothing. |
| `.layer(layer: Layer)` | What the app's editor knows of a layer: where it stands until the user moves it, the values of its look and its pieces (`layer`). |
| `.needs_video()` | Only for clips whose video lies on this PC. |
| `.needs_track(track: Track)` | Only for clips with this track of sound: `.needs_track(Track::Microphone)`. |
| `.needs_input()` | A layer that draws from the clip's recorded mouse and keys: only for clips that have them. |
| `.needs_filter()` | A wall tool that works with `OnWall::filter`: it stands in the filter, above Clear all, and rests while nothing narrows the wall or the add-on's own list beside it has no menu, so takes no new line. |
| `.id(id: &str)` | The name the app keeps the user's choices about it under. |

## A page, after `app.page(..)`

`AddedPage`: A page that was just added, to say more about it.

| | |
|---|---|
| `.icon(icon: Icon)` | One of the app's icons. |
| `.group(topic: Topic)` | Which pages are one to the user, by the name they share, also over several add-ons: `.group(Topic::Named("matches".into()))`. |
| `.key(key: &str)` | Opens it from every page: `Ctrl+Shift+A`. |
| `.order(order: i32)` | Before others when lower; zero says nothing. |
| `.when(stands: impl Fn(&T) -> bool + 'static)` | Only in the navigation while this is so, for a page that has nothing to show at first. |

## What follows a widget

`View`: A piece of a view. `V` is what its `on_change` brings: the text of a field, the state of a toggle; nothing for most.

| | |
|---|---|
| `.about(value: &impl Serialize)` | What this one is about, for those who fill it: an id, or any data of the add-on's own. |
| `.key(key: impl ToString)` | Keeps its state (what is typed, how far it is scrolled) when its neighbours change. |
| `.on_click(action: impl Action<T,(), M>)` | What a click does. |
| `.on_arrive(action: impl Action<T, bool, M>)` | What happens when the user comes to it: `true` once it is on the screen, `false` when the pointer is back in the window, as after a look at the browser. |
| `.on_open(action: impl Action<T,(), M>)` | What a double click does. |
| `.on_remove(action: impl Action<T, A, M>)` | What the `×` does that stands on a chip then; for `tokens` the handler gets the word. |
| `.takes_clips(says: impl Fn(usize) -> String, action: impl Action<T, Vec<ClipId>, M>)` | Takes clips that are dropped on it; `says` stands under the pointer, for so many clips: `\|count\| t!("add_to", count, name)`. |
| `.moves_clips(says: impl Fn(usize) -> String, action: impl Action<T, Moved, M>)` | Takes clips the user moves here with Shift, out of what the wall shows (`View::shows`): `Move 3 clips to Aces`. |
| `.takes_items(says: impl Into<String>, action: impl Action<T, Carried, M>)` | Takes what other views of this add-on carry (`View::drags`): `Move into Aces`. |
| `.takes_beside(says: impl Into<String>)` | Items can go before and after it too, for lines the user puts in order: `Move here`. |
| `.refuses(items: impl IntoIterator<Item = impl ToString>, beside: impl Into<Option<bool>>, because: impl Into<String>)` | The items that cannot be dropped here, and why; `beside` for before and after it alone, or for on it alone. |
| `.shows(key: impl ToString, title: impl Into<String>, clips: impl IntoIterator<Item = ClipId>)` | Puts these clips on the wall when it is clicked, at once and without asking the add-on. |
| `.showing(shows: Shows)` | `View::shows` with what your handlers open too: `app::open(Target::Wall(shows))`. |
| `.when_empty((icon, title): (Icon, impl Into<String>), text: impl Into<String>, way: impl Into<String>)` | What stands on the wall while `View::shows` has no clip: a title, how clips get there, and the button that leads back to all clips. |
| `.renamed(action: impl Action<T, String, M>)` | Lets the user type over its label, with F2 or a double click; the handler gets the new one. |
| `.renaming(is_renaming: bool)` | Asks for its name right now: the label is a field with the keyboard in it for as long as this says so. |
| `.tools(tools: impl Children)` | Buttons at the end of an `item` while the pointer is over it; at the end of the heading of a `section` and of a rail section, always. |
| `.trailing(own: impl ToString)` | At the end of an `item`: a count. |
| `.closed()` | The lines of an `item` are folded until the user opens it. |
| `.drags(item: impl ToString)` | Lets it be dragged; a drop gets `item` as `Dropped::Item`. |
| `.menu(entries: impl IntoIterator<Item = Entry>)` | Its menu on a right click. |
| `.on_change(action: impl Action<T, V, M>)` | What a change does: the handler gets the new value. |
| `.placeholder(own: impl Into<String>)` | What stands in it while it is empty. |
| `.on_leave(action: impl Action<T,(), M>)` | What the user typed was taken back, or what it stands in closed. |
| `.on_submit(action: impl Action<T, String, M>)` | What Enter does: the handler gets the text. |
| `.suggests(own: impl IntoIterator<Item = impl Into<String>>)` | Offered while the user types. |
| `.lines(own: u16)` | A text area of this many lines. |
| `.focused()` | Takes the keyboard when it appears; the field of `tokens` also when its view begins to say so. |
| `.on_pick(action: impl Action<T, Picked, M>)` | What switching a row does. |
| `.on_create(offer: impl Fn(&str) -> String, action: impl Action<T, String, M>)` | What typing a name no row has does, and what the offer is called: `\|name\| t!("create", name)`. |
| `.create_hint(own: impl Into<String>)` | What the pointer reads over the offer of `View::on_create`. |
| `.on_set(action: impl Action<T, Set, M>)` | What `−` and `+` of a row do, and a choice in one. |
| `.at_most(own: u32)` | No more rows than these stand there at once; the user reaches the others by typing. |
| `.picks_one()` | One pick is all: it closes the sheet the picker stands in. |
| `.step(own: f32)` | Parts land on multiples of it. |
| `.picked(key: impl Into<String>)` | The part that has its handles, by its key. |
| `.overlapping()` | A part may be dropped on another one. |
| `.on_place(action: impl Action<T, Placed, M>)` | What the end of a drag does. |
| `.on_pick(action: impl Action<T, Picked, M>)` | What a click on a part does: show it as the picked one. |
| `.shown()` | The letters of a `secret_field` show: for the half of a key that is no secret, as an access key's id. |
| `.signs(less: impl Into<String>, more: impl Into<String>)` | What the minus and the plus do, for a screen reader: `.signs("Slower", "Faster")`. |
| `.step(own: f64)` | How far an arrow or a key goes. |
| `.unit(own: impl Into<String>)` | What stands behind the number: `s`, `%`. |
| `.gap(gap: impl Into<Dist>)` | Between its children: `.gap(Space::Small)`, `.gap(6.0)`. |
| `.pad(pad: impl Into<Pads>)` | Around its children: `.pad(Space::Large)`, `.pad(Pads::of(12.0, 6.0))`. |
| `.align(align: Align)` | Where its children stand across the direction they run in. |
| `.grow()` | Takes the space left over. |
| `.width(width: impl Into<Length>)` | In points, `.width(240.0)`, or a share of the room it is given, `.width(share(0.5))`. |
| `.height(height: impl Into<Length>)` | As `View::width`. |
| `.max_width(width: f32)` | No wider than this, in points. |
| `.size(side: f32)` | A square of this side, for a picture or an icon. |
| `.tone(tone: Tone)` | What its colour says: `.tone(Tone::Good)`. |
| `.strong()` | Bolder. |
| `.muted()` | One step back, for words that matter less. |
| `.number()` | Digits of one width, for numbers that stand below each other. |
| `.round()` | A picture as a circle. |
| `.one_line()` | One line, cut with an ellipsis when it is too long. |
| `.selected(is_selected: bool)` | Looks picked, for a row or a card among others. |
| `.room_for(others: impl IntoIterator<Item = impl Into<String>>)` | The other words a button has at times, so that it is as wide as the longest from the start. |
| `.keeps(secrets: impl IntoIterator<Item = &'s Secret>)` | The secrets a click on it keeps before its handler runs, as they stand in this view's `secret_field`s: all of them or, while one is empty, none. |
| `.fix(button: impl IntoView)` | The button at the end of a `message` that does something about it. |
| `.detail(own: impl Into<String>)` | Quieter words at the end of a `meter`: `3 of 12`. |
| `.disabled(because: impl Into<String>)` | Cannot be used, and says why. |
| `.hint(hint: impl Into<String>)` | Its tooltip; what a screen reader says of an icon or a picture. |
| `.named(name: impl Into<String>)` | What a screen reader says in place of its words: `All tags` on a button `All`. |
| `.icon(own: Icon)` | The icon of a button, a chip, a menu, an item or a field. |
| `.primary()` | The one button that matters here. |
| `.quiet()` | A button without a surface until the pointer is over it. |
| `.danger()` | A button that takes something away for good. |
| `.busy(own: bool)` | It is at work: a button turns, and `.when(Busy, ..)` holds. |
| `.read_only()` | It can be read, marked and copied, and not changed. |
| `.comes_into_view(now: bool)` | What scrolls around it goes to where it is seen, once, when this begins to be true. |
| `.hue(own: u32)` | The place of a `super::tick` among its kind: the app gives neighbours different colours. |
| `.by_itself(own: impl Into<String>)` | Why a `super::tick` is on without the user, `Auto`: it cannot be switched then. |
| `.shortcut(key: impl Into<String>)` | Its key, `Ctrl+Z`: it does what a click does, in `app.player_details`. |
| `.listed_as(does: impl Into<String>)` | What its key does, as the player's list of keys says it: `Add to collection`. |
| `.alone(is_alone: bool)` | Stands alone in its place for as long as this says so: the root of a view in which the user opened a list to find something in. |
| `.in_one_line()` | Clips in one line that scrolls sideways. |
| `.area(key: impl ToString, make: impl FnOnce(Area) -> Area)` | A place in a `drawing` that can do what a view can: it has a look with states, is clicked and dragged, and has a name. |
| `.draws(own: Drawing)` | More shapes, over what a `drawing` has so far. |
| `.spread_out()` | The points of a `drawing` are spread over the whole room it is given, across and down each by itself, while lines, letters and icons keep their size: a chart as wide as its card. |
| `.split_down()` | The parts of a `split` stand below each other. |
| `.at_least(first: f32, second: f32)` | The least either part of a `split` has, in points. |

## A drawing: `drawing(..)`

`Drawing`: Shapes in the order they are drawn, with the size they were made for; the app scales them to the space they get.

| | |
|---|---|
| `size: [f32 ; 2]` |  |
| `is_spread: bool` | Its points are spread over the whole room, across and down each by itself, while lines, letters, icons and round corners keep their size: a chart that is as wide as its card. |
| `shapes: Vec<Shape>` |  |
| `Drawing::new(width: f32, height: f32)` | An empty one of this size; the points of its shapes begin at its top left. |
| `.each_part(look: &mut impl FnMut(&'a Part))` | Every `Part` in it, the ones in others and in cuts too. |
| `.shape(shape: Shape)` | Any `Shape`, for what has no method here. |
| `.line(points: Vec<[f32 ; 2]>, width: f32, color: impl Into<Color>)` | A line through these points. |
| `.rect(at: [f32 ; 2], size: [f32 ; 2], round: f32, fill: impl Into<Color>)` | A filled rectangle: its top left, its size, how round its corners are. |
| `.circle(at: [f32 ; 2], radius: f32, fill: impl Into<Color>)` | A filled circle around `at`. |
| `.shade(at: [f32 ; 2], size: [f32 ; 2], strength: f32)` | Goes dark towards its foot, to `strength` from 0 to 1, so that words stand out on a picture. |
| `.text(at: [f32 ; 2], text: impl Into<String>, size: f32, color: impl Into<Color>)` | Words whose top left is `at`. |

## A colour in it

`Color`: A colour of the theme, or one of the add-on's own.

| | |
|---|---|
| `Color::Tone(Tone)` | A tone of the theme, which follows light, dark and the user's theme. |
| `Color::Text` | The theme's words, from strong to faint. |
| `Color::Muted` | Words that explain. |
| `Color::Faint` | Words that hardly matter. |
| `Color::Line` | The theme's lines. |
| `Color::Surface` | The theme's cards. |
| `Color::Rgba(u8, u8, u8, u8)` | Red, green, blue, alpha. |
| `Color::Pair([u8 ; 4], [u8 ; 4])` | One in a dark theme and one in a light: red, green, blue, alpha. |
| `Color::Of(Hue, u8)` | A colour of the theme, as strong as this of 255. |
| `.faded(strength: f32)` | The same, this strong: 0 is gone, 1 as it is. |

## A shape in it: `.shape(..)`

`Shape`: One shape. Points are logical points from the drawing's top left.

| | |
|---|---|
| `Shape::Line { points: Vec<[f32 ; 2]>, width: f32, color: Color }` | A line through points. |
| `Shape::Trail { points: Vec<[f32 ; 2]>, width: f32, color: Color, from: f32, to: f32 }` | A line whose strength runs from its first point to its last, for a trail that fades. |
| `Shape::Polygon { points: Vec<[f32 ; 2]>, fill: Color }` | A filled area whose corners are the points. |
| `Shape::Rect { at: [f32 ; 2], size: [f32 ; 2], round: f32, fill: Option<Color>, line: Option<Stroke> }` | A rectangle, filled, with a line around it, or both. |
| `Shape::Circle { at: [f32 ; 2], radius: f32, fill: Option<Color>, line: Option<Stroke>, dashes: u8 }` | The same as a circle. |
| `Shape::Ink { points: Packed<Dot> }` | A smooth line whose width and colour change from point to point: ink, the trail of a mouse. |
| `Shape::Glow { at: [f32 ; 2], size: [f32 ; 2], round: f32, reach: f32, color: Color }` | Light around a rectangle: `color` at its edge, gone `reach` points outside it. |
| `Shape::Blur { at: [f32 ; 2], size: [f32 ; 2], round: f32 }` | What lies under the drawing there, the picture, out of focus: frosted glass. |
| `Shape::Cut { at: [f32 ; 2], size: [f32 ; 2], shapes: Vec<Shape> }` | Shapes of which only what lies in a rectangle shows: a glass filled half way. |
| `Shape::Word { center: [f32 ; 2], text: String, size: f32, most: f32, color: Color, face: Face, is_bold: bool, is_number: bool }` | What stands on a key or a badge: the middle of its capitals is `center`, and it is drawn smaller when it is wider than `most`. |
| `Shape::Text { at: [f32 ; 2], text: String, size: f32, color: Color, align: Anchor }` | Words; `align` says which point of them stands at `at`. |
| `Shape::Icon { at: [f32 ; 2], size: f32, icon: Icon, color: Color }` | One of the app's icons. |
| `Shape::Picture { at: [f32 ; 2], size: [f32 ; 2], picture: Picture, round: f32 }` | A picture that fills the rectangle. |
| `Shape::Part(Box<Part>)` | A shape that can do what a node can. |

## The line around a shape

`Stroke`: The line around a shape.

| | |
|---|---|
| `width: f32` |  |
| `color: Color` |  |

## A clip

`Clip`: One clip of the library. It is a copy of what was true when the add-on was told; what changes it goes through the methods the SDK adds.

| | |
|---|---|
| `id: ClipId` |  |
| `game: String` | The game's id (`league-of-legends`); empty for a clip of no game. |
| `game_name: String` |  |
| `title: String` |  |
| `created: Time` | When its first picture was taken. |
| `length: Span` |  |
| `origin: Origin` |  |
| `favourite: bool` |  |
| `bytes: u64` | The size of its file. |
| `is_here: bool` | Whether its video lies on this PC; a clip moved to a storage does not. |
| `tracks: Vec<Track>` | The tracks of its sound. |
| `has_copy: bool` | Whether a storage has a copy of it. |
| `session: BTreeMap<String, String>` | What the game said of its session, each under the game's own name for it: `map`: `Mirage`. |
| `tags: Vec<String>` | The words the user or an add-on put on it. |
| `moments: Vec<Moment>` | What happens in it. |
| `facts: BTreeMap<String, Blob>` | What add-ons know about it, by `<add-on>/<name>`. |
| `.fact() -> Option<F>` | What this add-on knows about it as `F`. |
| `.fact_from(addon: &str) -> Option<F>` | What another add-on, by its id, knows about it; the type comes from a crate both use. |
| `.set_fact(fact: &F)` |  |
| `.forget_fact()` |  |
| `.tag(word: &str)` |  |
| `.untag(word: &str)` |  |
| `.has_tag(word: &str) -> bool` |  |
| `.rename(title: impl Into<String>)` |  |
| `.set_favourite(is_on: bool)` |  |
| `.set_picture(picture: Picture)` |  |
| `.video() -> File` | Its video, to send it: `http::post(url).file("file", clip.video())`. |
| `.picture() -> Picture` | Its picture, to show it. |
| `.picture_at(at: Span) -> Picture` | Its picture at a time. |
| `.ends() -> Time` | When its last picture was taken. |
| `.session(name: &str) -> Option<&str>` | What the game said of its session, by the game's own name for it: `clip.session("map")`. |
| `.moments_of(kind: &'a str) -> impl Iterator<Item = &'a Moment>` | Its moments of a kind, with those that count as it: a headshot is a `kill` too. |

## Finding clips: `clips::find()`

`Find`: A search in the library.

| | |
|---|---|
| `.game(game: impl Into<String>)` |  |
| `.since(time: Time)` |  |
| `.until(time: Time)` |  |
| `.tag(tag: impl Into<String>)` |  |
| `.favourites()` |  |
| `.with_fact()` | Only clips of which this add-on knows this fact. |
| `.at_most(count: u32)` |  |
| `.all() -> Vec<Clip>` |  |

## A point in time

`Time`: A point in time: milliseconds since the Unix epoch.

| | |
|---|---|
| `.millis() -> i64` | Milliseconds since the Unix epoch, as most web services write a time. |
| `.secs() -> i64` | Whole seconds since the Unix epoch. |
| `.day() -> Day` |  |
| `.clock() -> String` | `20:14` |
| `.when() -> String` | As people say it: `Today 20:14`, `Yesterday 20:14`, `12 Dec 20:14`, `12 Dec 2025 20:14`. |

## A length of time

`Span`: A length of time, or a place in a clip: milliseconds.

| | |
|---|---|
| `.millis() -> i64` |  |
| `.secs() -> f64` |  |

## A day

`Day`: A day of the user's calendar. It is written `2026-12-27`, which sorts and is a good key; `Day::name` is for people.

| | |
|---|---|
| `.date() -> (i64, u8, u8)` | Year, month and day, each as people count them. |
| `.name() -> String` | `Friday, 27 December` |

## What happened in a clip

`Moment`: Something that happens at a time in a clip.

| | |
|---|---|
| `kind: String` | The kind, in the words of whoever found it (`kill`, `highscore`). |
| `counts_as: Vec<String>` | The kinds it is as well: a `headshot` counts as a `kill` (`Moment::is`). |
| `label: String` | What the user reads: `Triple kill`. |
| `count: u32` | How many of them it stands for, when it sums up others: a streak of three kills is one moment with 3. |
| `at: Span` |  |
| `length: Span` | How long it goes on; zero for a point. |
| `weight: u8` | How much it matters against the others, 0 to 100: where little fits, the heavier ones stay. |
| `icon: Option<Icon>` | Its sign. |
| `tone: Tone` |  |
| `.is(kind: &str) -> bool` | Whether it is of this kind or counts as it: a `headshot` is a `kill`. |

## A card on the wall

`CardFace`: What an add-on says on a clip's card (`Setup::card`): `CardFace::new().title("Ace").badge(badge(Icon::TROPHY))`.

| | |
|---|---|
| `CardFace::new()` |  |
| `.title(title: impl Into<String>)` | Stands in the place of the title when the user gave the clip none. |
| `.line(line: impl Into<String>)` | The second line. |
| `.badge(badge: Badge)` | A mark in the picture's corner. |
| `.picture(picture: Picture)` | A small round picture before the words. |

## A badge: `badge(icon)`

`Badge`: A small mark on a card, in white on a dark ground. An icon alone in `Tone::Accent` stands on that colour; in another tone it has the tone's colour itself.

| | |
|---|---|
| `icon: Option<Icon>` |  |
| `text: String` |  |
| `long_text: String` | Words for an icon alone where there is more room than on a card: beside the player. |
| `tone: Tone` |  |
| `hint: String` |  |
| `progress: Option<f32>` | How far something is, 0 to 1: a ring around an icon alone, with words a bar along the picture's foot. |
| `step: Option<[u8 ; 2]>` | For a job in steps, which one `progress` is of, and of how many: `[2, 3]`. |
| `.hint(hint: impl Into<String>)` | The words of its tooltip. |
| `.text(text: impl Into<String>)` |  |
| `.long_text(text: impl Into<String>)` | Words for an icon alone where there is more room than on a card: beside the player. |
| `.tone(tone: Tone)` |  |
| `.progress(part: f32)` | How far it is, 0 to 1. |
| `.step(at: u8, of: u8)` | The step of a job that `Self::progress` is of, and how many it has. |

## Over a group on the wall

`Heading`: What stands over a group of clips on the wall (`Setup::wall`). It has one form for every game, so a wall of several games stays calm. Over a single clip there is no heading: its title and line stand on the card.

| | |
|---|---|
| `title: String` |  |
| `picture: Option<Picture>` | Before the title: a champion, a map. |
| `line: String` | Quieter words behind the title: `Ranked · 31 min`. |
| `chips: Vec<Badge>` | Short words with a tone: `Victory`. |
| `pictures: Vec<NamedPicture>` | Small ones at the end: the items of a build. |
| `drawing: Option<Drawing>` | Behind them, 96 by 24 points: how a score went, how close a match was. |
| `single_game_view: Option<Box<Node>>` | A view of its own in place of all that, on the wall of this game alone. |
| `Heading::new(title: impl Into<String>)` |  |
| `.picture(picture: Picture)` | Before the title. |
| `.line(line: impl Into<String>)` | Quieter words behind the title. |
| `.chip(text: impl Into<String>, tone: Tone)` | A short word with a tone. |
| `.small_picture(picture: Picture, name: impl Into<String>)` | A small picture at the end, with its name. |
| `.drawing(drawing: Drawing)` | A small drawing at the end, 96 by 24 points: how a score went, how close a match was. |
| `.single_game_view(view: impl IntoView)` | A view of your own in place of the whole heading, while only this game is on the wall. |
| `.menu(entries: impl IntoIterator<Item = Entry>)` | Its menu. |
| `.clips_in_one_line()` | Its clips in one line that scrolls sideways. |

## On the timeline

`Mark`: Something on the timeline (`Setup::moments`, `Setup::lane`).

| | |
|---|---|
| `moment: Moment` |  |
| `detail: Option<Node>` | Below the preview while the pointer rests on it. |
| `Mark::new(kind: impl Into<String>, at: Span)` | A moment of its own. |
| `Mark::on(moment: &Moment)` | More about a moment the clip has. |
| `.label(label: impl Into<String>)` |  |
| `.lasts(length: Span)` | How long it goes on. |
| `.icon(icon: Icon)` |  |
| `.tone(tone: Tone)` |  |
| `.detail(view: impl crate::view::IntoView)` | Stands below the preview while the pointer rests on it. |

## An entry in a menu: `entry(words, method)`

`Entry`: An entry of a menu.

| | |
|---|---|
| `.variants(entries: impl IntoIterator<Item = Entry>)` | The other ways to do what the entry does by itself, beside it: the one it runs as is `Entry::checked`. |
| `.detail(detail: impl Into<String>)` | A quiet word at its end: what it comes to, `1080p60 · 12 MB`. |
| `.note(note: impl Into<String>)` | A quiet line below the entries beside it. |
| `.icon(icon: Icon)` | One of the app's icons. |
| `.checked(is_checked: bool)` | With a check mark. |
| `.danger()` | Drawn as something that cannot be taken back. |
| `.disabled(because: impl Into<String>)` | Cannot be picked, and says why. |
| `.key(key: impl Into<String>)` | Its key, `Del` or `Ctrl+Shift+N`, while what has the menu has the focus. |

## A picture

`Picture`: Where a picture comes from. The app loads it off the frame and keeps it.

| | |
|---|---|
| `Picture::Asset(String)` | A file of the add-on's package, `pictures/ahri.png`. |
| `Picture::Kept(String)` | A picture the add-on stored (`pictures::keep`). |
| `Picture::Clip(ClipId)` | The clip's own picture. |
| `Picture::ClipAt { clip: ClipId, at: Span }` | The clip's picture at a time. |
| `Picture::Game(String)` | The art of a game by its id. |
| `Picture::Letters(String)` | The first letter or two of a name on a quiet surface, for a face whose picture is not here. |

## What a colour says

`Tone`: What a colour says. The theme decides how it looks.

| | |
|---|---|
| `Tone::Accent` |  |
| `Tone::Good` |  |
| `Tone::Warning` |  |
| `Tone::Bad` |  |
| `Tone::Neutral` | None of its own, and what a tone reads as that this version does not know yet. |

## A request: `http::get(url)`

`Request`: A request; `.await` sends it.

| | |
|---|---|
| `.header(name: &str, value: impl Into<String>)` |  |
| `.secret_header(name: &str, before: &str, secret: &Secret)` | A header with a secret in it: `.secret_header("Authorization", "Bearer ", &prefs.token)`. |
| `.root(pem: impl Into<String>)` | Trusts this one root certificate (PEM) and no other: for a program on this PC that signs its own, `http::get("https://127.0.0.1:2999/..")`. |
| `.timeout(longest: Span)` | How long the server may take to begin its answer, 30 seconds unless you say something else: `.timeout(secs(3))` for a program on this PC that may not be there. |
| `.json(value: &impl Serialize)` | Sends a value as JSON. |
| `.bytes(bytes: Vec<u8>)` | Sends bytes as they are. |
| `.body(file: impl Into<File>)` | Sends one file as the whole body. |
| `.field(name: &str, value: impl Into<String>)` | A field of a form. |
| `.file(name: &str, file_name: &str, file: impl Into<File>)` | A file of a form. |
| `.progress(shown: impl Into<Progress>)` | Shows how far it is, in a job or in a view. |
| `.any_status()` | Takes an answer of 400 and above too. |

## Its answer

`Reply`: What a server answered.

| | |
|---|---|
| `.status() -> u16` |  |
| `.header(name: &str) -> Option<&str>` |  |
| `.bytes() -> &[u8]` |  |
| `.text() -> String` |  |
| `.json() -> Result<T>` | The JSON of the answer as a type. |

## An error

`Error`: An error with the words the user reads first and its causes behind them.

| | |
|---|---|
| `Error::new(text: impl Into<String>)` |  |
| `Error::of(kind: FaultKind, text: impl Into<String>)` | One that says why to whoever called: `Error::of(FaultKind::Missing, "No such match")`. |
| `.text() -> &str` | What the user reads. |
| `.detail() -> String` | Everything, for the log. |
| `.kind() -> Option<FaultKind>` | Why an operation of the app failed, when that is what this is. |
| `.is(kind: FaultKind) -> bool` | Whether it is an operation of the app that failed for this reason: `error.is(FaultKind::Missing)`. |
| `.context(text: impl Into<String>)` | The same error behind better words. |

## Why something failed

`FaultKind`: Why an operation did not work, for code that goes on another way then.

| | |
|---|---|
| `FaultKind::NotAllowed` | The add-on has no permission for it. |
| `FaultKind::Missing` | The thing asked for does not exist: the clip, the file, the other add-on. |
| `FaultKind::Unreachable` | No answer: the network, the recorder. |
| `FaultKind::Busy` | Something else goes first. |
| `FaultKind::Lost` | It broke off on its way and may have been done all the same, such as a message that was sent and never confirmed. |
| `FaultKind::Declined` | The user said no. |
| `FaultKind::Full` | There is no room for it. |
| `FaultKind::Failed` | It was tried and did not work: whatever has no word of its own above, or one this version does not know yet. |

## What an add-on asks the user for: `app.may(..)`

`Permission`: What an add-on may do beyond showing things and keeping its own data.

| | |
|---|---|
| `Permission::Internet(String)` | A host by its name, `discord.com`; `*.example.com` for all below it, with at least two words behind the `*.`. |
| `Permission::Entered(String)` | The address the user entered into this setting of the add-on, a text or a secret, by its key: that scheme, host and port and no other, as it stands there at the moment of the request. |
| `Permission::SendClips` | Send a clip's video or picture to the hosts it may reach. |
| `Permission::Files(String)` | Read a folder: `steam:730/game/csgo` for a game's install, `riot:league_of_legends` for one of Riot's by its product name, `appdata:Name` for another program's data. |
| `Permission::HomeNetwork` | Offer a clip to other devices at home. |
| `Permission::ChangeClips` | Titles, tags, favourites, pictures. |
| `Permission::MakeClips` | Put new clips into the library. |
| `Permission::DeleteClips` |  |
| `Permission::Record` | Start and stop recordings of its own. |
| `Permission::Game` | Say what happens in the game it brings. |
| `Permission::Storage` | Keep copies of clips in the place the user sets up, and take a video off this PC once its copy is checked and the user wants that. |
| `Permission::Input` | See which keys were pressed and how the mouse moved while a clip was recorded. |
| `Permission::Sound` | Hear the sound of clips, the user's own voice too, and put another in its place in a copy. |

## What a line about it is about: `app.rule(..)`

`Matter`: What a rule is about. Backspin has its name in every language, so every add-on reads the same way.

| | |
|---|---|
| `Matter::Network` | It connects to something outside this PC. |
| `Matter::Clips` | It reads clips and what the library knows about them. |
| `Matter::RemoveVideos` | It deletes videos of clips from this PC. |
| `Matter::Credentials` | It keeps a key, a password or a sign-in. |
| `Matter::Background` | It works while Backspin's window is closed. |
| `Matter::Browser` | It opens pages in the user's browser. |
| `Matter::GraphicsCard` | It converts videos on the graphics card. |

## Icons

`Icon::TROPHY` in the code, `icon = "trophy"` in `Cargo.toml`.

`ARROW_CLOCKWISE`, `ARROW_COUNTER_CLOCKWISE`, `ARROW_DOWN`, `ARROW_LEFT`, `ARROW_LINE_LEFT`, `ARROW_LINE_RIGHT`, `ARROW_RIGHT`, `ARROW_SQUARE_OUT`, `ARROW_UP`, `BOOKMARK_SIMPLE`, `BROADCAST`, `CARET_DOWN`, `CARET_LEFT`, `CARET_LINE_LEFT`, `CARET_LINE_RIGHT`, `CARET_RIGHT`, `CARET_UP`, `CHECK`, `CHECK_CIRCLE`, `CHECK_SQUARE`, `CIRCLE`, `CIRCLE_NOTCH`, `CLOCK`, `CLOCK_COUNTER_CLOCKWISE`, `CLOUD`, `COFFEE`, `COPY`, `CORNERS_IN`, `CORNERS_OUT`, `CPU`, `CROSSHAIR`, `DOTS_THREE`, `DOTS_THREE_VERTICAL`, `EXPORT`, `EYE`, `EYE_SLASH`, `FAST_FORWARD`, `FILE_VIDEO`, `FILM_STRIP`, `FIRE`, `FIRST_AID`, `FLOPPY_DISK`, `FOLDER_OPEN`, `FOLDER_SIMPLE`, `FUNNEL_SIMPLE`, `GAME_CONTROLLER`, `GAUGE`, `GEAR`, `GLOBE`, `GRAPHICS_CARD`, `HANDSHAKE`, `HARD_DRIVES`, `HEADPHONES`, `IMAGE`, `INFO`, `KEYBOARD`, `LIGHTNING`, `LINK_SIMPLE`, `MAGNIFYING_GLASS`, `MICROPHONE`, `MICROPHONE_SLASH`, `MINUS`, `MINUS_SQUARE`, `MOMENTS`, `MONITOR`, `MOUSE`, `MUSIC_NOTE`, `PALETTE`, `PAUSE`, `PENCIL_SIMPLE`, `PLAY`, `PLUS`, `PROHIBIT`, `RECORD`, `REPEAT`, `REPLAY`, `REWIND`, `SCISSORS`, `SIDEBAR_SIMPLE`, `SKIP_BACK`, `SKIP_FORWARD`, `SKULL`, `SLIDERS_HORIZONTAL`, `SPEAKER_HIGH`, `SPEAKER_SIMPLE_HIGH`, `SPEAKER_SIMPLE_X`, `SPEAKER_X`, `SQUARE`, `STACK`, `STAR`, `STAR_FILL`, `STOP`, `TAG`, `TARGET`, `TRASH`, `TROPHY`, `USERS`, `WARNING`, `WARNING_CIRCLE`, `X`, `X_CIRCLE`
