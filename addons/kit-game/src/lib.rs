//! A game in one line: the recorder knows it, and its code answers what the recorder heard of it.
//!
//! ```ignore
//! impl Addon for Kovaaks {
//!     fn setup(app: &mut Setup<Self>) {
//!         kit_game::install(app, &game_kovaaks::GAME).done();
//!         app.may(Permission::Game, "to notice your highscores");
//!     }
//! }
//! ```
//!
//! - **What it brings.** The game's facts (its programs, the kinds of its moments, its modes, where
//!   its data comes from) go into the package. The recorder reads them there, so an add-on whose
//!   game is read from the screen alone needs no code.
//! - **What it does.** The recorder listens to the game and asks what it heard means
//!   (`bsp_integration::GameAsk`), over the interface [`NAME`]. The game's trackers answer here, in
//!   the add-on; what they saw goes back with the answer and comes again with the next question
//!   (`bsp_integration::Memory`). So an add-on that ends in the middle of a match loses none of it.
//! - **Listening along** ([`Installed::seen`]). An add-on that wants more of the game's own words
//!   than its moments gets every body in the same turn: what it says with `recorder::now` goes into
//!   the clip of the moment this body told of. A body whose answer was lost with the add-on's end
//!   comes once more.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::future::Future;
use std::marker::PhantomData;
use std::pin::Pin;
use std::rc::Rc;

use backspin::contract::{Blob, encode};
use backspin::interface::{Interface, Provide};
use backspin::prelude::*;
use bsp_integration::{Game, GameAnswer, GameAsk, LogLine, StatsRun, answer};
use bsp_model::game::GameSource;

/// The interface the recorder asks a game's add-on over.
pub const NAME: &str = "backspin.game/1";
/// Its one method: an encoded `GameAsk` in, an encoded `GameAnswer` out.
pub const METHOD: &str = "ask";

/// Asks the add-on of a game what the recorder asks it, from another add-on or a test.
pub async fn ask(ask: GameAsk) -> Result<GameAnswer> {
    backspin::interface::call(NAME, METHOD, 0, ask).await
}

/// Brings `game` with its facts and its code.
pub fn install<T: Addon>(app: &mut Setup<T>, game: &'static Game) -> Installed<T> {
    match game.to_json() {
        Ok(json) => app.brings_game(json),
        // `pack` and the add-on's test look at what `setup` said and miss the game there.
        Err(error) => backspin::warn(format!("{} does not write itself: {error}", game.name)),
    }
    if game.code.is_some() {
        inject::<Reader>().game.set(Some(game));
        app.provide::<Asked>();
    }
    Installed(PhantomData)
}

/// What [`install`] gives, for whoever listens along.
#[must_use = "it is only there to listen along with `.seen(..)`"]
pub struct Installed<T>(PhantomData<fn() -> T>);

impl<T: Addon> Installed<T> {
    /// Hands `hook` everything the game says, in the turn it comes (crate doc, Listening along).
    pub fn seen(self, hook: impl Fn(&T, &Seen<'_>) + 'static) {
        let hook: Hook = Rc::new(move |addon, seen| {
            if let Some(addon) = addon.downcast_ref::<T>() {
                hook(addon, seen);
            }
        });
        *inject::<Reader>().hook.borrow_mut() = Some(hook);
    }

    /// Nobody listens along.
    pub fn done(self) {}
}

/// Something the game said.
#[derive(Clone, Copy, Debug)]
pub struct Seen<'a> {
    pub source: GameSource,
    /// The path of a body of the game's local API, the name of a run's file; else empty.
    pub path: &'a str,
    /// Empty with an empty path: the game's local API is silent.
    pub body: &'a [u8],
    /// When it came; of a run's file, its last write.
    pub at: Time,
    /// What the game's own code read in a run's file.
    pub run: Option<&'a StatsRun>,
}

type Hook = Rc<dyn Fn(&dyn Any, &Seen<'_>)>;

/// The game's code at work.
#[derive(Default)]
struct Reader {
    game: Cell<Option<&'static Game>>,
    hook: RefCell<Option<Hook>>,
}

impl Reader {
    fn answer(&self, addon: &dyn Any, ask: GameAsk) -> GameAnswer {
        let Some(game) = self.game.get() else {
            return GameAnswer::Gone("this add-on has no game with code".to_owned());
        };
        let hook = self.hook.borrow().clone();
        let heard = hook.as_ref().map(|_| ask.clone());
        let answer = answer(game, ask);
        if let (Some(hook), Some(heard)) = (hook, heard) {
            tell(addon, &*hook, &heard, &answer);
        }
        answer
    }
}

/// Tells the hook what is new in `heard`. A round over the local API is asked about again with
/// every body it needs, so its bodies are told once it is whole.
fn tell(addon: &dyn Any, hook: &dyn Fn(&dyn Any, &Seen<'_>), heard: &GameAsk, answer: &GameAnswer) {
    let say = |source, path: &str, body: &str| {
        hook(addon, &Seen { source, path, body: body.as_bytes(), at: app::now(), run: None });
    };
    match (heard, answer) {
        (GameAsk::Push { bodies, .. }, GameAnswer::Pushed(said, _)) => {
            for ((body, _), said) in bodies.iter().zip(said) {
                if said.is_some() {
                    say(GameSource::LocalApiPush, "", body);
                }
            }
        }
        (GameAsk::Round { got, .. }, GameAnswer::Said(..)) => {
            for (path, body) in got {
                if let Ok(body) = body {
                    say(GameSource::LocalApiPoll, path, body);
                }
            }
        }
        (GameAsk::Silent(_), _) => say(GameSource::LocalApiPoll, "", ""),
        (GameAsk::Log { lines, .. }, GameAnswer::Log(..)) => {
            let lines = lines.iter().filter_map(|line| match line {
                LogLine::Line(line) => Some(line.as_str()),
                LogLine::NewFile => None,
            });
            say(GameSource::LogFile, "", &lines.collect::<Vec<_>>().join("\n"));
        }
        (GameAsk::Run { name, text, written }, GameAnswer::Run(Ok(run))) => {
            let seen = Seen {
                source: GameSource::StatsFiles,
                path: name,
                body: text.as_bytes(),
                at: Time(written.as_unix_millis()),
                run: Some(run),
            };
            hook(addon, &seen);
        }
        _ => {}
    }
}

/// The interface [`NAME`]: the recorder's questions go through the host as they are.
struct Asked;

impl Interface for Asked {
    const NAME: &'static str = NAME;
}

impl<T: 'static> Provide<T> for Asked {
    fn serve(
        this: Rc<T>,
        asked: backspin::interface::Asked,
    ) -> Option<Pin<Box<dyn Future<Output = Result<Blob>>>>> {
        if asked.method != METHOD {
            return None;
        }
        Some(Box::pin(async move {
            // The recorder asks too, which knows no shape. Without the reader's own words: a
            // question may hold a credential.
            let ask: GameAsk =
                asked.read(0).map_err(|_| Error::new("the question did not read"))?;
            Ok(Blob(encode(&inject::<Reader>().answer(&*this, ask))))
        }))
    }
}
