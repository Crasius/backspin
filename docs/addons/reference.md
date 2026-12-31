# Reference

What you can call and the types you meet first, written from the code by a test. The editor shows the same words. Every place is a method of `Setup`: [places.md](places.md), or type `app.`.

Lengths of time are written `secs(3)`, `mins(5)`, `hours(24)` and `millis(250)`.

## Without a module before it

| | |
|---|---|
| `inject() -> Rc<T>` | The add-on's one instance of another struct, made at its first use: put what several parts share into one, and its handlers work in every view. |
| `spawn(work: impl Future<Output = Result> + 'static) -> Task` | Goes on with something in the background; its error lands in the log and as a line for the user, like a handler's. |
| `id() -> String` | The id of this add-on. |
| `info(text: impl Into<String>)` | A line in the log. |
| `warn(text: impl Into<String>)` | A line in the log that somebody should look at. |

## Widgets

| | |
|---|---|
| `path(from: [f32; 2]) -> Path` | Lines and curves that begin here. |
| `added() -> View<Others>` | What other add-ons have in the area this view stands instead of. |
| `pressable(name: impl Into<String>, face: impl IntoView) -> View` | A button that looks like `face`: `pressable("Open match", card).on_click(Self::open)`. |
| `toggleable(name: impl Into<String>, value: &impl Bind<bool>, face: impl IntoView) -> View<bool>` | A switch that looks like `face`; `.when(Checked, ..)` says how it looks when it is on. |
| `pickable(name: impl Into<String>, is_picked: bool, face: impl IntoView) -> View` | One of several of which one is picked, in a `walk`; `.when(Checked, ..)` says how the picked one looks. |
| `walk(way: Walk, children: impl Children) -> View` | One stop for Tab, in which the arrows go from one control to the next: tiles to pick from, a bar of tools, a calendar (`Walk::Both`). |
| `range(name: impl Into<String>, value: &impl Bind<f64>, within: RangeInclusive<f64>) -> Ranging` | A number the user turns, with a face of your own: a knob, a rating, a scrubber. |
| `point(name: impl Into<String>, value: &impl Bind<[f64; 2]>, [across, down]: [RangeInclusive<f64>; 2]) -> Pointing` | A place the user moves on a surface, with a face of your own: a colour, a crop, a target. |
| `avatar(name: impl Into<String>, face: impl Into<Option<Picture>>) -> View` | The face of somebody, or the first letters of the name without a picture: `avatar("Ahri", None)`. |
| `presence(name: impl Into<String>, face: impl Into<Option<Picture>>, tone: Tone) -> View` | An `avatar` of 36 points with a dot that says how somebody is: here, away, in a match. |
| `banner(tone: Tone, title: impl Into<String>, words: impl Into<String>, does: impl Children) -> View` | Something the user should know, across the top of a page, with what can be done about it: `banner(Tone::Warning, "The disk is nearly full", "12 GB are left.", button("Free some"))`. |
| `bars(values: impl IntoIterator<Item = (N, f32)>) -> View` | A bar for each of a few numbers with its name under it, as wide as its room: `bars([("Mon", 3.0), ("Tue", 8.0)])`. |
| `breadcrumb(crumbs: impl Children) -> View` | The way to where the user is, a caret between two of its parts: `breadcrumb((crumb("Games").on_click(Self::games), label("Counter-Strike 2")))`. |
| `crumb(name: impl Into<String>) -> View` | A part of a `breadcrumb` the user can go back to. |
| `carousel(name: impl Into<String>, pages: impl Children) -> View` | One thing at a time out of a few, each as wide as the room: `carousel("What is new", pages)`. |
| `chart(name: impl Into<String>) -> Chart` | Lines over the same steps, as wide as its room. |
| `compare(name: impl Into<String>, before: impl IntoView, after: impl IntoView) -> View` | Two of the same size over each other, and a line the user wipes from one to the other: `compare("Before and after", picture(before), picture(after))`. |
| `counted(view: impl IntoView, count: usize) -> View` | Something with how many new ones there are on its corner, `99+` from a hundred on, and as it is without any: `counted(button("").icon(Icon::USERS), self.waiting.get())`. |
| `feed(events: impl IntoIterator<Item = Happened>) -> View` | What happened one after the other, along a line: `feed([happened("1:05", "Ace").tone(Tone::Good)])`. |
| `happened(time: impl Into<String>, title: impl Into<String>) -> Happened` | One line of a `feed`: when, and what. |
| `foldout(title: impl Into<String>, inside: impl Children) -> View` | A line that shows and hides what is below it, without asking the add-on: `foldout("Details", (text(..), text(..)))`. |
| `keycaps(keys: impl AsRef<str>) -> View` | Keys as they look on a keyboard: `keycaps("Ctrl+Shift+R")`. |
| `knob(name: impl Into<String>, value: &impl Bind<f64>, within: RangeInclusive<f64>) -> View<f64>` | A knob: a drag up or the wheel turns it, the arrows step, and it says its number. |
| `rating(name: impl Into<String>, value: &impl Bind<f64>, most: u16) -> View<f64>` | How many of a few stars: `rating("How good was it?", &self.stars, 5)`. |
| `ring(name: impl Into<String>, part: f32) -> View` | How far something is, from 0 to 1, as a ring around its number: `ring("Uploaded", 0.72)`. |
| `shares(parts: impl IntoIterator<Item = (N, f32, C)>) -> View` | What a whole is made of, as one bar with its words under it: `shares([("Won", 14.0, Tone::Good), ("Lost", 6.0, Tone::Bad)])`. |
| `spark(points: impl IntoIterator<Item = f32>) -> View` | The run of a few numbers without a word, as wide as its room: `spark([3.0, 8.0, 5.0])`. |
| `steps(names: impl IntoIterator<Item = impl Into<String>>, now: usize) -> View` | The steps of something that takes a few, and at which of them the user is, the first at 0: `steps(["Folder", "Quality", "Done"], 1)`. |
| `swatches(value: &impl Bind<usize>, colors: impl IntoIterator<Item = (N, C)>) -> View` | One of a few colours, each with its name: `swatches(&self.color, [("Red", RED), ("Blue", BLUE)])`. |
| `tiles(value: &impl Bind<usize>, tiles: impl IntoIterator<Item = Tile>) -> View` | A few ways side by side, each a tile with words, of which one is picked: They stand under each other where the room is narrow. |
| `tile(title: impl Into<String>) -> Tile` | One of `tiles`. |
| `track(marks: impl IntoIterator<Item = (f32, V)>) -> View` | Things at their place along a line, from 0 at its start to 1 at its end: the kills of a match, the rounds of a map. |
| `flag(name: impl ToString) -> Flag` | Something that is on or off in the app: whether more is shown, whether a menu is open. |
| `value(name: impl ToString, start: f64, within: RangeInclusive<f64>) -> Number` | A number in the app, which a `range` turns and looks outside of it follow: |
| `place(name: impl ToString, start: [f64; 2], within: [RangeInclusive<f64>; 2]) -> Position` | Two numbers in the app, across and down, which a `point` moves and looks outside of it follow: a colour, the part of a picture that is seen, a stick. |
| `clock(name: impl ToString, length: Span) -> Clock` | Runs from 0 to 1 in this time: a spinner, a title that comes in, a playhead. |
| `pointer(group: impl ToString) -> Pointer` | Where the pointer is over the view or the area that says `.group(name)`, in shares of it: the line of a chart, a picture that is wiped open. |
| `local(name: impl ToString, start: T) -> State<T>` | A value of the add-on that belongs to the view and goes with it, by a name: what a function that makes a part of a view remembers without a field in your struct. |
| `scope(id: impl ToString, make: impl FnOnce() -> R) -> R` | Gives the names of `flag`, `value`, `clock` and `local` inside a room of their own, so what a function makes can stand in a view twice. |
| `each(items: impl IntoIterator<Item = T>, id: impl Fn(&T) -> K, make: impl Fn(T) -> V) -> Vec<View>` | A view for each of them, each known by what `id` says of it: it keeps what is typed, open and turned in it when others come and go. |
| `entry(label: impl Into<String>, a handler) -> Entry` | An entry of a menu: `entry("Rename", Self::rename.with(id))`, `entry("Show all", all.flip())`. |
| `separator() -> Entry` | A line between two groups of a menu's entries. |
| `player(clip: ClipId) -> Player` | The player of a clip: the picture with the app's controls, or its parts wherever you put them. |
| `piece(words: impl Into<String>) -> Piece` | A few words with a look of their own: `piece("Ace").strong().ink(Tone::Good)`. |
| `time_text(time: Span) -> Piece` | A time as words: `text(time_text(clip.length))` is `0:24`, and with `.decimals(2)` `0:24.15`, or `0:24,15` where the user's language writes it so. |
| `share(amount: impl Into<Amount>) -> Length` | A share of the room something is given: `.width(share(0.5))`. |
| `narrow(below: f32) -> While<Style>` | The room is less than so many points wide. |
| `wide(width: f32) -> While<Style>` | The room is at least so many points wide. |
| `low(below: f32) -> While<Style>` | The place the whole view is in is less than so many points high. |
| `high(height: f32) -> While<Style>` | The place the whole view is in is at least so many points high. |
| `anywhere(group: impl Into<String>, condition: C) -> While<C::Changes>` | It holds for one of all views and areas that say `.group(name)`, wherever they stand: a line of a chart and its word below it, all the matches of one team in a draw. |
| `row(children: impl Children) -> View` | Side by side. |
| `column(children: impl Children) -> View` | Below each other. |
| `wrap(children: impl Children) -> View` | Side by side, going on in the next line. |
| `grid(columns: u16, children: impl Children) -> View` | In so many columns, line after line. |
| `table(rows: impl Children) -> View` | Rows below each other whose parts line up in columns, each as wide as it needs to be: `table(players.iter().map(\|player\| row((label(&player.name), text(player.kda)))).collect::<Vec<_>>())`. |
| `stack(children: impl Children) -> View` | Over each other. |
| `split(share: f32, first: impl IntoView, second: impl IntoView) -> View` | Two parts with a handle between them; the first gets this share of the width. |
| `columns(least: f32, first: impl IntoView, second: impl IntoView) -> View` | Two halves of a page of settings, side by side; below each other where one of them would get less than `least`. |
| `scroll(children: impl Children) -> View` | Scrolls when it is higher than its space. |
| `card(children: impl Children) -> View` | A surface with padding; rows of `setting` go straight into it: `card((setting(..), setting(..)))`. |
| `surface(children: impl Children) -> View` | One of the cards that stand over the app like those of the clip viewer, for a `stage`. |
| `section(title: impl Into<String>, children: impl Children) -> View` | A headed part of a page. |
| `setting(label: impl Into<String>, control: impl IntoView) -> View` | A line of a settings page: its name on the left, the control on the right. |
| `message(text: impl Into<String>) -> View` | In a card of settings, a line about the rows above it with the sign of its tone: `message(t!("test.failed")).tone(Tone::Bad)`. |
| `figures(figures: impl IntoIterator<Item = Figure>) -> View` | In a card of settings, big numbers over what they count, in even columns: `figures([figure(3, "Waiting"), figure(None, "Uploaded")])`. |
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
| `empty(icon: Icon, title: impl Into<String>, text: impl Into<String>) -> View` | Nothing here yet, and what to do about it; `column(empty(..)).align(Align::Center)` puts it into the middle. |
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
| `select(choices: impl IntoIterator<Item = impl Into<Choice>>, chosen: impl Into<Option<usize>>) -> View<usize>` | One of several, from a list that opens; the value is the place in the choices. |
| `segments(choices: impl IntoIterator<Item = impl Into<Choice>>, value: &impl Bind<usize>) -> View<usize>` | One of a few, side by side. |
| `tabs(choices: impl IntoIterator<Item = impl Into<Choice>>, value: &impl Bind<usize>) -> View<usize>` | The heads of a page's parts; the value is the place of the open one. |
| `menu(label: impl Into<String>, entries: impl IntoIterator<Item = Entry>) -> View` | A button that opens entries. |
| `list(count: usize, row_height: f32, make: impl Fn(usize) -> I) -> View` | Many rows of one height. |
| `keyed_list(key: &str, count: usize, row_height: f32, make: impl Fn(usize) -> I) -> View` | `list` with a name, for a view with more than one. |
| `item(label: impl Into<String>, lines: impl Children) -> View` | A line of a list or a tree; `lines` are the lines below it, which the app folds. |
| `shelf(names: Shelf, lines: impl Children) -> View` | The list of a rail when its lines are what the user sorts by (`Shelf`): the app's filter offers them too, and its own buttons call them by their name. |
| `tick(label: impl Into<String>, is_on: bool) -> View<bool>` | One thing among others that is switched as a whole: a folder the clip is in. |
| `sentence(start: impl Into<String>, phrases: impl IntoIterator<Item = Phrase>, end: impl Children) -> View<Picked>` | A line in a frame that reads as one sentence whose values open their choices (`.on_pick(..)` gets the phrase's key): `sentence("Clips", phrases)`. |
| `phrase(key: impl ToString, (lead, value): (impl Into<String>, impl Into<String>), name: impl Into<String>) -> Phrase` | A part of a `sentence`: `from Counter-Strike 2`, and what the value is called. |
| `tokens(words: impl IntoIterator<Item = impl Into<String>>) -> View<String>` | Small words in one box with a field behind them: `.on_remove(..)` and `.on_submit(..)`. |
| `opener(label: impl Into<String>, key: impl Into<String>) -> View` | Looks like a search field and opens something when it is clicked; `key` does the same. |
| `finder(value: &impl Bind<String>, lines: impl Children) -> View<String>` | A field that follows a value, over what it finds: `lines`, best first. |
| `board(size: [f32; 2], parts: impl IntoIterator<Item = BoardPart>) -> View<Placed>` | Parts the user moves and sizes, on a board of `size` in units of your own. |
| `board_part((key, label): (impl Into<String>, impl Into<String>), at: [f32; 2], size: [f32; 2], drawing: Drawing) -> BoardPart` | A part of a `board`: its key, what a screen reader calls it, its corner, its size and what it looks like. |
| `picker(placeholder: impl Into<String>, rows: impl IntoIterator<Item = PickRow>) -> View<Picked>` | Rows to pick from while typing. |
| `options(rows: impl IntoIterator<Item = PickRow>) -> View<Picked>` | A few rows to pick from, without a field. |
| `pick_action(key: impl ToString, label: impl Into<String>) -> PickRow` | A row of a `picker` that is something to do: it has no box. |
| `pick_choice(key: impl ToString, label: impl Into<String>, choices: impl IntoIterator<Item = impl Into<String>>, chosen: usize) -> PickRow` | A row of a `picker` with a few choices side by side; `.on_set(..)` gets the place. |
| `pick_row(key: impl ToString, label: impl Into<String>, is_on: impl Into<Option<bool>>) -> PickRow` | A row of a `picker`; `is_on` is `None` when it holds for some of what this is about. |
| `clip_grid(clips: impl IntoIterator<Item = ClipId>) -> View` | Clips as the library shows them, with their pictures and menus. |
| `shown_count() -> View` | `6 clips`: how many the wall shows now, with what the user narrowed. |

## Areas and regions, in a view

| | |
|---|---|
| `region::region(name: impl AreaName) -> View<Region>` | A place others can add to; `setup` opens it with `app.opens("match")`. |
| `region::original() -> View` | What stood there before this add-on wrapped or replaced it: the app's own area, or what the add-on before this one made of it. |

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
| `app::pick_folder(title: impl Into<String>).await -> Result<Option<String>>` | Lets the user pick the folder a `storage` keeps its clips in; `None` when they close the dialog. |
| `app::sleep(span: Span).await -> Result` | Goes on after a while. |
| `app::now() -> Time` | What time it is. |
| `app::running_game() -> Option<String>` | The game that runs, by its id; the one in front when several do. |
| `app::running_games() -> Vec<GameRun>` | Every game that runs, the one in front first. |
| `app::has(addon: &str) -> bool` | Whether another add-on, by its id, works here in a version this one was made for. |
| `app::run_of(game: &str) -> Option<GameRun>` | The run of `game`, while it runs. |

## Clips

| | |
|---|---|
| `clips::get(id: ClipId) -> Option<Clip>` | The clip of an id, if it is still there. |
| `clips::described() -> Described` | What the clips are described by, in the user's language: the kinds of their moments, and what a game said of their sessions. |
| `clips::find() -> Find` | Looks for clips: `clips::find().game("cs2").favourites().all()`. |
| `clips::every() -> Rc<Vec<Clip>>` | Every clip, the newest first, for what is worked out of the whole library. |
| `clips::tag(clips: impl IntoIterator<Item = ClipId>, words: &[impl AsRef<str>])` | Puts words on clips, after `app.may(Permission::ChangeClips, "to ..")` in `setup`: `clips::tag([clip.id], &["ace", "clutch"])`. |
| `clips::untag(clips: impl IntoIterator<Item = ClipId>, words: &[impl AsRef<str>])` | Takes words off clips. |
| `clips::set_facts(facts: impl IntoIterator<Item = (ClipId, F)>)` | Keeps something about several clips at once, each with its own: one change of the library, not one for every clip. |
| `clips::facts_of(facts: impl IntoIterator<Item = (ClipId, F)>) -> ClipOp` | The change `set_facts` makes, for `change`. |
| `clips::change(op: ClipOp).await -> Result` | Changes clips and waits for it, for whoever has more to do when one does not take it than let the app say so. |
| `clips::delete(clips: Vec<ClipId>).await -> Result` | Moves clips to the bin, after the app asked the user. |

## The recorder

| | |
|---|---|
| `recorder::save_clip().await -> Result` | Saves what just happened as a clip, as the key does. |
| `recorder::save_last(length: Span).await -> Result` | Saves the last `length`. |
| `recorder::bookmark(label: impl Into<String>)` | A mark at this point of whatever is being recorded. |
| `recorder::record(run: &GameRun, title: impl Into<String>).await -> Result<Recording>` | Records this run of a game from now on (`app::run_of`), and never another one: when it is over by then, this is an error. |
| `recorder::now(fact: &F)` | What the game says now. |
| `recorder::no_longer()` | The game no longer says anything of this: the match is over. |
| `recorder::happened(kind: &str, at: Time)` | Something happened in the game: one of the kinds it declared, at a time. |

## Pictures, sound and new videos

| | |
|---|---|
| `media::kept(name: impl Into<String>) -> Picture` | A picture this add-on keeps, by its name. |
| `media::keep_picture(name: impl Into<String>, data: Vec<u8>).await -> Result` | Keeps a picture (PNG or JPEG) under a name, for `kept`. |
| `media::draw(name: impl Into<String>, size: (u32, u32), view: impl IntoView).await -> Result` | Draws a view as a picture and keeps it under a name; it is always 360 points high, whatever its pixels. |
| `media::compose(title: impl Into<String>) -> Video` | A new video from parts of clips; it lands in the library. |
| `media::portable(clip: impl Into<ClipId>) -> Portable` | A copy any phone and any site can play: H.264 with one stereo track, at most 1080 lines high. |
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
| `sheet::open(title: impl Into<String>, sheet: S)` | Opens a dialog. |
| `sheet::popup(title: impl Into<String>, sheet: S)` | Opens a small one at what the user just clicked: a list to pick from, one setting. |
| `sheet::stage(title: impl Into<String>, sheet: S)` | Opens it over all of the app, as the clip viewer opens: its cards are the `surface`s of the view, and a view without one stands on one. |
| `sheet::close()` | Closes the sheet this is called in: from a handler of its view, from its `run`, or from work that one of them `spawn`ed. |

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
| `.when(a method that returns bool)` | Only there while this is so: `fn has_notes(&self) -> bool`, or with what the place is about, `fn has_notes(&self, clip: &Clip) -> bool`. |
| `.icon(icon: Icon)` | One of the app's icons. |
| `.title(title: &str)` | What the user calls it, for what stands beside an area: `app.beside(..).title("Build tips")`. |
| `.for_many(words: impl Fn(u32) -> String)` | Its words on a selection of several, from their number: `.for_many(\|count\| t!("tag_many", count))`. |
| `.in_selection_bar(label: &str, hint: &str, name: impl Fn(u32) -> String)` | A button too in the bar that shows while clips are selected, with the icon of `More::icon`. |
| `.changes_clip()` | It changes the clips, so it rests while another change of them is being saved. |
| `.one_clip()` | Entries about one clip alone: in the menu of a selection they are asked for with the clip the menu was opened on. |
| `.game(game: &str)` | Only for this game: its clips, its page in the settings. |
| `.key(key: &str)` | Its key, `Ctrl+Shift+M`. |
| `.action(name: &str)` | What it does, by a name that stays. |
| `.group(group: Group)` | What it belongs to, so it stands with what is alike, of the app and of other add-ons: `.group(group::UPLOADS)`. |
| `.alone(words: impl Into<String>)` | Its words while no other add-on is in its group, where no word of the group stands over it: "NAS" under Uploads, `.alone("Upload to the NAS")` in the menu itself. |
| `.on_close(a handler)` | What happens when the user left the place, as when they close the player: what is to start anew when they come back is put away here. |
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
| `.group(group: Group)` | Which pages are one entry in the navigation, with a tab for each, also of several add-ons: `.group(group::MATCHES)`. |
| `.alone(words: impl Into<String>)` | Its words in the navigation while no other page is in its group; its title without them. |
| `.key(key: &str)` | Opens it from every page: `Ctrl+Shift+A`. |
| `.order(order: i32)` | Before others when lower; zero says nothing. |
| `.when(stands: impl Fn(&T) -> bool + 'static)` | Only in the navigation while this is so, for a page that has nothing to show at first. |

## What follows a widget

`View`: A piece of a view. `V` is what its `on_change` brings: the text of a field, the state of a toggle; nothing for most.

| | |
|---|---|
| `.about(value: &impl Serialize)` | What this one is about, for those who fill it: an id, or any data of the add-on's own. |
| `.or(view: impl Children)` | What stands there while no add-on replaces it. |
| `.key(key: impl ToString)` | Keeps its state (what is typed, how far it is scrolled) when its neighbours change. |
| `.on_click(a handler)` | What a click does. |
| `.on_arrive(a handler)` | What happens once it is on the screen: the user opened it. |
| `.on_return(a handler)` | What happens when the pointer is back in the window while it is on the screen, as after a look at the browser. |
| `.shows(key: impl ToString, title: impl Into<String>, a method that returns the clips)` | Puts the clips on the wall that a method of yours says, `Self::best`, when it is clicked. |
| `.showing(shows: Shows, a method that returns the clips)` | `View::shows` with the words your handlers open too: `app::open(Target::Wall(shows))`. |
| `.when_empty((icon, title): (Icon, impl Into<String>), text: impl Into<String>, way: impl Into<String>)` | What stands on the wall while `View::shows` has no clip: a title, how clips get there, and the button that leads back to all clips. |
| `.clip(clip: ClipId)` | Makes it a clip of the app, whatever you draw: a click opens the clip, and in the library a right click brings the clip's menu, with what add-ons have there. |
| `.on_rename(a handler that gets String)` | Lets the user type over its label, with F2 or a double click; the handler gets the new one. |
| `.renaming(is_renaming: bool)` | Asks for its name right now: the label is a field with the keyboard in it for as long as this says so. |
| `.tools(tools: impl Children)` | Buttons at the end of an `item` while the pointer is over it; at the end of the heading of a `section` and of a rail section, always. |
| `.trailing(words: impl ToString)` | At the end of an `item`: a count. |
| `.closed()` | The lines of an `item` are folded until the user opens it. |
| `.menu(entries: impl IntoIterator<Item = Entry>)` | Its menu on a right click. |
| `.with(parts: impl Children)` | Parts of this view that stand with them and before them. |
| `.titled(title: impl Into<String>)` | What the user calls it as one of several parts (`added`): on its tab, over it, on the line it folds behind. |
| `.arrange(an Arrange, or a method that gets Parts)` | How those who stand here stand to each other: a way of `Arrange`, or a method of the struct whose view this is (module doc). |
| `.tab(value: &impl Bind<String>)` | Whose tab stands open with `Arrange::Tabs`, by `Part::id`: `.tab(&self.tab)`, a `State<String>`. |
| `.titled()` | With the title of each over it. |
| `.on_change(a handler that gets the value)` | What a change does: the handler gets the new value. |
| `.on_remove(a handler that gets String)` | What the `×` of a word does in `tokens`: the handler gets the word. |
| `.placeholder(words: impl Into<String>)` | What stands in it while it is empty. |
| `.on_leave(a handler)` | What the user typed was taken back, or what it stands in closed. |
| `.on_submit(a handler that gets String)` | What Enter does: the handler gets the text. |
| `.suggests(words: impl IntoIterator<Item = impl Into<String>>)` | Offered while the user types. |
| `.lines(count: u16)` | A text area of this many lines. |
| `.focused()` | The field takes the keyboard when it appears; the one of `tokens` also when its view begins to say so. |
| `.on_pick(a handler that gets Picked)` | What switching a row does. |
| `.on_create(offer: impl Fn(&str) -> String, a handler that gets String)` | What typing a name no row has does, and what the offer is called: `\|name\| t!("create", name)`. |
| `.create_hint(words: impl Into<String>)` | What the pointer reads over the offer of `View::on_create`. |
| `.on_set(a handler that gets Set)` | What `−` and `+` of a row do, and a choice in one. |
| `.at_most(rows: u32)` | No more rows than these stand there at once; the user reaches the others by typing. |
| `.picks_one()` | One pick is all: it closes the sheet the picker stands in. |
| `.step(size: f32)` | Parts land on multiples of it. |
| `.picked(key: impl Into<String>)` | The part that has its handles, by its key. |
| `.overlapping()` | A part may be dropped on another one. |
| `.on_pick(a handler that gets Picked)` | What a click on a part does: show it as the picked one. |
| `.shown()` | The letters of a `secret_field` show: for the half of a key that is no secret, as an access key's id. |
| `.signs(less: impl Into<String>, more: impl Into<String>)` | What the minus and the plus do, for a screen reader: `.signs("Slower", "Faster")`. |
| `.step(size: f64)` | How far an arrow or a key goes. |
| `.unit(unit: impl Into<String>)` | What stands behind the number: `s`, `%`. |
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
| `.detail(words: impl Into<String>)` | Quieter words at the end of a `meter`: `3 of 12`. |
| `.disabled(because: impl Into<String>)` | Cannot be used, and says why. |
| `.disabled_if(is_so: bool, because: impl Into<String>)` | The same while `is_so`: `.disabled_if(self.is_busy.get(), t!("busy"))`. |
| `.hint(hint: impl Into<String>)` | Its tooltip; what a screen reader says of an icon or a picture. |
| `.named(name: impl Into<String>)` | What a screen reader says in place of its words: `All tags` on a button `All`. |
| `.icon(icon: Icon)` | The icon of a button, a chip, a menu, an item or a field. |
| `.primary()` | The one button that matters here. |
| `.quiet()` | A button without a surface until the pointer is over it. |
| `.danger()` | A button that takes something away for good. |
| `.busy(is_busy: bool)` | It is at work: a button turns, and `.when(Busy, ..)` holds. |
| `.read_only()` | It can be read, marked and copied, and not changed. |
| `.comes_into_view(now: bool)` | What scrolls around it goes to where it is seen, once, when this begins to be true. |
| `.hue(place: u32)` | The place of a `tick` among its kind: the app gives neighbours different colours. |
| `.by_itself(reason: impl Into<String>)` | Why a `tick` is on without the user, `Auto`: it cannot be switched then. |
| `.shortcut(key: impl Into<String>)` | Its key, `Ctrl+Z`: it does what a click does, in `app.player_details`. |
| `.listed_as(does: impl Into<String>)` | What its key does, as the player's list of keys says it: `Add to collection`. |
| `.alone(is_alone: bool)` | Stands alone in its place for as long as this says so: the root of a view in which the user opened a list to find something in. |
| `.in_one_line()` | Clips in one line that scrolls sideways. |
| `.area(key: impl ToString, make: impl FnOnce(Area) -> Area)` | A place in a `drawing` that can do what a view can: it has a look with states, is clicked and dragged, and has a name. |
| `.draws(drawing: Drawing)` | More shapes, over what a `drawing` has so far. |
| `.spread_out()` | The points of a `drawing` are spread over the whole room it is given, across and down each by itself, while lines, letters and icons keep their size: a chart as wide as its card. |
| `.split_down()` | The parts of a `split` stand below each other. |
| `.at_least(first: f32, second: f32)` | The least either part of a `split` has, in points. |
| `.head(head: impl IntoView)` | Stays at the top of a `list` while the rows pass below it: the names of its columns. |
| `.on_remove(a handler)` | What the `×` does that stands on a `chip` then. |

## How a view, an area and a `when(..)` look

`Painted`: What changes how something is painted and nothing around it.

| | |
|---|---|
| `.fill(ground: impl Into<Fills>)` | Its ground: `.fill(Tone::Accent)`, `.fill(Color::Surface)`, `.fill(asset("splash.png"))`, `.fill(Fill::along(90.0, [(0.0, top), (1.0, foot)]))`. |
| `.no_fill()` | No ground, for what has one by itself: a button, a card. |
| `.ink(color: impl Into<Color>)` | The colour of its words and icons, and of all in it that say none of their own. |
| `.muted()` | One step back, for words that matter less, in a `when`. |
| `.edge(width: impl Into<Sides>, color: impl Into<Color>)` | The line around it, inside its room: `.edge(1.0, Color::Line)`, or on one side, `.edge(Sides::bottom(1.0), Color::Line)`. |
| `.corners(corners: impl Into<Corners>)` | How round it is: `.corners(8.0)`, `.corners(Corners::Card)`. |
| `.raised()` | It stands a little over what is under it. |
| `.floating()` | It floats far over what is under it. |
| `.flat()` | It lies flat, for what stands higher by itself. |
| `.opacity(amount: impl Into<Amount>)` | From 0, gone, to 1. |
| `.turn(degrees: impl Into<Amount>)` | In degrees, the way a clock runs. |
| `.scale(amount: impl Into<Amount>)` | 1 is its own size. |
| `.shift(right: impl Into<Amount>, down: impl Into<Amount>)` | So many points to the right and down from where it stands. |
| `.at(across: impl Into<Amount>, down: impl Into<Amount>)` | Where it stands in its `stack`, across and down: 0 at the start, 1 at the end, `.at(0.5, 0.5)` in the middle. |
| `.by(across: f32, down: f32)` | Which point of itself stands at `Painted::at`, in shares of itself: words that begin at a third of a time line, `.at(0.33, 0.5).by(0.0, 0.5)`, a mark whose middle is on the place of a value, `.at(x.over(0.0, 1.0), 0.0).by(0.5, 0.0)`. |
| `.cuts()` | What stands over its edges is cut, along straight lines: in a round corner a picture or a surface of a drawing says its own `round`. |
| `.part(left: impl Into<Amount>, top: impl Into<Amount>, right: impl Into<Amount>, foot: impl Into<Amount>)` | Only this part of it is seen, in shares of it: from the left and the top to the right and the foot. |
| `.hidden()` | Not seen and not to be clicked, and its place stays. |
| `.shown()` | Seen again, in a `when`. |
| `.cursor(cursor: Cursor)` | The pointer over it. |

## The room of a view, and of a `when(..)` that is not of the hand

`Roomed`: What changes where something stands and how much room it takes.

| | |
|---|---|
| `.gap(distance: impl Into<Dist>)` | Between its children: `.gap(Space::Small)`, `.gap(6.0)`. |
| `.gaps(across: impl Into<Dist>, down: impl Into<Dist>)` | Between its children beside each other, and below each other. |
| `.pad(pads: impl Into<Pads>)` | Around its children: `.pad(Space::Large)`, `.pad(Pads::of(12.0, 6.0))`. |
| `.width(width: impl Into<Length>)` | `.width(240.0)`, or a share of the room it is given: `.width(share(0.5))`. |
| `.height(height: impl Into<Length>)` | As `Roomed::width`. |
| `.max_width(points: f32)` | No wider than this, in points. |
| `.max_height(points: f32)` | No higher than this, in points. |
| `.min_width(points: f32)` | At least so wide, in points. |
| `.min_height(points: f32)` | At least so high, in points. |
| `.ratio(ratio: f32)` | Its width by its height: `.ratio(16.0 / 9.0)`. |
| `.grow_by(shares: f32)` | Takes so many shares of the space left over; 0 takes none. |
| `.across()` | Its children run across: a column that is a row where it is wide. |
| `.down()` | Its children run down: a row that is a column where it is narrow. |
| `.spread(spread: Spread)` | Where its children stand in the direction they run in: `.spread(Spread::Between)`. |
| `.align(align: Align)` | Where its children stand across the direction they run in: `.align(Align::Center)`. |
| `.stands(align: Align)` | Where it stands itself across the direction it runs in, whatever its parent says. |
| `.columns(columns: impl IntoIterator<Item = Column>)` | The columns of a `grid` or a `table`: `.columns([Column::Points(40.0), Column::Share(1.0), Column::Fit])`. |
| `.cells_from(least_width: f32)` | A `grid` with as many equal columns as have at least this width. |
| `.span(columns: u16)` | Takes so many columns of the grid it is in. |
| `.sticks()` | Stays at the top of what scrolls while its part passes. |
| `.goes_first(rank: u16)` | In a row without room for all, those with the highest number go first, whole. |
| `.scrolls(way: Scrolls)` | How a `scroll` scrolls: `.scrolls(Scrolls::across())`, or `.scrolls(Scrolls::down().following())` for a chat. |
| `.gone()` | Not there: no place, no gap. |
| `.there()` | There again, in a `when`. |
| `.letters(letters: impl Into<Letters>)` | How its words are set: `.letters(32.0)` for their size alone, `.letters(Letters::default().weight(800).spacing(-0.02))` for the rest. |
| `.strong()` | Bolder, in a `when`: `.when(Selected, \|look\| look.strong())`. |

## States, motion, hands, drag and drop, of a view and an area

`Alive`: A view, or an `Area` of a drawing.

| | |
|---|---|
| `.when(on: C, change: impl FnOnce(C::Changes) -> C::Changes)` | Changes the look for as long as something holds. |
| `.styled(look: impl FnOnce(Style) -> Style)` | A look with a name, `fn tile(look: Style) -> Style`: `.styled(tile)`. |
| `.eases(ease: impl Into<Ease>)` | Runs to another look instead of jumping there, in so many milliseconds: `.eases(120)`, `.eases(Ease::spring(240))`. |
| `.appears(ease: impl Into<Ease>, from: impl FnOnce(Paints) -> Paints)` | Comes from this look when it was not there before: `.appears(160, \|look\| look.opacity(0.0).shift(0.0, 6.0))`. |
| `.appears_after(ms: u16, ease: impl Into<Ease>, from: impl FnOnce(Paints) -> Paints)` | `Alive::appears`, so many milliseconds later: `.appears_after(30 * at, ..)` for one row after the other. |
| `.group(name: impl ToString)` | Gives it a name for what stands in it, `.when(within("card", Hover), ..)`, and for a `pointer` over it. |
| `.on(trigger: G, a handler that gets what the trigger brings)` | What a hand does, and what happens then: a method, something in the app, or both. |
| `.drags(item: impl ToString)` | Lets it be dragged. |
| `.drags_with(picked: impl IntoIterator<Item = impl ToString>)` | All that is picked goes together when one of them is dragged: `.drags(own.id)` with `.drags_with(&self.picked.get())`. |
| `.drags_as(what: impl IntoView)` | What is under the pointer while it is dragged, for one that is too large to look past: `.drags_as(chip(&own.name))`. |
| `.takes_items(says: impl Into<String>, a handler that gets Carried)` | Takes what other views of this add-on carry (`Alive::drags`). |
| `.takes_beside(says: impl Into<String>)` | Items can go before and after it too, for what the user puts in order: `Move here`. |
| `.takes_order(says: impl Into<String>, a handler that gets Carried)` | Items go before and after it alone, not on it: `.takes_order("Move here", Self::put)`. |
| `.refuses(items: impl IntoIterator<Item = impl ToString>, because: impl Into<String>)` | The items that cannot be dropped here, and why: `.refuses(["harbor"], "Sunday is full")`. |
| `.refuses_on(items: impl IntoIterator<Item = impl ToString>, because: impl Into<String>)` | Those that cannot be dropped on it and can go before and after it (`Alive::refuses`). |
| `.refuses_beside(items: impl IntoIterator<Item = impl ToString>, because: impl Into<String>)` | Those that cannot go before or after it and can be dropped on it (`Alive::refuses`). |
| `.takes_clips(says: impl Fn(usize) -> String, a handler that gets Vec<ClipId>)` | Takes clips that are dropped on it; `says` stands under the pointer, for so many clips: `\|count\| t!("add_to", count, name)`. |
| `.takes_moved_clips(says: impl Fn(usize) -> String, a handler that gets Moved)` | Takes clips the user moves here with Shift, out of what the wall shows (`View::shows`): `Move 3 clips to Aces`. |
| `.on_double_click(a handler)` | What a double click does; a click happens before it. |
| `.tip(what: impl IntoView)` | More about it, while the pointer rests on it or the keyboard is on it. |
| `.opens(flag: &Flag, what: impl IntoView)` | Opens over it while the flag is on: `.opens(&more, menu)`. |
| `.opens_at(side: Side, flag: &Flag, what: impl IntoView)` | `Alive::opens` at another side. |
| `.invalid(because: impl Into<String>)` | Its value will not do, and why. |

## Words with a look of their own in a line: `text((piece("Ace").strong(), " on Mirage"))`

`Piece`: A few words with a look of their own.

| | |
|---|---|
| `.ink(color: impl Into<Color>)` |  |
| `.strong()` | Bolder. |
| `.letters(letters: Letters)` |  |
| `.fill(fill: impl Into<Color>)` | Marked, as a place that was found. |
| `.underlined()` | Underlined. |
| `.struck()` | Struck through. |
| `.icon(icon: Icon)` | An icon before the words, as high as they are. |
| `.hint(words: impl Into<String>)` |  |
| `.on_click(a handler)` | A link in the words. |
| `.decimals(digits: u8)` | With so many digits behind the point, for a number or a time that is read in the app (`Read::says`). |
| `.in_minutes()` | Seconds as `1:05`, and as `1:02:05` once there are hours; with `.decimals(2)` as `1:05.40`, or as `1:05,40` where the user's language writes it so. |
| `.one_of(words: impl IntoIterator<Item = impl Into<String>>)` | The one of these at the number's place, the first at 0: the names of a chart's points. |

## What stands between things and around them: `.gap(..)`, `.pad(..)`

`Pads`: The space inside each of the four sides.

| | |
|---|---|
| `top: Dist` |  |
| `right: Dist` |  |
| `bottom: Dist` |  |
| `left: Dist` |  |
| `Pads::each([top, right, bottom, left]: [D; 4])` | At the top, the right, the foot and the left. |
| `Pads::top(distance: impl Into<Dist>)` | Only above. |
| `Pads::bottom(distance: impl Into<Dist>)` | Only at its foot. |
| `Pads::left(distance: impl Into<Dist>)` | Only at its left. |
| `Pads::right(distance: impl Into<Dist>)` | Only at its right. |
| `Pads::of(across: impl Into<Dist>, down: impl Into<Dist>)` | `across` at the left and the right, `down` at the top and the foot. |

## How round something is: `.corners(..)`

`Corners`: How round the corners are.

| | |
|---|---|
| `Corners::Tile` | The theme's, for something as large as a tile, a button or a card. |
| `Corners::Control` |  |
| `Corners::Card` |  |
| `Corners::Round` | As round as it can be. |
| `Corners::Points([f32; 4])` | In points: top left, top right, bottom right, bottom left. |

## A ground that is no plain colour: `.fill(..)`

`Fill`: What a surface is filled with.

| | |
|---|---|
| `Fill::Color(Color)` |  |
| `Fill::Along { angle: f32, stops: Vec<Stop> }` | From one side to the other. |
| `Fill::Around { at: [f32; 2], reach: f32, stops: Vec<Stop> }` | From a point outwards; `at` in shares of the surface, `reach` in shares of its larger side. |
| `Fill::Follows { at: Amount, stops: Vec<Stop> }` | One colour, that of these at which a value stands now; between two of them it is mixed. |
| `Fill::Turning { at: [f32; 2], stops: Vec<Stop> }` | The way a clock runs around a point, from the top: a colour wheel, a ring that fades. |
| `Fill::Picture { picture: Picture, fit: Fit, focus: Option<[f32; 2]> }` |  |
| `Fill::along(angle: f32, stops: impl IntoIterator<Item = C>)` | From one side to the other: 0 degrees to the right, 90 down. |
| `Fill::around(at: [f32; 2], reach: f32, stops: impl IntoIterator<Item = C>)` | From a point outwards: `at` in shares of the surface, `reach` in shares of its larger side. |
| `Fill::turning(at: [f32; 2], stops: impl IntoIterator<Item = C>)` | The way a clock runs around a point, from the top. |
| `Fill::picture(picture: Picture, focus: [f32; 2])` | A picture whose point `focus`, in shares of it, stays in view when it is cut. |

## How words are set: `.letters(..)`

`Letters`: How words are set, beyond what `text`, `small` or `title` makes of them. What is not said is as there.

| | |
|---|---|
| `size: Option<f32>` | In points. |
| `weight: Option<u16>` | 400 is plain, 700 bold. |
| `spacing: Option<f32>` | Between two letters, in shares of their size: `-0.02` for a large head. |
| `is_slanted: Option<bool>` |  |
| `face: Option<Face>` |  |
| `most_lines: Option<u16>` | No more lines than these; the last one ends in an ellipsis. |
| `stands: Option<Align>` | Where a line stands in its room. |
| `can_be_marked: Option<bool>` | The user can mark and copy them. |
| `.lay(later: Self)` | Lays `later` over it: what that says counts, the rest stays. |
| `.size(points: f32)` | So large, in points. |
| `.weight(weight: u16)` | 400 is plain, 700 bold. |
| `.spacing(spacing: f32)` | Between two letters, in shares of their size. |
| `.slanted()` |  |
| `.face(face: Face)` |  |
| `.most_lines(count: u16)` | The last of so many lines ends in an ellipsis. |
| `.stands(align: Align)` | Where a line stands in its room. |
| `.markable()` | The user can mark and copy them. |

## The letters themselves

`Face`: The letters of a `Shape::Word`, by how they look. A PC without such letters draws the app's own.

| | |
|---|---|
| `Face::App` |  |
| `Face::Narrow` | Narrow and technical, as on a sign or a gauge. |
| `Face::Plain` | The plain letters of Windows itself. |

## Which way a `scroll` goes: `.scrolls(..)`

`Scrolls`: How something scrolls.

| | |
|---|---|
| `way: Axis` |  |
| `snaps: bool` | It comes to rest where a child of what it scrolls begins. |
| `follows_end: bool` | It stays at its end when something is added there, for as long as the user is at the end. |
| `Scrolls::across()` | Its children stand beside each other and go sideways. |
| `Scrolls::down()` | Its children stand below each other, as without a word. |
| `.snapping()` | It comes to rest where a child of it begins. |
| `.following()` | It stays at its end when something is added there, for as long as the user is at the end: a chat, a log. |

## A drawing: `drawing(..)`

`Drawing`: Shapes in the order they are drawn, with the size they were made for; the app scales them to the space they get.

| | |
|---|---|
| `size: [f32; 2]` |  |
| `is_spread: bool` | Its points are spread over the whole room, across and down each by itself, while lines, letters, icons and round corners keep their size: a chart that is as wide as its card. |
| `shapes: Vec<Shape>` |  |
| `Drawing::new(width: f32, height: f32)` | An empty one of this size; the points of its shapes begin at its top left. |
| `.each_part(look: &mut impl FnMut(&'a Part))` | Every `Part` in it, the ones in others and in cuts too. |
| `.shape(shape: Shape)` | Any `Shape`, for what has no method here. |
| `.line(points: Vec<[f32; 2]>, width: f32, color: impl Into<Color>)` | A line through these points. |
| `.rect(at: [f32; 2], size: [f32; 2], round: f32, fill: impl Into<Color>)` | A filled rectangle: its top left, its size, how round its corners are. |
| `.circle(at: [f32; 2], radius: f32, fill: impl Into<Color>)` | A filled circle around `at`. |
| `.shade(at: [f32; 2], size: [f32; 2], round: f32, strength: f32)` | Goes dark towards its foot, to `strength` from 0 to 1, so that words stand out on a picture. |
| `.text(at: [f32; 2], text: impl Into<String>, size: f32, color: impl Into<Color>)` | Words whose top left is `at`. |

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
| `Color::Pair([u8; 4], [u8; 4])` | One in a dark theme and one in a light: red, green, blue, alpha. |
| `Color::Of(Hue, u8)` | A colour of the theme, as strong as this of 255. |
| `Color::INK` |  |
| `Color::EDGE` |  |
| `Color::GROUND` |  |
| `Color::CONTROL` |  |
| `Color::FIELD` |  |
| `Color::HOVER` |  |
| `Color::PRESSED` |  |
| `Color::ON_ACCENT` |  |
| `Color::SCRIM` |  |
| `Color::ON_PICTURE` |  |
| `.faded(strength: f32)` | The same, this strong: 0 is gone, 1 as it is. |

## A shape in it: `.shape(..)`

`Shape`: One shape. Points are logical points from the drawing's top left.

| | |
|---|---|
| `Shape::Line { points: Vec<[f32; 2]>, width: f32, color: Color }` | A line through points. |
| `Shape::Trail { points: Vec<[f32; 2]>, width: f32, color: Color, from: f32, to: f32 }` | A line whose strength runs from its first point to its last, for a trail that fades. |
| `Shape::Polygon { points: Vec<[f32; 2]>, fill: Color }` | A filled area whose corners are the points. |
| `Shape::Rect { at: [f32; 2], size: [f32; 2], round: f32, fill: Option<Color>, line: Option<Stroke> }` | A rectangle, filled, with a line around it, or both. |
| `Shape::Circle { at: [f32; 2], radius: f32, fill: Option<Color>, line: Option<Stroke>, dashes: u8 }` | The same as a circle. |
| `Shape::Ink { points: Packed<Dot> }` | A smooth line whose width and colour change from point to point: ink, the trail of a mouse. |
| `Shape::Glow { at: [f32; 2], size: [f32; 2], round: f32, reach: f32, color: Color }` | Light around a rectangle: `color` at its edge, gone `reach` points outside it. |
| `Shape::Shade { at: [f32; 2], size: [f32; 2], round: f32, strength: f32 }` | Black that begins as nothing and is as strong as `strength` at its foot, from 0 to 1. |
| `Shape::Blur { at: [f32; 2], size: [f32; 2], round: f32 }` | What lies under the drawing there, the picture, out of focus: frosted glass. |
| `Shape::Cut { at: [f32; 2], size: [f32; 2], shapes: Vec<Shape> }` | Shapes of which only what lies in a rectangle shows: a glass filled half way. |
| `Shape::Word { center: [f32; 2], text: String, size: f32, most: f32, color: Color, face: Face, is_bold: bool, is_number: bool }` | What stands on a key or a badge: the middle of its capitals is `center`, and it is drawn smaller when it is wider than `most`. |
| `Shape::Text { at: [f32; 2], text: String, size: f32, color: Color, align: Anchor }` | Words; `align` says which point of them stands at `at`. |
| `Shape::Icon { at: [f32; 2], size: f32, icon: Icon, color: Color }` | One of the app's icons. |
| `Shape::Picture { at: [f32; 2], size: [f32; 2], picture: Picture, round: f32 }` | A picture that fills the rectangle. |
| `Shape::Part(Box<Part>)` | A shape that can do what a node can. |

## The line around a shape

`Stroke`: The line around a shape.

| | |
|---|---|
| `width: f32` |  |
| `color: Color` |  |

## A part of a drawing with a look and hands: `.area(key, |own| ..)`

`Area`: A place in a drawing with a look, states and actions of its own: `drawing(map).area("a", |area| ..)`.

| | |
|---|---|
| `.rect(at: [f32; 2], size: [f32; 2])` | Its form is a rectangle, whose corners `.corners(..)` rounds. |
| `.circle(at: [f32; 2], radius: f32)` |  |
| `.ring(at: [f32; 2], (inner, outer): (f32, f32), (from, to): (f32, f32))` | A piece of a ring around `at`, from the inner radius to the outer one and from one angle to the other, in degrees from the top the way a clock runs. |
| `.polygon(corners: impl Into<Vec<[f32; 2]>>)` | An area with these corners. |
| `.path(path: Path)` | Lines and curves: `path`. |
| `.found_within(points: f32)` | The pointer finds a line within so many points of it. |
| `.draws(drawing: Drawing)` | Shapes that belong to it: they fade, turn and move with it, and `Color::INK` in them is its ink. |
| `.area(key: impl ToString, make: impl FnOnce(Self) -> Self)` | An area in it, over what it has so far. |
| `.around(at: [f32; 2])` | The point it turns and grows around; the middle of its form without it. |
| `.trim(from: impl Into<Amount>, to: impl Into<Amount>)` | Only this part of its line, in shares of its length: `.trim(0.0, done)` for how far something is. |
| `.round_ends()` | The ends of its line are round. |
| `.dashes(line: f32, gap: f32)` | So many points of line, so many without. |
| `.on_click(a handler)` | What a click on it does. |
| `.named(name: impl Into<String>)` | What a screen reader says for it. |
| `.hint(hint: impl Into<String>)` | The words of its tooltip, and its name without one. |
| `.selected(is_selected: bool)` | One of several is picked: a screen reader says so. |
| `.disabled(because: impl Into<String>)` | Cannot be used, and says why. |
| `.disabled_if(is_so: bool, because: impl Into<String>)` | The same while `is_so`: `.disabled_if(self.is_busy.get(), t!("busy"))`. |

## A line or an outline: `path(from)`

`Path`: Lines and curves, one after the other: `path([0.0, 40.0]).line([20.0, 10.0]).close()`.

| | |
|---|---|
| `.line(to: [f32; 2])` |  |
| `.lines(points: impl IntoIterator<Item = [f32; 2]>)` | Lines through all of these. |
| `.bend(by: [f32; 2], to: [f32; 2])` | A curve that is pulled to `by` and ends at `to`. |
| `.curve(first: [f32; 2], second: [f32; 2], to: [f32; 2])` | A curve that leaves towards `first`, comes from `second` and ends at `to`. |
| `.start(at: [f32; 2])` | Goes on from here, without a line. |
| `.close()` | Back to where it began: it is an area then. |

## A key: `.on(Key::S.ctrl(), Self::save)`

`Key`: A key, while the view or something in it has the keyboard: `.on(Key::DELETE, Self::remove)`, `.on(Key::S.ctrl(), Self::save)`. The outermost view of a page hears its keys from the start, while nothing has the keyboard. A field takes the ones it types with first.

`Key::A`, `Key::B`, `Key::C`, `Key::D`, `Key::E`, `Key::F`, `Key::G`, `Key::H`, `Key::I`, `Key::J`, `Key::K`, `Key::L`, `Key::M`, `Key::N`, `Key::O`, `Key::P`, `Key::Q`, `Key::R`, `Key::S`, `Key::T`, `Key::U`, `Key::V`, `Key::W`, `Key::X`, `Key::Y`, `Key::Z`, `Key::DIGIT_0`, `Key::DIGIT_1`, `Key::DIGIT_2`, `Key::DIGIT_3`, `Key::DIGIT_4`, `Key::DIGIT_5`, `Key::DIGIT_6`, `Key::DIGIT_7`, `Key::DIGIT_8`, `Key::DIGIT_9`, `Key::F1`, `Key::F2`, `Key::F3`, `Key::F4`, `Key::F5`, `Key::F6`, `Key::F7`, `Key::F8`, `Key::F9`, `Key::F10`, `Key::F11`, `Key::F12`, `Key::ENTER`, `Key::ESCAPE`, `Key::SPACE`, `Key::TAB`, `Key::BACKSPACE`, `Key::INSERT`, `Key::DELETE`, `Key::HOME`, `Key::END`, `Key::PAGE_UP`, `Key::PAGE_DOWN`, `Key::UP`, `Key::DOWN`, `Key::LEFT`, `Key::RIGHT`, `Key::COMMA`, `Key::PERIOD`, `Key::MINUS`, `Key::PLUS`

`.ctrl()`, `.shift()` and `.alt()` ask for the keys held with it, `.alone()` for none.

## What a hand did: `.on(Drag, Self::scrub)`

`HandAt`: What a hand did: the value of its action.

| | |
|---|---|
| `at: [f32; 2]` | Where the pointer is, in points from the top left of the node, in a drawing in its units. |
| `part: [f32; 2]` | The same in shares of the node: 1 is its right, and its foot. |
| `over: String` | The key of what lies under the hand besides what it drags, the topmost one that has a key: the port a cable ends on. |
| `from: [f32; 2]` | Where it began. |
| `by: [f32; 2]` | Since the message before: how far a drag went, how many notches the wheel turned, to the right and down. |
| `path: Packed<Place>` | Every place since the message before, for a drag that asked for them. |
| `phase: Phase` |  |
| `button: Button` |  |
| `keys: Keys` |  |
| `grip: u32` | The app's number for a hand from its start to its end; zero for one that is over at once. |
| `HandAt::PLACES` |  |
| `.total() -> [f32; 2]` | How far it is from where it began. |

## A number the user turns: `range(name, value, within)`

`Ranging`: A `range` on the way to its face.

| | |
|---|---|
| `.step(size: f64)` | How far an arrow goes, and where it lands. |
| `.unit(unit: impl Into<String>)` | Said behind the number by a screen reader: `%`. |
| `.by(turn: Turn)` | How the pointer turns it: the place across is the number unless this says otherwise. |
| `.told_at_the_end()` | The add-on hears it once, when the user lets go. |
| `.face(face: impl FnOnce(&Reading) -> V) -> View<f64>` | What it looks like. |

## How the pointer turns it: `.by(..)`

`Turn`: How the pointer turns a `Range`.

| | |
|---|---|
| `Turn::Across` | The place across is the number. |
| `Turn::Up` | The place from the foot up is. |
| `Turn::Drag(f32)` | A drag up makes it more: so many points from one end to the other. |
| `Turn::Around(f32, f32)` | The direction from its middle is, between these two in degrees from the top. |
| `Turn::Cells(u16)` | It has so many cells beside each other, and the cell is the number: stars. |

## A place the user moves: `point(name, value, within)`

`Pointing`: A `point` on the way to its face.

| | |
|---|---|
| `.step(size: [f64; 2])` | How far an arrow goes, and where it lands, across and down. |
| `.told_at_the_end()` | The add-on hears it once, when the user lets go. |
| `.face(face: impl FnOnce(&Reading, &Reading) -> V) -> View<[f64; 2]>` | What it looks like; `x` and `y` are where it is while the user moves it. |

## What was dropped: `.takes_items(says, Self::put)`

`Carried`: What a view of this add-on carried (`.drags(..)`) to another one (`.takes_items(..)`).

| | |
|---|---|
| `item: String` |  |
| `others: Vec<String>` | What was picked and went with it (`.drags_with(..)`), in their order. |
| `spot: Spot` | On it, or before or after it when it says `.takes_beside(..)`. |
| `.all() -> impl Iterator<Item = &str>` | All of it: what was under the pointer, then what went with it. |

## On or off, in the app: `flag(name)`

`Flag`: See `flag`.

| | |
|---|---|
| `.starts_on()` | It is on when the view opens. |
| `.of(value: &impl Bind<bool>)` | Follows a value of the add-on, both ways. |
| `.on_change(a handler that gets bool)` | Hears when the user changed it: `fn opened(&self, is_on: bool)`. |
| `.flip() -> Does` | Makes it what it was not. |
| `.on() -> Does` |  |
| `.off() -> Does` |  |
| `.is_on() -> While<Style>` | For a `when`. |
| `.is_off() -> While<Style>` | For a `when`. |

## A number in the app: `value(name, now, within)`

`Number`: See `value`.

| | |
|---|---|
| `.eases(ease: impl Into<Ease>)` | Runs to a new value instead of jumping there. |
| `.on_change(a handler that gets f64)` | Hears when the user changed it. |
| `.set(to: f64) -> Does` |  |

## Two numbers in the app: `place(name, now, within)`

`Position`: See `place`.

| | |
|---|---|
| `.eases(ease: impl Into<Ease>)` | Runs to a new place instead of jumping there. |
| `.on_change(a handler that gets [f64; 2])` | Hears when the user moved it. |
| `.x() -> Reading` | How far across it is. |
| `.y() -> Reading` | How far down it is. |

## Time that runs in the app: `clock(name, length)`

`Clock`: See `clock`.

| | |
|---|---|
| `.repeats()` | Begins anew at its end. |
| `.runs(is_on: bool)` | Whether it runs; it stands where it is when it does not. |
| `.starts_at(share: f32)` | Where it begins, from 0 to 1. |
| `.on_end(a handler)` | Hears when it is at its end. |
| `.flip() -> Does` | It stands, or runs on. |
| `.set(to: f32) -> Does` | Goes to a share of its way. |

## A clip that plays: `player(clip)`

`Player`: What `player` gives: the parts a view lays out, a time that looks and words follow, and what a hand does with it.

| | |
|---|---|
| `.starts_at(time: Span)` | Where it stands at first. |
| `.repeats(part: impl Into<Option<Range<Span>>>)` | It plays this part again and again: `.repeats(self.start.get()..self.end.get())`. |
| `.tracks(tracks: &[Track])` | Only these tracks of its sound are heard, as `Video::tracks` keeps them. |
| `.on_reach(times: impl IntoIterator<Item = Span>, a handler that gets usize)` | Hears when playing comes to one of these times, and which one it is: `fn enter_scene(&self, index: usize)`. |
| `.on_settle(a handler that gets Span)` | Hears where the picture stands still after the user paused it, took it a picture further or let go of the timeline: `fn show_scene_at(&self, time: Span)`. |
| `.picture() -> View` | The picture alone. |
| `.strip() -> View` | The row of the clip's pictures with the playhead, which the user drags. |
| `.controls() -> View` | The app's bar: play, a picture back and on, the time, the speed and the volume. |
| `.play_button() -> View` | The round button of the controls. |
| `.width(width: impl Into<Length>) -> View` | The whole of it so wide, as `View::width`. |
| `.height(height: impl Into<Length>) -> View` | The whole of it so high, as `View::height`. |
| `.grow() -> View` | The whole of it in the space left over. |
| `.time() -> Reading` | Its time in seconds, for a look: `playhead.at(player.time().over(0.0, 1.0), 0.0)`. |
| `.time_text() -> Piece` | Its time as words: `text(player.time_text())` is `0:24`, and with `.decimals(2)` `0:24.15`. |
| `.is_playing() -> While<Style>` | For a `when`: it plays. |
| `.is_between(start: Span, end: Span) -> While<Style>` | For a `when`: it is at `start` or after it, and before `end`. |
| `.play_or_pause() -> Does` | It plays, and where it plays it stands still. |
| `.play() -> Does` | It plays on from where it stands. |
| `.pause() -> Does` | It stands still. |
| `.go_to(time: Span) -> Does` | It goes there, and plays on if it plays: `(player.go_to(scene.start), player.play())`. |
| `.step(pictures: i32) -> Does` | So many pictures further, or back: `player.step(-1)`. |
| `.speed(speed: f32) -> Does` | How fast it plays: `player.speed(0.5)`. |
| `.with_time(handler: F) -> WithTime<F>` | Hands a handler the time the user sees, on a click, a key or an entry of a menu: `button("Set start").on_click(player.with_time(Self::set_start))`, with `fn set_start(&self, time: Span)`. |

## The pointer over a group: `pointer(name)`

`Pointer`: See `pointer`.

| | |
|---|---|
| `.stops(places: impl IntoIterator<Item = f32>)` | Where it lands across, in shares: the nearest of these. |
| `.x() -> Reading` | How far across it is. |
| `.steps(count: usize)` | `Pointer::stops` at so many places with the same room between them, from one side to the other: `pointer("chart").steps(days.len())`. |
| `.names(names: impl IntoIterator<Item = impl Into<String>>) -> Piece` | The words of the stop it is at, one for each of `Pointer::stops`: `text(over.names(["Monday", "Tuesday"]))`. |
| `.y() -> Reading` | How far down it is. |
| `.picks(a handler that gets usize) -> a handler that gets HandAt` | What happens on the stop it is at, for a gesture on the view with its name: `Self::jump` gets the number of the stop. |

## What each of them can be asked, and `over.x()` too

`Read`: What can be read of a value in the app: a `Flag` is 0 or 1, a `Clock` runs from 0 to 1.

| | |
|---|---|
| `.over(from: f32, to: f32) -> Amount` | A number of a look that is `from` at the value's least and `to` at its most: `needle.turn(gain.over(-135.0, 135.0))`. |
| `.along(points: impl IntoIterator<Item = (f32, f32)>) -> Amount` | A number of a look along points, `(value, number)`, the values rising: `.opacity(clock.along([(0.0, 0.0), (0.2, 1.0), (0.8, 1.0), (1.0, 0.0)]))`. |
| `.colors(stops: impl IntoIterator<Item = (f32, C)>) -> Fill` | A colour that goes with it, `(value, colour)`, the values rising, mixed between two of them: `.fill(level.colors([(0.0, Tone::Good), (80.0, Tone::Warning), (100.0, Tone::Bad)]))`. |
| `.says(words: impl Into<String>) -> Piece` | Words that say it while it changes: `text(gain.says("{} %"))`. |
| `.at_least(from: impl Into<f64>) -> While<Style>` | For a `when`: it is at least this. |
| `.below(below: impl Into<f64>) -> While<Style>` | For a `when`: it is less than this. |
| `.between(from: impl Into<f64>, to: impl Into<f64>) -> While<Style>` | For a `when`: it is one of these or between them. |

## A part with inputs, outputs and a state: `#[component]`

`Component`: A part of a view with inputs, outputs and a state of its own: a struct with `#[component]` over it.

| | |
|---|---|
| `.view() -> View` | What it looks like now. |
| `.run().await -> Result` | Runs while it is shown, from the moment it appears: what it loads, what it waits for. |
| `.id(id: impl ToString)` | Which of several that the same line makes this is: `NoteRow::new(note).id(id)`. |

## What it tells: `on_save: Output<String>`

`Output`: What a component tells whoever uses it. `Output` alone is a sign without a value, `Output<String>` brings a text along. Whoever does not listen hears nothing: it does no harm to send.

| | |
|---|---|
| `Output::to(a handler that gets the value)` | One that `listener` hears, which runs on the struct in whose view or handler this is written. |
| `.is_heard() -> bool` | Whether anybody listens. |
| `.tells(value: A) -> Bound<Self, A>` | The handler that tells `value` to whoever listens: `.on_click(self.on_pick.tells(note.id))`. |
| `.send(value: A)` | Tells it to whoever listens. |

## A value of somebody else that it changes: `volume: Binding<f64>`

`Binding`: A value of somebody else that a component shows and changes: a `State`, a setting that is saved, a number in the app. `Volume::new(&self.volume)`, and in it `slider(&self.volume, 0.0..=1.0)`.

| | |
|---|---|
| `Binding::to(value: &impl Changeable<V>)` | One to `value`. |
| `.among(values: impl IntoIterator<Item = V>) -> Among<Self, V>` | Its place among these values, as `State::among`. |
| `.get() -> V` | The value as it is now. |
| `.read(look: impl FnOnce(&V) -> R) -> R` | Looks at the value without a copy. |
| `.set(value: V)` | Changes it where it belongs, for everybody who shows it. |
| `.update(change: impl FnOnce(&mut V))` | Changes the value as it is now, whatever other handlers did to it meanwhile. |

## What a component or the add-on remembers

`State`: A value of the add-on. A view that reads it is drawn again when it changes.

| | |
|---|---|
| `State::new(value: T)` |  |
| `.among(values: impl IntoIterator<Item = T>) -> Among<Self, T>` | Its place among these values, for `segments` and `tabs`, whose value is the place of a choice: None looks chosen while it is none of them. |
| `.get() -> T` | A copy of the value. |
| `.read(look: impl FnOnce(&T) -> R) -> R` | Looks at the value without a copy. |
| `.set(value: T)` |  |
| `.update(change: impl FnOnce(&mut T))` | Changes the value as it is now, whatever other handlers did to it meanwhile. |
| `.try_update(change: impl FnOnce(&mut T) -> Result<R, E>) -> Result<R, E>` | `State::update` with a change that can be refused: after an error the value is as it was. |
| `.take() -> T` | Takes the value out and leaves the default. |

## The same for good

`Saved`: A value of the add-on that is still there tomorrow. It is loaded when it is first read and written whenever it changes. A value that can no longer be read, because its type changed too much, is kept beside it as `<name>.unreadable`. Its name on the disk is the name of its type, so each type is saved once per add-on; a second one of the same type takes a name of its own with `Saved::named`.

| | |
|---|---|
| `Saved::named(name: impl Into<String>)` |  |
| `.among(values: impl IntoIterator<Item = T>) -> Among<Self, T>` | Its place among these values, as `State::among`. |
| `.get() -> T` |  |
| `.read(look: impl FnOnce(&T) -> R) -> R` |  |
| `.set(value: T)` |  |
| `.update(change: impl FnOnce(&mut T))` | Changes the value as it is now, whatever other handlers did to it meanwhile, and saves it. |
| `.try_update(change: impl FnOnce(&mut T) -> Result<R, E>) -> Result<R, E>` | `Saved::update` with a change that can be refused: after an error the value is as it was, here and on the disk. |

## Values by a key, for good

`SavedMap`: Many values of one type that are still there tomorrow, each by a key of its own: the details of every match, the notes of every map. One is read when it is asked for and none is held, so a thousand of them cost nothing until then. A view that read one is drawn again when it changes. Like a `Saved` its name on the disk is its type's.

| | |
|---|---|
| `SavedMap::named(name: impl Into<String>)` |  |
| `.get(key: impl AsRef<str>) -> Option<T>` |  |
| `.set(key: impl AsRef<str>, value: impl Borrow<T>)` | Keeps `value`, or a borrowed one, under `key`. |
| `.update(key: impl AsRef<str>, change: impl FnOnce(&mut T))` | Changes what stands under `key`; it begins with the default when nothing does. |
| `.remove(key: impl AsRef<str>)` |  |

## What is worked out once: `won: Memo<usize>`

`Memo`: Something that takes work to find out, for several views at once: what is in every list, over the whole library. It is worked out when it is first read and kept until one of the values it was made from changes, like a view: a `State`, a `Saved`, the clips, the settings, the language, the day. Then the views that read it are drawn again. In a `component` it is remembered as a `State` is. An input is no such value: what is worked out from one stays when whoever uses the component gives another. Say then which one it is about, `Summary::new(played).id(id)`, or take a `Binding`. A view can be kept in it too, but no `list` by itself, which would stay at its first rows: keep a component that makes the list. Of a component that is gone it keeps nothing. **Bound**: it holds one value.

| | |
|---|---|
| `.get(work: impl FnOnce() -> T) -> Rc<T>` | The value, by `work` when there is none that still holds. |

## Work that goes on: `spawn(work)`

`Task`: Work that `spawn` started. It goes on when this is dropped.

| | |
|---|---|
| `.stop()` | Ends the work where it waits; what it holds is dropped, and it says nothing. |
| `.while_shown()` | The same work, which ends by itself as soon as the dialog or the component whose handler started it is not shown any more; what a handler of the add-on itself started, with the view it was started in. |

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
| `.since(time: Time)` | From this moment on. |
| `.until(time: Time)` | Up to this moment, with those of the moment itself. |
| `.before(time: Time)` | Before this moment: what belongs to the week that begins then is left out. |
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
| `.weekday() -> Weekday` |  |
| `.week(first: Weekday)` | The first day of its week, which begins with `first`: the key of a week. |
| `.plus(days: i64)` | So many days later, or earlier for less than none. |
| `.start() -> Time` | Its midnight on the user's PC. |
| `.date() -> (i64, u8, u8)` | Year, month and day, each as people count them. |
| `.name() -> String` | `Friday, 27 December` |

## Which day of the week

`Weekday`: A day of the week.

| | |
|---|---|
| `Weekday::Monday` |  |
| `Weekday::Tuesday` |  |
| `Weekday::Wednesday` |  |
| `Weekday::Thursday` |  |
| `Weekday::Friday` |  |
| `Weekday::Saturday` |  |
| `Weekday::Sunday` |  |
| `Weekday::ALL` | From Monday to Sunday. |
| `.name() -> &'static str` | `Friday` |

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
| `step: Option<[u8; 2]>` | For a job in steps, which one `progress` is of, and of how many: `[2, 3]`. |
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
| `Mark::new(kind: impl Into<String>, at: Span)` | A moment of its own. |
| `Mark::on(moment: &Moment)` | More about a moment the clip has. |
| `.label(label: impl Into<String>)` |  |
| `.lasts(length: Span)` | How long it goes on. |
| `.icon(icon: Icon)` |  |
| `.tone(tone: Tone)` |  |
| `.detail(view: impl IntoView)` | Stands below the preview while the pointer rests on it. |

## An entry in a menu: `entry(words, method)`

`Entry`: An entry of a menu.

| | |
|---|---|
| `.group(group: Group)` | What it belongs to, so it stands with what is alike in the menu, of other add-ons too: `.group(group::SHARE)` (`group`). |
| `.alone(words: impl Into<String>)` | Its words while no other add-on is in its group (`More::alone`). |
| `.variants(entries: impl IntoIterator<Item = Entry>)` | The other ways to do what the entry does by itself, beside it: the one it runs as is `Entry::checked`. |
| `.detail(detail: impl Into<String>)` | A quiet word at its end: what it comes to, `1080p60 · 12 MB`. |
| `.note(note: impl Into<String>)` | A quiet line below the entries beside it. |
| `.icon(icon: Icon)` | One of the app's icons. |
| `.checked(is_checked: bool)` | With a check mark. |
| `.danger()` | Drawn as something that cannot be taken back. |
| `.disabled(because: impl Into<String>)` | Cannot be picked, and says why. |
| `.disabled_if(is_so: bool, because: impl Into<String>)` | The same while `is_so`: `.disabled_if(self.is_busy.get(), t!("busy"))`. |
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

## How long a change takes: `.eases(..)`

`Ease`: How long a change takes and how it runs. The user's wish for less motion makes all of it nothing.

| | |
|---|---|
| `ms: u16` | At most `Ease::LONGEST`. |
| `curve: Curve` |  |
| `Ease::LONGEST` |  |
| `Ease::spring(ms: u16)` | A little beyond its end, and back. |
| `Ease::even(ms: u16)` | As fast at each moment: what goes on and on. |

## A row to pick: `pick_action(key, words)`

`PickRow`: A row of a `Kind::Picker`.

| | |
|---|---|
| `key: String` |  |
| `label: String` |  |
| `path: String` | Quieter words before it, `For video / `: where it is. |
| `icon: Option<Icon>` |  |
| `is_on: Option<bool>` | Whether it is picked; `None` when it is for some of what this is about. |
| `is_action: bool` | It has no box: it is something to do. |
| `is_danger: bool` |  |
| `detail: String` | Quieter words at its end: `1 of 3`. |
| `hint: String` |  |
| `group: String` | Rows that follow each other with the same group stand under it as their heading; under a line when the next ones have none. |
| `count: Option<Count>` | A number that belongs to it, at its end between `−` and `+` (`On::Set`). |
| `choices: Vec<String>` | In place of a row that is picked: its label and these side by side, one of them chosen (`On::Set` with its place). |
| `chosen: u32` |  |
| `.path(path: impl Into<String>)` | Quieter words before it: where it is. |
| `.hint(hint: impl Into<String>)` | The words of its tooltip. |
| `.danger()` | Something that cannot be taken back. |
| `.count((value, least): (u32, u32), fewer: impl Into<String>, more: impl Into<String>)` | A number at its end, at least `least`, and what `−` and `+` are called. |
| `.detail(detail: impl Into<String>)` | Quieter words at its end. |
| `.group(group: impl Into<String>)` | The heading it stands under. |
| `.icon(icon: Icon)` |  |

## A part of a board: `board_part((key, words), at, size, drawing)`

`BoardPart`: A part of a `Kind::Board`, in the board's units.

| | |
|---|---|
| `key: String` |  |
| `label: String` | What a screen reader calls it. |
| `at: [f32; 2]` | Its top left corner. |
| `size: [f32; 2]` |  |
| `least: [f32; 2]` | The smallest it can be made. |
| `sizing: Sizing` |  |
| `drawing: Drawing` | What it looks like, fitted into its size. |
| `BoardPart::MOST` | The most parts of a board. |

## What the wall shows: with `area::LIBRARY`

`OnWall`: What the wall shows: how the user narrowed it, how many clips that leaves, and the clips by their places, the newest first. A place stays that of its clip as long as the add-on sees this wall, also when a clip is deleted meanwhile. Only the clips that are asked for are read, so a list of thousands costs what is in view:

| | |
|---|---|
| `filter: WallFilter` |  |
| `count: usize` | How many clips it shows. |
| `all: usize` | How many there are without the filter and the search. |
| `.clip(at: usize) -> Option<Rc<Clip>>` | The clip at a place of the wall; nothing past its end, and none where it is gone meanwhile. |
| `.clips(places: Range<usize>) -> Vec<Clip>` | The clips of these places, `0..wall.count` for all of them, without those that are gone meanwhile. |

## What belongs together on the wall: `.group(..)`

`Group`: A name for what belongs together (module doc).

| | |
|---|---|
| `Group::own(key: &str, word: impl Into<String>)` | One of this add-on alone: no other means it by the same key. |
| `Group::named(key: &str, word: impl Into<String>)` | One of everybody who says the same key. |
| `.sub(key: &str, word: impl Into<String>)` | One below it, of everybody who says the same: `group::UPLOADS.sub("backups", "Backups")`. |
| `.icon(icon: Icon)` | Its icon, where a place shows one. |
| `.of(entries: impl IntoIterator<Item = Entry>) -> Entry` | Entries that stand in it, for a menu that is made anew each time (module doc). |

## A run of a game: `app::running_games()`

`GameRun`: A run of a game, from its start to its end.

| | |
|---|---|
| `id: RunId` | This run and no other; the same game started again has another one. |
| `game: String` |  |
| `game_name: String` |  |
| `started: Time` |  |
| `ended: Time` | Zero while it runs. |

## Colours of your own: `app.theme(..)`

`Theme`: A look: colours by role as `#rrggbb`, for dark and for light. `frame`, `text_primary` and `accent` are enough: the other surfaces, words and lines follow them, and a colour that would not read is moved until it does. A half that names nothing is ours.

| | |
|---|---|
| `name: String` | What the user picks it by; the add-on's name when empty. |
| `dark: std::collections::BTreeMap<String, String>` |  |
| `light: std::collections::BTreeMap<String, String>` |  |
| `radius: Option<u8>` | The corner of a card in points; the others follow it. |
| `Theme::dark(colors: [(&str, &str); N])` | A look for the dark half; the light one stays Backspin's. |
| `Theme::both(dark: [(&str, &str); N], light: [(&str, &str); M])` | A look for both halves. |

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
| `.progress(shown: impl Into<Progress>)` | Shows how far it is: in a `&job`, in a view by its `&State<f32>`, or in both, `(&job, &self.part)`. |
| `.any_status()` | Takes an answer of 400 and above too, instead of ending with an error: for a word of your own to a key that is wrong (`401`) or a file that is too large (`413`), by `Reply::status`. |

## Its answer

`Reply`: What a server answered.

| | |
|---|---|
| `.status() -> u16` |  |
| `.header(name: &str) -> Option<&str>` |  |
| `.bytes() -> &[u8]` |  |
| `.text() -> String` |  |
| `.json() -> Result<T>` | The JSON of the answer as a type. |

## A password or a key: a field of the settings

`Secret`: A secret: a password, a key, an address with a key in it. Windows keeps it; the add-on uses it in a request without ever seeing it (`http::post(&prefs.webhook)`).

| | |
|---|---|
| `Secret::named(name: impl Into<String>)` | The secret of this name. |
| `.is_set() -> bool` | Whether the user has given it. |
| `.ask_if_missing().await -> Result` | Asks the user to enter it when it is not set, and goes on once it is; when they close the dialog, the handler ends there. |
| `.forget()` | Forgets it, as when a server no longer knows it: `Secret::ask_if_missing` then asks anew. |
| `.name() -> String` | The name it is kept under, for a place that takes one: `storage::S3::key`. |
| `.sign_in(service: SignIn).await -> Result` | Has the user sign in to a service in the browser. |
| `.lead_on(page: Option<String>)` | Where the browser goes that waits at the end of a sign-in with `SignIn::leads_on`: a page of the service, or none to say that the user can go back to Backspin. |
| `.open_again()` | Opens the page of a sign-in that still waits for the browser once more. |
| `.sign_out().await -> Result` | Ends a sign-in, at the service and here. |

## Work the user sees and can stop: `jobs::start(title)`

`Job`: A job; it goes on until it is dropped.

| | |
|---|---|
| `.part(part: f32)` | How far it is, 0 to 1. |
| `.text(text: &str)` | What it does right now. |

## A new video: `media::compose(title)`

`Video`: A video on its way (`compose`).

| | |
|---|---|
| `.game(game: &str)` |  |
| `.part(clip: ClipId, from: Span, to: Span)` | A stretch of a clip; what lies before its start or behind its end is left out. |
| `.clip(clip: &Clip)` | A whole clip. |
| `.cover(picture: Picture, length: Span)` | A picture before the first part, which is also what the library shows. |
| `.tracks(tracks: &[Track])` | Only these tracks of the sound; none of them is a video without sound. |
| `.fade_out(length: Span)` | Goes dark at the end. |
| `.progress(shown: impl Into<Progress>)` | Shows how far it is: in a `&job`, in a view by its `&State<f32>`, or in both, `(&job, &self.part)`. |
| `.make().await -> Result<ClipId>` | Makes it; the new clip's id. |

## A clip for elsewhere: `media::portable(&clip)`

`Portable`: A copy of a clip on its way (`portable`): `.await` makes the file.

| | |
|---|---|
| `.max_height(lines: u32)` | The most lines of its picture. |
| `.at_most(bytes: u64)` | The most bytes it takes; the picture gets as good as fits. |
| `.progress(shown: impl Into<Progress>)` | Shows how far it is: in a `&job`, in a view by its `&State<f32>`, or in both, `(&job, &self.part)`. |

## The sound of a clip: `media::sound(&clip, track)`

`Sound`: The sound of a clip to work on (`sound`).

| | |
|---|---|
| `.blocks_of(samples: usize)` | How many samples the function gets at once, 48 kHz mono; the last block is filled up with silence. |
| `.comes_late(samples: usize)` | By how many samples the function answers late; the copy is shifted back by them. |
| `.progress(shown: impl Into<Progress>)` | Shows how far it is: in a `&job`, in a view by its `&State<f32>`, or in both, `(&job, &self.part)`. |
| `.is_silent().await -> Result<bool>` | Whether nothing is heard in it, as when the microphone was off. |
| `.through(change: F) -> Changed<F>` | The function that changes each block in place. |

## A file another device can fetch: `files::offer(file, title)`

`Offered`: A file on offer in the home network, until it is dropped.

| | |
|---|---|
| `.url() -> &str` | Its address for the other device. |
| `.fetched().await -> Result` | Waits until somebody fetched it. |

## An error, and `.context("Could not read the match")` on a result or an option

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
| `.context(text: impl Into<String>) -> Result<T>` |  |

## Why something failed

`FaultKind`: Why an operation did not work, for code that goes on another way then.

| | |
|---|---|
| `FaultKind::NotAllowed` | The add-on has no permission for it. |
| `FaultKind::Missing` | The thing asked for does not exist: the clip, the file, the other add-on. |
| `FaultKind::NotSetUp` | What only the user can give is not there: a key nobody entered, an account that is signed out. |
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

## A test: `TestApp::<MyAddon>::new()`

`TestApp`: The add-on `T` in an app made for the test.

| | |
|---|---|
| `TestApp::new()` |  |
| `TestApp::named(id: &str)` | With the id the add-on has when it is installed, which stands before its facts. |
| `TestApp::before(prepare: impl FnOnce(&mut Self))` | An app in which something was there before the add-on ran for the first time. |
| `.started_again()` | The same app tomorrow: the add-on starts anew with what it saved, the library and the settings stay. |
| `.neighbour(id: &str) -> TestApp<U>` | Another add-on in the same app: it has the same clips, the same game runs and it is as late. |
| `.meet(other: &mut TestApp<U>)` | Hands over what the two add-ons told and asked each other since the last time, until both are quiet: events the other listens to, calls of what it provides, what it gives to a point this one reads, clips it changed. |
| `.speaks(language: &str)` | The user reads another language from now on: `app.speaks("de")`. |
| `.setup() -> Setup` | What `setup` says. |
| `TestApp::component(mut component: impl Component) -> Shown<'static, Nobody>` | Opens one component alone, in an app of its own. |
| `.replaced(name: N, about: impl AboutArea<N::About>) -> Shown<'_, T>` | Looks at what the add-on shows instead of an area (`app.replace(..)`), about a clip where it is an area of the player. |
| `.wrapped(name: N, about: impl AboutArea<N::About>) -> Shown<'_, T>` | Looks at what the add-on puts around an area (`app.wrap(..)`). |
| `.beside(name: N, about: impl AboutArea<N::About>) -> Shown<'_, T>` | Looks at what the add-on puts beside what is in an area (`app.beside(..)`). |
| `.has_guests(place: impl AreaName, guests: impl IntoIterator<Item = Guest>)` | Other add-ons have something in a region this one opens, or in an area it shows its own way (`guest`); those that were there before go. |
| `.has_beside(name: N, about: impl AboutArea<N::About>) -> bool` | Whether what the add-on puts beside what is in an area is there at all (`when`). |
| `.gives(about: &P::About) -> P::Value` | What the add-on gives to a point of another one (`app.gives::<MatchMarks>(..)`), about what that says it is about. |
| `.has_gifts(about: &P::About, gifts: impl IntoIterator<Item = (&'static str, Option<P::Value>)>)` | Other add-ons give to a point this one reads, each by its name; `None` is still on its way. |
| `.event(event: &impl Event)` |  |
| `.other(work: impl Future<Output = Result<R>> + 'static) -> Result<R>` | What another add-on does with this one, over an interface it provides. |
| `.game_closes(game: &str)` | A game closes while its last clips are still being written: it runs no more, and that it ended is told at `TestApp::game_ends`. |
| `.game_ends(game: &str)` | The end of a game is told: of the run that closed before (`TestApp::game_closes`), else of the one that runs, which closes with this. |
| `.addon(use_it: impl FnOnce(&T) -> R) -> R` | Does something with the add-on itself that no place leads to, or looks at what it holds: `app.addon(\|counter\| counter.count.get())`. |
| `.game_starts(game: &str)` |  |
| `.pick(title: &str, clips: impl IntoIterator<Item = ClipId>)` | Picks an entry of a clip's menu, a command, a tool, by its title or its words for standing alone. |
| `.pick_entry(label: &str, clips: impl IntoIterator<Item = ClipId>)` | Picks an entry from a menu the add-on makes for these clips (`clip_entries`). |
| `.entries(clips: impl IntoIterator<Item = ClipId>) -> Vec<String>` | The words of the menu the add-on makes for these clips; a group (`Group::of`) says those of its entries. |
| `.pick_in_group(game: &str, key: &str, label: &str)` | Picks an entry from the menu of a group on the wall. |
| `.use_tool(title: &str, filter: WallFilter, clips: impl IntoIterator<Item = ClipId>)` | Uses a button above the wall while it shows these clips, narrowed so. |
| `.has_addon(addon: &str, version: &str)` | Another add-on works in the app from now on, in this version. |
| `.loses_addon(addon: &str)` | The other add-on is off or uninstalled from now on. |
| `.clip(mut clip: Clip) -> ClipId` | Puts a clip into the library. |
| `.saves_clip(mut clip: Clip) -> ClipId` | The recorder saves a clip: it carries what the game says now, and the add-on hears of it. |
| `.described(described: Described)` | The words of the clips' moments and sessions (`clips::described`); a kind that is not among them reads as its moments do. |
| `.edit(id: ClipId, change: impl Fn(&mut Clip))` | Something else changes a clip: the user, the app, another add-on. |
| `.clip_now(id: ClipId) -> Clip` | The clip as it is now. |
| `.fact(clip: ClipId, by: &str, fact: &F)` | Puts something an add-on knows on a clip. |
| `.now(now: Time)` | Sets the clock. |
| `.passes(span: Span)` | Lets time pass: `app.passes(mins(5))`. |
| `.ahead_of_utc(minutes: i32)` | How far this PC's clock is ahead of UTC, in minutes. |
| `.library() -> Vec<Clip>` | Every clip there is, the newest first. |
| `.saved(name: &str) -> Option<V>` | What the add-on saved under a name, a `Saved` under that of its type. |
| `.saved_before(name: &str, value: &impl Serialize)` | Something was saved under a name by an earlier version. |
| `.settings(settings: &S)` |  |
| `.settings_for(game: &str, settings: &S)` | What the user set for one game alone, beside `settings` for all of them. |
| `.secret(name: &str, value: &str)` | The user has entered this secret: `app.secret("webhook", "https://discord.com/api/x")`. |
| `.answer_http(status: u16, body: impl Into<Vec<u8>>)` | The next request is answered with this. |
| `.file(root: &str, path: &str, content: impl Into<Vec<u8>>)` | A file in a folder the add-on may read. |
| `.input(clip: ClipId, about: input::About, whole: Input)` | What was recorded of the mouse and the keys in a clip, from its first to its last millisecond. |
| `.sound(clip: ClipId, track: Track, samples: Vec<f32>)` | The sound of a clip's track, at 48,000 samples a second. |
| `.sound_of(clip: ClipId, track: Track) -> Vec<f32>` | The sound of a clip's track: what a test gave it, or what the add-on wrote for a copy. |
| `.picks_folder(folder: &str)` | The folder the user picks when the add-on asks for one; until then they pick none. |
| `.fails(which: fn(&Op) -> bool)` | From here on these operations fail: `app.fails(\|op\| matches!(op, Op::Clips(_)))`. |
| `.refuses(which: impl Fn(&Op) -> bool + 'static, kind: FaultKind, text: &str)` | The same for a reason the add-on tells apart: `Busy` while the user records. |
| `.holds_up(which: impl Fn(&Op) -> bool + 'static)` | From here on these operations stay on their way, like a request to a slow server, until `TestApp::goes_on`. |
| `.goes_on()` | What was on its way is answered now, as the test says by now, and nothing is held up any more. |
| `.loses(other: TestApp<U>)` | The user switches the add-on beside it off, also while it answers a call of this one. |
| `.changes(id: ClipId, change: impl Fn(&mut Clip))` | The user, or another add-on, changes a clip. |
| `.titled(title: &str) -> ClipId` | The clip of this title, to find one the add-on made. |
| `.ends(which: impl Fn(&Op) -> bool)` | Something the add-on holds open ends by itself: an offer was fetched, the user stopped its recording. |
| `.questions() -> &[String]` | What the user was asked so far: the titles of `app::confirm`, and the app's own question before clips go to a new place, `May clips go to {webhook}?`. |
| `.says_no()` | The user says no to every question from here on. |
| `.links_play(clip: ClipId, plays: Plays)` | What public links to the clip play, as `storage::plays` says it. |
| `.storage_does(state: StorageState)` | How the add-on's storage does, as `storage::state` says it. |
| `.storage() -> Option<Storage>` | Where the add-on's clips go; `None` while it is not set up. |
| `.page(id: &str) -> Shown<'_, T>` | Opens a page by its id or its title. |
| `.settings_page(title: &str) -> Shown<'_, T>` | Opens a page of the settings the add-on draws itself, by its title. |
| `.player_panel(clip: ClipId) -> Shown<'_, T>` | Opens a clip in the player and looks at the panel beside it. |
| `.player_details(clip: ClipId) -> Shown<'_, T>` | Opens a clip in the player and looks at the part of its details beside it. |
| `.leaves(place: &Place)` | The user leaves a place, as when they close the player: `app.leaves(&Place::PlayerDetails)`. |
| `.clip_details(clip: ClipId) -> Shown<'_, T>` | Looks at what stands in the details of a clip beside the wall. |
| `.has_page(id: &str) -> bool` | Whether the page is in the navigation now (`setup::AddedPage::when`). |
| `.has_settings_page(title: &str) -> bool` | Whether a page of the settings, by its title, stands there now (`when`). |
| `.place(place: &Place, subject: Subject) -> Shown<'_, T>` | Any other place that shows a view: `app.place(&Place::GameSettings, Subject::Game("cs2".into()))`. |
| `.fills(view: &Node) -> Option<Shown<'_, T>>` | What this add-on puts into the places that `view` of another one opens; `None` where it draws nothing. |
| `.sheet() -> Shown<'_, T>` | The sheet that is open. |
| `.close_sheet()` | The user closes the sheet. |
| `.wall(game: &str) -> Vec<Group>` | How the clips of a game stand on the wall. |
| `.wall_as(title: &str, game: &str) -> Vec<Group>` | The same with an arrangement picked by its title. |
| `.wall_part(clips: impl IntoIterator<Item = ClipId>) -> Vec<Group>` | What stands over `clips` where they are not the whole of their group. |
| `.rail_clips(key: impl ToString) -> Vec<ClipId>` | The clips a line of the rail puts on the wall, by its key in `shows`. |
| `.card(clip: ClipId) -> Option<Card>` | What the add-on says on a clip's card. |
| `.moments(clip: ClipId) -> Vec<Mark>` | The moments the add-on puts on a clip's timeline. |
| `.lane(title: &str, clip: ClipId) -> Vec<Mark>` | The marks in the lane of this title under a clip's timeline. |
| `.frames(subject: Subject) -> Vec<Drawing>` | Frames of an overlay. |
| `.did() -> &[Op]` | Everything the add-on asked the app to do. |
| `.opened_clip() -> Option<ClipId>` | The clip the add-on opened last. |
| `.requests() -> Vec<&HttpRequest>` | The requests it sent, in their order. |
| `.videos() -> Vec<&Compose>` | The videos it had made. |
| `.failed() -> &[String]` | What the user was told went wrong. |
| `.warned() -> Vec<&str>` | What the user was told did not come about (`app::tell_warning`). |
| `.assert_no_failure()` | Nothing went wrong for the user up to here; otherwise the test ends and says what did. |
| `.details() -> &[String]` | The same errors with everything that led to them, as the log and `backspin dev` say them. |
| `.logged() -> &[(Level, String)]` | The log: warnings of the SDK stand here too. |
| `.holds(fits: impl Fn(&Op) -> bool) -> bool` | Whether it holds something open: a job, an offer, a recording, or a request that is still on its way. |
| `.jobs() -> Vec<&str>` | The titles of the jobs that run right now, as the activity list shows them. |
| `.stops_job(title: &str)` | The user stops the job of this title in the activity list. |
| `.published() -> Vec<E>` | The events it told others, as `E`. |

## What it shows: `app.page(id)`

`Shown`: A view that is open.

| | |
|---|---|
| `.has_original() -> bool` | Whether what stood there before has a place in the view (`original()`). |
| `.areas() -> Vec<&str>` | The areas and regions the view puts somewhere, by their names from top to bottom. |
| `.leaves_out() -> Vec<&'static str>` | The parts of the area the view stands around or instead of that it puts nowhere: they are gone for the user, and what other add-ons have in them stands behind the app's "More". |
| `.hovers(name: &str) -> &mut Self` | The pointer rests on what is called so: a view, or an area of a drawing. |
| `.hovers_at(name: &str, at: [f32; 2]) -> &mut Self` | `Shown::hovers` at a place on it, in shares of it: `[0.8, 0.5]` is far to the right, in the middle of its height. |
| `.focuses(name: &str) -> &mut Self` | The keyboard goes to what is called so. |
| `.presses(key: impl Trigger) -> &mut Self` | The user presses a key, `page.presses(Key::N)`. |
| `.sized(width: f32, height: f32) -> &mut Self` | The view has so much room, in points. |
| `.drags_over(item: &str, spot: Spot, name: &str) -> &mut Self` | The hand holds what is called `item`, and what is picked with it, over what is called `name`, and has not let go: the looks of a drag, and in a picture what is in the hand and the place that opens. |
| `.less_motion() -> &mut Self` | The user asked Windows for less motion. |
| `.in_picture(name: &str, trigger: impl Trigger) -> &mut Self` | In a picture (`Shown::shot`) the hand does this too: what the app opens by itself is open there, `page.in_picture("Quality", Click).shot("qualities")`. |
| `.films(length: Span) -> &mut Self` | Its picture is a film this long, in which everything moves as it does in the app. |
| `.passes(time: Span) -> &mut Self` | So much time goes by for what moves in the view, `page.passes(secs(2))`: a clock runs, and the add-on hears of its end. |
| `.player_at(time: Span) -> &mut Self` | The user goes to this time in the view's player, the first where there are several: `page.player_at(secs(12)).click("Set start")`. |
| `.plays(time: Span) -> &mut Self` | The user plays it for so long and pauses it. |
| `.player_time() -> Span` | Where it is. |
| `.by_hand(name: &str, trigger: impl Trigger) -> &mut Self` | Does something with a hand to what is called so: `by_hand("Ace", Click.ctrl())`. |
| `.by_hand_at(name: &str, trigger: impl Trigger, mut at: HandAt) -> &mut Self` | `Shown::by_hand` with what the handler gets: where, how far, which part of a drag. |
| `.points(name: &str, to: [f64; 2]) -> &mut Self` | Moves what is called so to a place: a `point(..)`. |
| `.turns(name: &str, to: f64) -> &mut Self` | Turns what is called so to a number: a `range(..)`. |
| `.tree() -> &Node` | The tree as the app has it now. |
| `.text() -> String` | The words the user sees from top to bottom, one text to a line: none of what is folded or shows only under the pointer. |
| `.is_empty() -> bool` | Whether the add-on shows nothing here. |
| `.shot(name: &str) -> &Self` | Hands the view over to `backspin shot`, which makes a picture of it, and to `backspin preview`; in any other test run this does nothing. |
| `.app() -> &TestApp<T>` | The app the view is open in, to look at what the add-on did while it is: `assert_eq!(dialog.app().jobs(), ["Make the film"])`. |
| `.outside(happens: impl FnOnce(&mut TestApp<T>)) -> &mut Self` | Something happens elsewhere while the view stays open. |
| `.sees(words: &str) -> bool` | Whether the user sees these words in it. |
| `.unsaved() -> Option<&str>` | What the user would lose if the sheet closed now (`Sheet::unsaved`). |
| `.node(name: &str) -> &Node` | What is called so: a line, a button, a text; its hint and its name for a screen reader count too. |
| `.clip_of(name: &str) -> Option<ClipId>` | The clip that what is called so is to the app (`.clip(..)`). |
| `.click(name: &str) -> &mut Self` | Clicks what is called so: a button, a line, an entry, a switch, one of the choices of `segments`, `tabs` or a `select`. |
| `.click_in(name: &str, what: &str) -> &mut Self` | Clicks an entry or a button that belongs to what is called `name`: `Delete` of a line. |
| `.does(name: &str, on: On, value: Value) -> &mut Self` | Does anything a user can do to what is called so. |
| `.drop_clips(name: &str, clips: impl IntoIterator<Item = ClipId>) -> &mut Self` | Drops clips on what is called so. |
| `.drag(item: &str, spot: Spot, name: &str) -> Result<(), String>` | Drags what is called `item`, and what is picked with it, onto, before or after what is called `name`. |
| `.renames(name: &str, to: &str) -> &mut Self` | Types another name over what is called so. |
| `.picks(row: &str, is_on: bool) -> &mut Self` | Switches a row of a picker by what it is called. |
| `.sets(row: &str, value: u32) -> &mut Self` | Changes the number of a picker's row, or the choice in one, by what the row is called. |
| `.places(part: &str, at: [f32; 2], size: [f32; 2]) -> &mut Self` | Moves or sizes a part of a board, by what it is called, to `at` and `size`. |
| `.parts() -> Vec<&BoardPart>` | The parts of the board. |
| `.rows() -> Vec<&PickRow>` | The rows there are to pick from. |
| `.change(on: On, value: Value) -> &mut Self` | Changes the first control of this kind: `change(On::Change, Value::Bool(true))`. |
| `.set(name: &str, value: impl Into<Value>) -> &mut Self` | Changes the control with this tooltip or name, or that of the setting called so: `.set("Included", false)`, `.set("At least", 15.0)`, and by its words what the user chooses from a list, `.set("The week starts on", "Sunday")`. |
| `.types(text: &str) -> &mut Self` | Types into the first field. |
| `.types_in(name: &str, text: &str) -> &mut Self` | Types into the field that is called so: by its name, its hint, the setting it stands in or what stands in it while it is empty. |
| `.act(action: u32, value: Value) -> &mut Self` | Does what the tree has this number for, as the app does: for a program that shows the view itself. |
| `.revision() -> u64` | Which of the add-on's answers this is, for `Self::act_on`. |
| `.act_on(revision: u64, action: u32, value: Value) -> &mut Self` | The user does something to what the add-on showed as `revision`; it may show something else by now. |

## What an output brought: `NoteRow::new(note).on_save(&saved)`

`Received`: Listens to an output of a component in a test and keeps what it brought: `NoteRow::new(note).on_save(&saved)`.

| | |
|---|---|
| `.all() -> Vec<A>` | Everything it brought so far, the first one first. |

## What happens

`app.on(Self::saved)` hears it, and the method takes it apart: `fn saved(&self, ClipSaved(clip): ClipSaved)`. Events of another add-on are its own structs with `#[event("..")]`.

| | |
|---|---|
| `ClipSaved(Clip)` | A clip was saved, by the key, by a game's moment, or by an add-on. |
| `Started` | This add-on starts: for a library that has something to do then; an add-on itself has `Addon::started`. |
| `SettingsChanged` | The user changed a setting of this add-on: for one that starts work. |
| `MenuAsked` | The user is about to open a clip's menu that has entries of this add-on which depend on the clip (`Setup::clip_entries`), or came to the clip with the keyboard, where their keys work: for one that asks somebody whether what it knows still holds. |
| `GameStarted(GameRun)` | A game was started. |
| `GameEnded(GameRun)` | A game was closed. |

## What you pick from

| | What there is | For |
|---|---|---|
| `Align::` | `Auto`, `Start`, `Center`, `End`, `Stretch`, `Baseline` | `.align(..)`, across the way the children run |
| `Anchor::` | `LeftTop`, `CenterTop`, `RightTop`, `LeftMiddle`, `Center`, `RightMiddle` | which point of a drawing's words stands at their place |
| `Arrange::` | `Below`, `Beside`, `Flow`, `Grid(u16)`, `Tabs`, `Fold` | `.arrange(..)`, on a place of your own |
| `Axis::` | `Across`, `Down` | the way of `Fill`, `Scrolls` and `Turn` |
| `Column::` | `Points(f32)`, `Share(f32)`, `Fit`, `Between(f32, f32)` | `.columns(..)` of a `grid` or a `table` |
| `Cursor::` | `Arrow`, `Hand`, `Grab`, `Cross`, `Text`, `SizeAcross`, `SizeDown`, `Forbidden` | `.cursor(..)` |
| `Curve::` | `Out`, `In`, `InOut`, `Even`, `Spring` | `Ease` |
| `Dist::` | `Named(Space)`, `Points(f32)` | `.gap(..)`, `.pad(..)` |
| `Hue::` | `Tone(Tone)`, `Ink`, `Text`, `Muted`, `Faint`, `Line`, `Edge`, `Ground`, `Surface`, `Control`, `Field`, `Hover`, `Pressed`, `OnAccent`, `Scrim`, `OnPicture` | `Color::Of(..)` |
| `Media::` | `Clip(ClipId)`, `Picture(ClipId)`, `Temp(String)` | in a test, what a request sent: `.file("file")` |
| `Origin::` | `Hotkey`, `Auto`, `Recording`, `Export` | `clip.origin` |
| `Phase::` | `Whole`, `Start`, `Move`, `End`, `Cancel` | `HandAt`, of a drag |
| `Side::` | `Below`, `Over`, `Left`, `Right` | `.opens_at(..)` |
| `Sizing::` | `No`, `Free`, `Shape` | how the user sizes a `BoardPart` |
| `Space::` | `None`, `Tiny`, `Small`, `Medium`, `Large` | `.gap(..)`, `.pad(..)` |
| `Spot::` | `Before`, `After`, `On` | `Carried`, where it was dropped |
| `Spread::` | `Start`, `Center`, `End`, `Between`, `Around` | `.spread(..)`, along the way the children run |
| `Target::` | `Page(String)`, `Settings(String)`, `Clip { clip: ClipId, at: Option<Span> }`, `Details(ClipId)`, `Wall(Shows)`, `Url(String)`, `Folder(ClipId)` | `app::open(..)` |
| `Track::` | `Game`, `Others`, `Microphone` | `media::sound(..)`, `.tracks(..)` |
| `Walk::` | `Across`, `Down`, `Both` | `walk(..)` |
| `Width::` | `Small`, `Normal`, `Wide` | `Sheet::width` |

## The areas of the app

What `app.beside(..)`, `app.wrap(..)` and `app.replace(..)` take first: [regions.md](regions.md). Every one can be wrapped.

| `area::` | Name | About | Beside | Instead |
|---|---|---|---|---|
| `PLAYER` | `backspin/player` | `&Clip` |  | yes |
| `PLAYER_PICTURE` | `backspin/player/picture` | `&Clip` |  |  |
| `PLAYER_TIMELINE` | `backspin/player/timeline` | `&Clip` | below | yes |
| `PLAYER_CONTROLS` | `backspin/player/controls` | `&Clip` | in its row | yes |
| `PLAYER_DETAILS` | `backspin/player/details` | `&Clip` | below | yes |
| `PLAYER_ACTIONS` | `backspin/player/actions` | `&Clip` | in its row |  |
| `TRIM` | `backspin/trim` | `&Clip` |  | yes |
| `TRIM_PICTURE` | `backspin/trim/picture` | `&Clip` |  |  |
| `TRIM_TIMELINE` | `backspin/trim/timeline` | `&Clip` | below | yes |
| `TRIM_CONTROLS` | `backspin/trim/controls` | `&Clip` | in its row | yes |
| `TRIM_DETAILS` | `backspin/trim/details` | `&Clip` | below | yes |
| `FULL_SCREEN_CONTROLS` | `backspin/full-screen/controls` | `&Clip` | in its row |  |
| `FULL_SCREEN_TITLE` | `backspin/full-screen/title` | `&Clip` | in its row |  |
| `FULL_SCREEN_END` | `backspin/full-screen/end` | `&Clip` | below | yes |
| `LIBRARY` | `backspin/library` | `&OnWall` |  | yes |
| `LIBRARY_CLIPS` | `backspin/library/clips` | `&OnWall` | above | yes |
| `LIBRARY_RAIL` | `backspin/library/rail` | `&OnWall` | below | yes |
| `LIBRARY_DETAILS` | `backspin/library/details` | `&Clip` | below | yes |
| `LIBRARY_EMPTY` | `backspin/library/empty` |  | below | yes |
| `LIBRARY_FILTERS` | `backspin/library/filters` | `&OnWall` | in its row |  |
| `LIBRARY_SELECTION` | `backspin/library/selection` | `&[Clip]` | in its row |  |
| `QUICK` | `backspin/quick` |  |  | yes |
| `SETTINGS_RECORDING` | `backspin/settings/recording` |  | below | yes |
| `SETTINGS_AUDIO` | `backspin/settings/audio` |  | below | yes |
| `SETTINGS_KEYS` | `backspin/settings/keys` |  | below | yes |
| `SETTINGS_GAMES` | `backspin/settings/games` | `&str` | below | yes |
| `SETTINGS_STORAGE` | `backspin/settings/storage` |  | below | yes |
| `SETTINGS_EXPORT` | `backspin/settings/export` |  | below | yes |
| `SETTINGS_GENERAL` | `backspin/settings/general` |  | below | yes |
| `SETTINGS_ABOUT` | `backspin/settings/about` |  | below | yes |
| `SAVED` | `backspin/saved` | `&Clip` | below |  |

## Icons

`Icon::TROPHY` in the code, `icon = "trophy"` in `Cargo.toml`.

`ARROW_CLOCKWISE`, `ARROW_COUNTER_CLOCKWISE`, `ARROW_DOWN`, `ARROW_LEFT`, `ARROW_LINE_LEFT`, `ARROW_LINE_RIGHT`, `ARROW_RIGHT`, `ARROW_SQUARE_OUT`, `ARROW_UP`, `BOOKMARK_SIMPLE`, `BROADCAST`, `CARET_DOWN`, `CARET_LEFT`, `CARET_LINE_LEFT`, `CARET_LINE_RIGHT`, `CARET_RIGHT`, `CARET_UP`, `CHECK`, `CHECK_CIRCLE`, `CHECK_SQUARE`, `CIRCLE`, `CIRCLE_NOTCH`, `CLOCK`, `CLOCK_COUNTER_CLOCKWISE`, `CLOUD`, `COFFEE`, `COPY`, `CORNERS_IN`, `CORNERS_OUT`, `CPU`, `CROSSHAIR`, `DOTS_THREE`, `DOTS_THREE_VERTICAL`, `EXPORT`, `EYE`, `EYE_SLASH`, `FAST_FORWARD`, `FILE_VIDEO`, `FILM_STRIP`, `FIRE`, `FIRST_AID`, `FLOPPY_DISK`, `FOLDER_OPEN`, `FOLDER_SIMPLE`, `FUNNEL_SIMPLE`, `GAME_CONTROLLER`, `GAUGE`, `GEAR`, `GLOBE`, `GRAPHICS_CARD`, `HANDSHAKE`, `HARD_DRIVES`, `HEADPHONES`, `IMAGE`, `INFO`, `KEYBOARD`, `LIGHTNING`, `LINK_SIMPLE`, `MAGNIFYING_GLASS`, `MICROPHONE`, `MICROPHONE_SLASH`, `MINUS`, `MINUS_SQUARE`, `MOMENTS`, `MONITOR`, `MOUSE`, `MUSIC_NOTE`, `PALETTE`, `PAUSE`, `PENCIL_SIMPLE`, `PLAY`, `PLUS`, `PROHIBIT`, `RECORD`, `REPEAT`, `REPLAY`, `REWIND`, `SCISSORS`, `SIDEBAR_SIMPLE`, `SKIP_BACK`, `SKIP_FORWARD`, `SKULL`, `SLIDERS_HORIZONTAL`, `SPEAKER_HIGH`, `SPEAKER_SIMPLE_HIGH`, `SPEAKER_SIMPLE_X`, `SPEAKER_X`, `SQUARE`, `STACK`, `STAR`, `STAR_FILL`, `STOP`, `TAG`, `TARGET`, `TRASH`, `TROPHY`, `USERS`, `WARNING`, `WARNING_CIRCLE`, `X`, `X_CIRCLE`
