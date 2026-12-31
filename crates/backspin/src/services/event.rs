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
use backspin_contract::message::{FromAddon, GameRun, topic};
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

/// A clip was saved, by the key, by a game's moment, or by an add-on. After a crash, or when Backspin
/// was closed right then, the same clip may come a second time: what must happen once goes by its id.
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

macro_rules! own_turns {
    ($($(#[$doc:meta])* $name:ident: $topic:literal;)*) => {$(
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub struct $name;

        impl Event for $name {
            const TOPIC: &'static str = $topic;
            fn read(_: &Blob) -> Option<Self> {
                Some(Self)
            }
            fn write(&self) -> Blob {
                Blob::default()
            }
        }
    )*};
}

// Told by the SDK itself, never by the host.
own_turns! {
    /// This add-on starts: for a library that has something to do then; an add-on itself has
    /// [`crate::Addon::started`].
    Started: "own/started";
    /// The user changed a setting of this add-on: for one that starts work. A view that reads the
    /// settings is drawn again without it.
    SettingsChanged: "own/settings-changed";
    /// The user is about to open a clip's menu that has entries of this add-on which depend on the
    /// clip ([`crate::Setup::clip_entries`]), or came to the clip with the keyboard, where their
    /// keys work: for one that asks somebody whether what it knows still holds. The menu waits for
    /// nothing; what comes of it changes its entries.
    MenuAsked: "own/menu-asked";
}

/// What stands before the topics the SDK tells itself.
pub(crate) const OWN: &str = "own/";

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
}
