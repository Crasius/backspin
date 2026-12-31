# Cookbook

## Settings

```rust
#[derive(Settings)]
struct Prefs {
    /// Write the clip's title into the message
    #[setting(default = true)]
    with_title: bool,
    /// Longest video
    /// Longer ones are cut at the end.
    #[setting(range = 15..=300, default = 60, unit = "s")]
    longest: u32,
    /// Webhook address
    webhook: Secret,
}
```

`app.settings::<Prefs>()` in `setup` makes the page. Anywhere else the values are there, typed:

```rust
let prefs = settings::<Prefs>();
```

The first line of a field's comment is its name, the rest is the hint below it. An add-on with [languages](languages.md) has both in its files instead. `settings_for::<Prefs>("cs2")` gives the values of one game where `per_game` is set.

On a page of your own a secret is typed into `secret_field(&prefs.webhook)`, and a button with `.keeps([&prefs.webhook])` keeps it. Your add-on never gets what was typed.

A field you add later has its shipped value. When you change what a field holds, a saved value that no longer fits falls back to the shipped one, the log names it, and the others stay as the user set them.

One of several is an enum beside the struct:

```rust
#[derive(Choices, Clone, Copy, Default)]
enum Order {
    /// The best last
    #[default]
    Best,
    /// As they happened
    Time,
}
```

```rust
order: Order,
```

And a `Secret` says whether the user has given it, for a handler that runs by itself: `if !prefs.webhook.is_set() { return; }`. In a handler the user started, `prefs.webhook.ask_if_missing().await?` has the app ask for it.

## The internet

```rust
app.may_reach("api.example.com", "to look up your matches");
```

```rust
let matches: Vec<Match> = http::get("https://api.example.com/matches").await?.json()?;
```

A status that is an error is an error here too, so `?` is all there is to do. For words of your own take every answer and ask for its status:

```rust
let answer =
    http::post(&webhook).file("file", "clip.mp4", clip.video()).any_status().await?;
match answer.status() {
    200..=299 => app::tell("The clip is in your channel"),
    401 | 404 => app::tell_warning("The webhook is gone. Enter a new one in the settings."),
    413 => app::tell_warning("The clip is too large for this channel."),
    other => bail!("The channel answered {other}"),
}
```

A `Secret` stands in an address or in `.secret_header(..)`; you never hold its value.

## A server of the user's own

A lamp server or a webhook lies on another host for everybody. So the user enters the address, and the permission names the setting:

```rust
app.settings::<Home>();
app.may_reach_entered("webhook", "to switch your lamps");
app.on(Self::saved);
```

```rust
async fn saved(&self, ClipSaved(clip): ClipSaved) -> Result {
    http::post(&settings::<Home>().webhook).json(&clip.title).await?;
    Ok(())
}
```

`webhook` is a `Secret`, or a `String` when the address itself is no secret. A request goes to the scheme, host and port that stand there now, and the path is yours: `http::get(format!("{}/api/states", prefs.address))`. The add-ons page shows the user where that is. Only the user changes this setting; `change_settings` with another address in it fails.

`https://` works for every host, `http://` for this PC and for devices at home, like `http://homeassistant.local:8123`. A server that sends the request on to another host is not followed there, unless the add-on may reach that one too. Over `http://` it never is.

## Long work

```rust
async fn send(&self, clip: Clip) -> Result {
    let prefs = settings::<Prefs>();
    let job = jobs::start("Sending to Discord");
    http::post(&prefs.webhook).file("file", "clip.mp4", clip.video()).progress(&job).await?;
    clip.set_fact(&Sent { at: app::now() });
    app::tell("The clip is in your channel");
    Ok(())
}
```

A server has 30 seconds to begin its answer. For a program on this PC that may not be there, say less: `http::get(&url).timeout(secs(3))`. `http://` works for `127.0.0.1` and `localhost`, every other host you name is `https://`. The permission names the host alone, without a port: `app.may_reach("127.0.0.1", "to ask which song plays")`.

The job stands in the app while `job` lives. When the user stops it, the handler ends where it waits.

`.progress(..)` takes a `&job`, a `&State<f32>` that your view shows, or both: `.progress((&job, &self.part))`.

### Work that a dialog starts and ends

A handler goes on when its dialog closes. Work that ends with the dialog, or by a button, is a `Task` you keep:

```rust
/// Sends a clip, and shows how far that is.
#[component]
struct SendDialog {
    clip: Clip,
    sending: State<Task>,
    part: State<f32>,
}

impl Component for SendDialog {
    fn view(&self) -> View {
        column((
            progress(self.part.get()),
            button("Send").on_click(Self::send),
            button("Stop").on_click(Self::stop),
        ))
    }
}

impl SendDialog {
    fn send(&self) {
        let work = send_to_channel(self.clip.clone(), self.part.clone());
        self.sending.set(spawn(work).while_shown());
    }

    fn stop(&self) {
        self.sending.get().stop();
    }
}
```

`send_to_channel` is an `async fn` that returns `Result`. It ends where it waits, and its job ends with it.

## Ask before you act

```rust
app::confirm("Send this clip?", "Everyone in the channel can see it.", "Send").await?;
```

A no ends the handler without an error message, because the user knows what they said.

## An entry in the clip's menu

```rust
app.clip_menu("Send to Discord", Self::send).group(group::SHARE).needs_video();
```

The group puts it beside the other ways to share a clip. [Which groups there are](places.md#one-clip-or-several).

## Know something about a clip

```rust
#[fact]
struct Sent {
    at: Time,
}
```

```rust
clip.set_fact(&Sent { at: app::now() });
```

```rust
let sent = clip.fact::<Sent>()?;
```

```rust
clips::find().with_fact::<Sent>().all()
```

A fact lies in the clip's own file. It is there after a move to another folder or another PC.

Words the user finds a clip by are tags: `clips::tag([clip.id], &["ace"])`, with `app.may(Permission::ChangeClips, "to tag your aces")` in `setup`.

## Say what the game is doing

```rust
recorder::now(&Playing { map: "Mirage".into() });
```

Every clip that is saved from now on carries that fact. `recorder::no_longer::<Playing>()` ends it.

## Make a video

```rust
let id = media::compose("Best of today")
    .clip(&first)
    .clip(&second)
    .fade_out(secs(1))
    .progress(&job)
    .make()
    .await?;
app::open_clip(id);
```

It is encoded by the graphics card and lands in the library.

`media::draw(name, (2560, 1440), view)` makes a picture of a view, such as a cover. The view is 360 points high there, whatever the pixels: lay it out for 640 by 360. `media::portable(&clip).at_most(8_000_000)` makes a file of a clip with no more bytes than that.

## A dialog

```rust
#[component]
struct Phone {
    clip: Clip,
    address: State<Option<String>>,
}

impl Component for Phone {
    fn view(&self) -> View {
        let address = self.address.get();
        column((address.map(qr), button("Done").on_click(Self::done)))
    }

    /// Runs while the sheet is open, and ends where it waits when the user closes it.
    async fn run(&self) -> Result {
        let mut offer = files::offer(self.clip.video(), &self.clip.title).await?;
        self.address.set(Some(offer.url().to_owned()));
        offer.fetched().await
    }
}

impl Sheet for Phone {}
```

```rust
sheet::open("Send to your phone", Phone::new(clip));
```

`sheet::close()` in a handler of the sheet, in its `run`, or in work that one of them spawned closes that sheet and no other, also when one opened the next.

## Several structs

```rust
#[derive(Default)]
struct Riot {
    matches: State<Vec<Match>>,
}
```

```rust
let matches = inject::<Riot>().matches.get();
```

One instance for the add-on, made at its first use. Its own methods can be handlers in any view.

## Work with another add-on

| You want to | Say in `setup` |
|---|---|
| show something in a view of the other one | `app.beside("league-of-legends/match", Self::tips)`: [its region](places.md#a-place-of-another-add-on) |
| give it values, which it draws | `app.gives::<MatchMarks>(Self::marks)`: [its point](regions.md#values-instead-of-views) |
| hear its news | `app.on(Self::over)`: [its event](#its-events) |
| have it do something | nothing, you call it: [its interface](#its-interface) |

Then say whom you build on. Without that nobody learns why something is missing, and `cargo backspin check` reminds you:

```rust
app.needs("league-of-legends", "1.2", "to show your notes beside each match");
app.goes_with("organise", "1.0", "to put a match's clips into a collection");
```

**`needs`: yours cannot work without it.** While the other one is off, not installed or too old, yours rests. Nothing of it stands in the app, its settings and data stay, and the user reads "Rests: League of Legends is off" with a button for that. It comes back by itself.

**`goes_with`: yours does more with it.** The user reads "Goes well with Collections, to put a match's clips into a collection". Ask whether it is there where you use it; a view that asks is drawn again when that changes:

```rust
app::has("organise").then(|| button("Collect").on_click(Self::collect))
```

- The version is the first one that has what you use. `"1.2"` takes 1.2 and every later 1.x, and not 2.0, which may have dropped it.
- The reason goes on after the other one's name, so begin it with "to". Translate it like every other word.
- Two add-ons that need each other can never start. `cargo backspin check` names such a circle; let one of them say `goes_with`.

In a test everything you need is there. What you go well with comes and goes as you say:

```rust
app.has_addon("organise", "1.0");
assert!(app.page("notes").sees("Collect"));
app.loses_addon("organise");
assert!(!app.page("notes").sees("Collect"));
```

### Its interface

```rust
#[interface("backspin.tags/1")]
pub trait Tags {
    async fn add(&self, clips: Vec<ClipId>, tags: Vec<String>) -> Result;
}
```

This trait is a small crate both sides use. One says `app.provide::<Tags>()` and implements `ProvideTags`, the other calls `Tags.add(clips, tags).await?`. Nobody may provide it, and you can go on without:

```rust
match Tags.add(clips, tags).await {
    Err(error) if error.is(FaultKind::Missing) => app::tell("Switch on an add-on with tags"),
    answer => answer?,
}
```

With `app.needs_interface::<Tags>()` in `setup` yours rests until somebody provides it, whoever that is.

Change what a method takes or gives, and the interface gets a new number, `backspin.tags/2`. An add-on that was built for the old one is told so, also where the new type looks the same.

When everybody who knows something shall say it, and your view shows all of it, open a [point](regions.md#values-instead-of-views).

### Its events

For news instead of questions, tell an event:

```rust
#[event("league-of-legends/match-over")]
struct MatchOver {
    won: bool,
}
```

```rust
publish(MatchOver { won: true });
```

The other side says `app.on(Self::over)` in `setup` and has a method for it:

```rust
fn over(&self, event: MatchOver) {
    info(format!("won: {}", event.won));
}
```

## Tests

`use backspin::test::{TestApp, clip};` brings what most tests need; `Received`, `guest`, `Op`, `Place` and `Subject` lie beside them. [A breakpoint works there](for-prism-people.md#debugging).

```rust
#[test]
fn a_clip_goes_to_the_channel_and_says_so() {
    let mut app = TestApp::<Discord>::new();
    app.secret("webhook", "https://discord.com/api/webhooks/1/x");
    app.answer_http(200, "");
    let ace = app.clip(Clip { title: "Ace".into(), ..clip("cs2") });

    app.pick("Send to Discord", [ace]);

    assert_eq!(app.requests()[0].url, "{webhook}");
    assert!(app.card(ace).unwrap().badges[0].hint.starts_with("Sent"));
}
```

| To | Write |
|---|---|
| Open a page, read it, click | `app.page("week").sees("3 of 10")`, `.click("One more")` |
| Pick a choice, turn a switch, press a key | `.click("25 MB")`, `.set("Loud", true)`, `.presses(Key::N)`: [the hands of a user](design.md#look-at-it-and-test-it) |
| Read all of a view, in its order | `app.page("week").text()`, a line for each text; `.is_empty()` when it shows nothing |
| Have the recorder save a clip | `let id = app.saves_clip(clip("cs2"));`, which `app.on(Self::saved)` hears; `app.clip(..)` is one that was there before |
| Put what a game knows on a clip | `app.fact(id, "kovaaks", &Run { score: 812.5, ..Run::default() })` |
| Run a command or a menu entry | `app.pick("Best run of the week", [])`, `app.pick("Send", [clip])` |
| See a wall, a card, a panel | `app.wall("cs2")[0].heading.title`, `app.card(clip)`, `app.player_panel(clip)`, `app.clip_details(clip)` |
| See any other place | `app.place(&Place::GameSettings, Subject::Game("cs2".into()))` |
| Set the settings | `app.settings(&Prefs { longest: 30, ..Prefs::default() })` |
| See what a request held | `app.requests()[0].url`, `.field("content")` and `.file("file")` of a form |
| See which jobs still run | `app.jobs()`, their titles |
| See which clip was opened | `app.opened_clip()` |
| Let time pass | `app.passes(mins(5))`; nothing in a test waits for a real clock |
| Say no to a question | `app.says_no()` |
| Have something fail | `app.refuses(\|op\| matches!(op, Op::Http(_)), FaultKind::Unreachable, "No connection")` |
| Close Backspin and start it again | `let app = app.started_again();` |
| Let a second add-on take part | `let mut other = app.neighbour::<Tips>("tips"); app.meet(&mut other);` |
| Read a lane | `app.lane("Song", clip)` |
| Have a server take its time | `app.holds_up(\|op\| matches!(op, Op::Http(_)))`, then `app.answer_http(200, "..")` and `app.goes_on()` |
| Switch the other one off, also in the middle of a call | `app.loses(other)` |
| See that nothing went wrong so far | `app.assert_no_failure()`; at its end every test looks by itself |
| See what went wrong for the user | `app.failed()`, and `app.details()` with everything that led to it |

A test with two add-ons names the other one under `[dev-dependencies]`, and its struct is `pub`: `TestApp::<spotify::TheAddon>`.

What `setup` does not ask for fails here as it does in the app. That holds for the address in a secret too: `app.secret("webhook", "https://..")` says what the user entered, and a request there needs its permission. A test that ends with an error nobody looked at is red and says which one, so a forgotten permission is no surprise. Where an error is what you expect, look at it:

```rust
assert_eq!(app.failed(), ["The server answered 404"]);
```
