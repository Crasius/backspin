# Reference

The types you meet first, written from the code by a test. The editor shows the same words, and more: every place is a method of `Setup` (type `app.`), every widget a function of the prelude.

Lengths of time are written `secs(3)`, `mins(5)`, `hours(24)` and `millis(250)`.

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
| `.video() -> Media` | Its video, to send it: `http::post(url).file("file", clip.video())`. |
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
| `icon: Option<Icon>` |  |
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

`Badge`: A small mark on a card.

| | |
|---|---|
| `icon: Option<Icon>` |  |
| `text: String` |  |
| `tone: Tone` |  |
| `hint: String` |  |
| `progress: Option<f32>` | How far something is, 0 to 1. |
| `.hint(hint: impl Into<String>)` | The words of its tooltip. |
| `.text(text: impl Into<String>)` |  |
| `.tone(tone: Tone)` |  |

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
| `.icon(icon: Icon)` |  |
| `.checked(is_checked: bool)` |  |
| `.danger()` |  |
| `.disabled(because: impl Into<String>)` |  |
| `.key(key: impl Into<String>)` | Its key, `Del` or `Ctrl+Shift+N`, while what has the menu has the focus. |

## A picture

`Picture`: Where a picture comes from. The app loads it off the frame and keeps it.

| | |
|---|---|
| `Picture::Asset(String)` | A file of the add-on's package, `pictures/ahri.png`. |
| `Picture::Kept(String)` | A picture the add-on stored (`pictures::keep`). |
| `Picture::Clip(ClipId)` | The clip's own picture. |
| `Picture::ClipAt(ClipId, Span)` | The clip's picture at a time. |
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
| `.body(file: Media)` | Sends one file as the whole body. |
| `.field(name: &str, value: impl Into<String>)` | A field of a form. |
| `.file(name: &str, file_name: &str, file: Media)` | A file of a form. |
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

`FaultKind`: 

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
| `Permission::SendClips` | Send a clip's video or picture to the hosts it may reach. |
| `Permission::Files(String)` | Read a folder: `steam:730/game/csgo` for a game's install, `riot:league_of_legends` for one of Riot's by its product name, `appdata:Name` for another program's data, `backspin:earlier` for what Backspin kept itself before an add-on did (`collections.json`), and nothing else of it. |
| `Permission::HomeNetwork` | Offer a clip to other devices at home. |
| `Permission::ChangeClips` | Titles, tags, favourites, pictures. |
| `Permission::MakeClips` | Put new clips into the library. |
| `Permission::DeleteClips` |  |
| `Permission::Record` | Start and stop recordings of its own. |
| `Permission::Game` | Say what happens in the game it brings. |
| `Permission::Storage` | Keep copies of clips in the place the user sets up, and take a video off this PC once its copy is checked and the user wants that. |
| `Permission::Input` | See which keys were pressed and how the mouse moved while a clip was recorded. |
| `Permission::Sound` | Hear the sound of clips, the user's own voice too, and put another in its place in a copy. |
| `.missing() -> String` | What an operation that needs it says while `setup` does not ask for it: the line to add. |
| `.tells_of_user() -> bool` | Whether it gives an add-on something of the user themselves: what they said, what they typed. |
| `.covers(asked: &Self) -> bool` | Whether this one, granted, covers `asked`. |

## Icons

`Icon::TROPHY` in the code, `icon = "trophy"` in `Cargo.toml`.

`ARROW_CLOCKWISE`, `ARROW_COUNTER_CLOCKWISE`, `ARROW_DOWN`, `ARROW_LEFT`, `ARROW_LINE_LEFT`, `ARROW_LINE_RIGHT`, `ARROW_RIGHT`, `ARROW_SQUARE_OUT`, `ARROW_UP`, `BOOKMARK_SIMPLE`, `BROADCAST`, `CARET_DOWN`, `CARET_LEFT`, `CARET_LINE_LEFT`, `CARET_LINE_RIGHT`, `CARET_RIGHT`, `CARET_UP`, `CHECK`, `CHECK_CIRCLE`, `CHECK_SQUARE`, `CIRCLE`, `CIRCLE_NOTCH`, `CLOCK`, `CLOCK_COUNTER_CLOCKWISE`, `CLOUD`, `COFFEE`, `COPY`, `CORNERS_IN`, `CORNERS_OUT`, `CPU`, `CROSSHAIR`, `DOTS_THREE`, `DOTS_THREE_VERTICAL`, `EXPORT`, `EYE`, `EYE_SLASH`, `FAST_FORWARD`, `FILE_VIDEO`, `FILM_STRIP`, `FIRE`, `FIRST_AID`, `FLOPPY_DISK`, `FOLDER_OPEN`, `FOLDER_SIMPLE`, `FUNNEL_SIMPLE`, `GAME_CONTROLLER`, `GAUGE`, `GEAR`, `GLOBE`, `GRAPHICS_CARD`, `HANDSHAKE`, `HARD_DRIVES`, `HEADPHONES`, `IMAGE`, `INFO`, `KEYBOARD`, `LIGHTNING`, `LINK_SIMPLE`, `MAGNIFYING_GLASS`, `MICROPHONE`, `MICROPHONE_SLASH`, `MINUS`, `MINUS_SQUARE`, `MOMENTS`, `MONITOR`, `MOUSE`, `MUSIC_NOTE`, `PALETTE`, `PAUSE`, `PENCIL_SIMPLE`, `PLAY`, `PLUS`, `PROHIBIT`, `RECORD`, `REPEAT`, `REPLAY`, `REWIND`, `SCISSORS`, `SIDEBAR_SIMPLE`, `SKIP_BACK`, `SKIP_FORWARD`, `SKULL`, `SLIDERS_HORIZONTAL`, `SPEAKER_HIGH`, `SPEAKER_SIMPLE_HIGH`, `SPEAKER_SIMPLE_X`, `SPEAKER_X`, `SQUARE`, `STACK`, `STAR`, `STAR_FILL`, `STOP`, `TAG`, `TARGET`, `TRASH`, `TROPHY`, `USERS`, `WARNING`, `WARNING_CIRCLE`, `X`, `X_CIRCLE`
