//! Events: something happened, and whoever listens is told.
//!
//! ```ignore
//! app.on(Self::clip_saved);                                   // in `setup`
//! async fn clip_saved(&self, ClipSaved(clip): ClipSaved) -> Result { .. }
//!
//! #[event("league/match-ended")]                              // an event of your own
//! struct MatchEnded { id: String, won: bool }
//! publish(MatchEnded { id, won: true });
//! ```

use backspin_contract::clip::{Clip, ClipId};
use backspin_contract::message::{Fed, FromAddon, GameRun, topic};
use backspin_contract::{Blob, decode, encode};
use serde::Serialize;

use crate::run;

pub use backspin_macros::event;

/// Something that can happen. `#[event("..")]` writes it for a struct of your own.
pub trait Event: Sized + 'static {
    /// Who tells it and what it is called: `league/match-ended`.
    const TOPIC: &'static str;
    #[doc(hidden)]
    fn read(data: &Blob) -> Option<Self>;
    #[doc(hidden)]
    fn write(&self) -> Blob;
}

/// Tells everyone who listens.
pub fn publish(event: impl Event) {
    if run::only_reads("told an event") {
        return;
    }
    let (topic, data) = (topic_of(&event), event.write());
    // Empty when it could not be written, which was said then.
    if !data.0.is_empty() {
        run::say(FromAddon::Publish { topic, data });
    }
}

/// An event of somebody's own as bytes; the code `#[event]` writes uses it.
#[doc(hidden)]
pub fn written<E: Event + Serialize>(event: &E) -> Blob {
    run::written(E::TOPIC, event).unwrap_or_default()
}

fn topic_of<E: Event>(_: &E) -> String {
    E::TOPIC.to_owned()
}

/// A clip was saved, by the key, by a game's moment, or by an add-on.
#[derive(Clone, Debug, PartialEq)]
pub struct ClipSaved(pub Clip);

impl Event for ClipSaved {
    const TOPIC: &'static str = topic::CLIP_SAVED;

    fn read(data: &Blob) -> Option<Self> {
        let id: ClipId = decode(&data.0).ok()?;
        crate::clips::get(id).map(Self)
    }

    fn write(&self) -> Blob {
        Blob(encode(&self.0.id))
    }
}

macro_rules! runs {
    ($($(#[$doc:meta])* $name:ident: $topic:ident of $holds:ty;)*) => {$(
        $(#[$doc])*
        #[derive(Clone, Debug, PartialEq)]
        pub struct $name(pub $holds);

        impl Event for $name {
            const TOPIC: &'static str = topic::$topic;
            fn read(data: &Blob) -> Option<Self> {
                decode(&data.0).ok().map(Self)
            }
            fn write(&self) -> Blob {
                Blob(encode(&self.0))
            }
        }
    )*};
}

runs! {
    /// A game was started.
    GameStarted: GAME_STARTED of GameRun;
    /// A game was closed. Its last clips are saved by now.
    GameEnded: GAME_ENDED of GameRun;
    /// A match began: the add-on of its game says so with `publish`.
    MatchStarted: MATCH_STARTED of GameRun;
    /// A match is over.
    MatchEnded: MATCH_ENDED of GameRun;
    /// A source of a game this add-on brings delivered something.
    SourceSaid: FED of Fed;
}
