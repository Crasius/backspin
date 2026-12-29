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

app.settings::<Prefs>();              // in setup: the page is there
let prefs = settings::<Prefs>();      // anywhere else: the values, typed
```

The first line of a field's comment is its name, the rest is the hint below it. `settings_for::<Prefs>("cs2")` gives the values of one game where `per_game` is set.

## The internet

```rust
app.may_reach("api.example.com", "to look up your matches");

let matches: Vec<Match> = http::get("https://api.example.com/matches").await?.json()?;
```

A status that is an error is an error here too, so `?` is all there is to do. A `Secret` stands in an address or in `.secret_header(..)`; you never hold its value.

## Long work

```rust
async fn send(&self, clip: Clip) -> Result {
    let job = jobs::start("Sending to Discord");
    http::post(&prefs.webhook).file("file", "clip.mp4", clip.video()).progress(&job).await?;
    app::tell("The clip is in your channel");
    Ok(())
}
```

The job stands in the app while `job` lives. When the user stops it, the handler ends where it waits.

## Ask before you act

```rust
app::confirm("Send this clip?", "Everyone in the channel can see it.", "Send").await?;
```

A no ends the handler without an error message, because the user knows what they said.

## Know something about a clip

```rust
#[fact]
struct Sent { at: Time }

clip.set_fact(&Sent { at: app::now() });
if let Some(sent) = clip.fact::<Sent>() { .. }
clips::find().with_fact::<Sent>().all()
```

A fact lies in the clip's own file. It is there after a move to another folder or another PC.

## Say what the game is doing

```rust
recorder::now(&Playing { map: "Mirage".into() });
```

Every clip that is saved from now on carries that fact. `recorder::no_longer::<Playing>()` ends it.

## Make a video

```rust
let id = media::compose("Best of today")
    .clip(&first).clip(&second)
    .fade_out(secs(1))
    .progress(&job)
    .make().await?;
```

It is encoded by the graphics card and lands in the library.

## A dialog

```rust
struct Phone { address: State<Option<String>> }

impl Sheet for Phone {
    fn view(&self) -> View { .. }
    async fn run(&self) -> Result { .. }     // ends when the user closes the sheet
}

sheet::open("Send to your phone", Phone { address: State::default() });
```

## Several structs

```rust
#[derive(Default)]
struct Riot { matches: State<Vec<Match>> }

inject::<Riot>().matches.get()
```

One instance for the add-on, made at its first use. Its own methods can be handlers in any view.

## Work with another add-on

```rust
#[interface("backspin.tags/1")]
pub trait Tags {
    async fn add(&self, clip: ClipId, words: Vec<String>) -> Result;
}
```

This trait is a small crate both sides use (`addons/kit-tags`). One says `app.provide::<Tags>()` and implements `ProvideTags`, the other calls `Tags.add(clip.id, words).await?`. When nobody provides it, the call is an error of the kind `Missing`.

For news instead of questions, tell an event:

```rust
#[event("league-of-legends/match-over")]
struct MatchOver { won: bool }

publish(MatchOver { won: true });      // one side
app.on(Self::over);                    // the other: fn over(&self, own: MatchOver)
```

## Tests

```rust
#[test]
fn a_clip_goes_to_the_channel_and_says_so() {
    let mut app = TestApp::<Discord>::new();
    app.secret("webhook");
    app.answer_http(200, "");
    let ace = app.clip(Clip { title: "Ace".into(), ..clip("cs2") });

    app.pick("Send to Discord", [ace]);

    assert_eq!(app.requests()[0].url, "{webhook}");
    assert_eq!(app.card(ace).unwrap().badges[0].hint, "Sent to Discord");
}
```

| To | Write |
|---|---|
| Open a page, read it, click | `app.page("week").sees("3 of 10")`, `.click("One more")` |
| Let time pass | `app.passes(mins(5))`; nothing in a test waits for a real clock |
| Say no to a question | `app.says_no()` |
| Close Backspin and start it again | `let app = app.started_again();` |
| Let a second add-on take part | `let mut other = app.beside::<Tips>("tips"); app.meet(&mut other);` |
| See what went wrong for the user | `app.failed()` |

What `setup` does not ask for fails here as it does in the app, so a forgotten permission is a red test and no surprise.
