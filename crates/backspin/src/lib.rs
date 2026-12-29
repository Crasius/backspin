//! The SDK for Backspin add-ons.
//!
//! An add-on is one struct. `setup` says what it adds, plain methods do it, and the app draws it
//! with its own widgets.
//!
//! ```ignore
//! use backspin::prelude::*;
//!
//! /// Sends clips to a Discord channel.
//! #[derive(Default)]
//! struct Discord;
//!
//! /// What it knows about a clip; it stays with the clip.
//! #[fact]
//! struct Sent { at: Time }
//!
//! #[derive(Settings)]
//! struct Prefs {
//!     /// Webhook address
//!     /// Discord shows it under Channel settings, Integrations.
//!     webhook: Secret,
//! }
//!
//! impl Addon for Discord {
//!     fn setup(app: &mut Setup<Self>) {
//!         app.settings::<Prefs>();
//!         app.clip_menu("Send to Discord", Self::send).needs_video();
//!         app.card(Self::card);
//!         app.may_reach("discord.com", "to send the clip");
//!         app.may(Permission::SendClips, "when you pick Send to Discord");
//!     }
//! }
//!
//! impl Discord {
//!     async fn send(&self, clip: Clip) -> Result {
//!         let webhook = settings::<Prefs>().webhook;
//!         webhook.ask_once().await?;
//!         let job = jobs::start("Sending to Discord");
//!         http::post(&webhook).file("file", "clip.mp4", clip.video()).progress(&job).await?;
//!         clip.set_fact(&Sent { at: app::now() });
//!         Ok(())
//!     }
//!
//!     fn card(&self, clip: &Clip) -> Option<CardFace> {
//!         let _sent = clip.fact::<Sent>()?;
//!         Some(CardFace::new().badge(badge(Icon::EXPORT).hint("Sent to Discord")))
//!     }
//! }
//!
//! backspin::export!(Discord);
//! ```
//!
//! # What there is
//!
//! | You want to | Look at |
//! |---|---|
//! | add something somewhere | [`Setup`]: `app.` lists every place |
//! | build a view | [`view`]: `row`, `column`, `button`, `field`, `list` … |
//! | remember something | [`State`] while it runs, [`Saved`] and [`SavedMap`] for good, a [`clips::Fact`] with a clip |
//! | speak the user's language | [`words`]: `t!("key")` and a file per language |
//! | have settings | [`mod@settings`]: `#[derive(Settings)]` |
//! | find and change clips | [`clips`] |
//! | use the internet | [`http`] |
//! | ask, say or open something | [`app`] |
//! | say when something was | [`time`]: the user's own day and clock |
//! | open a dialog | [`sheet`] |
//! | show long work | [`jobs`] |
//! | make a video, change sound | [`media`] |
//! | save clips, record | [`recorder`] |
//! | keep clips elsewhere | [`storage`] |
//! | read a game's files | [`files`] |
//! | draw over the picture | [`Setup::overlay`], [`input`]: the mouse and the keys of a clip |
//! | hear what happens | [`event`] |
//! | work with another add-on | [`mod@interface`] |
//! | test it | [`test`]: `cargo test`, without the app |
//!
//! # Three rules
//!
//! 1. **A view only reads.** Change things in a handler. The app tells you when a view does more.
//! 2. **`?` is enough.** An error of a handler becomes one line for the user, the log has the rest.
//! 3. **What you hold, you hold.** A job, a recording, an offer ends when it is dropped, and
//!    everything ends with the add-on.

#![forbid(unsafe_op_in_unsafe_fn)]
#![expect(
    clippy::needless_pass_by_value,
    reason = "an add-on writes `.key(id)` and `publish(Saved { .. })` without a thought to borrows"
)]

pub mod action;
pub mod app;
pub mod clips;
mod error;
pub mod event;
pub mod files;
pub mod http;
pub mod input;
pub mod interface;
pub mod jobs;
pub mod media;
mod program;
pub mod recorder;
pub mod region;
mod run;
#[cfg(test)]
mod run_tests;
pub mod settings;
pub mod setup;
pub mod sheet;
pub mod state;
pub mod storage;
mod subject;
pub mod test;
pub mod time;
pub mod view;
#[cfg(target_arch = "wasm32")]
#[doc(hidden)]
pub mod wasm;
pub mod words;

// `#[interface]` writes `::backspin`, also for the interface this crate declares.
extern crate self as backspin;

use std::rc::Rc;

use backspin_contract::message::Level;

pub use backspin_contract as contract;
pub use backspin_macros::data;
pub use error::{Context, Error, Result};
#[doc(hidden)]
pub use serde;
pub use setup::Setup;
pub use state::{Saved, SavedMap, State};

/// An add-on: one struct, made once, that lives while the add-on is switched on.
pub trait Addon: Default + 'static {
    /// Says what it adds. It runs without an instance, also when the package is made, so it
    /// cannot depend on what the add-on knows.
    fn setup(app: &mut Setup<Self>);

    /// Runs once when it starts.
    fn started(&self) {}
}

/// The add-on's one instance of another struct, made at its first use: put what several parts
/// share into one, and its handlers work in every view.
///
/// ```ignore
/// #[derive(Default)]
/// struct Riot { matches: State<Vec<Match>> }
///
/// inject::<Riot>().matches.get()
/// ```
pub fn inject<T: Default + 'static>() -> Rc<T> {
    run::injected().unwrap_or_else(|| {
        let made = Rc::new(T::default());
        run::keep_instance(Rc::clone(&made));
        made
    })
}

/// Goes on with something in the background; its error lands in the log and as a line for the
/// user, like a handler's.
pub fn spawn(work: impl Future<Output = Result> + 'static) {
    if run::only_reads("started work") {
        return;
    }
    run::spawn("background", Some(Box::pin(work)));
}

/// The id of this add-on.
pub fn id() -> String {
    run::id()
}

/// A line in the log.
pub fn info(text: impl Into<String>) {
    run::log(Level::Info, text);
}

/// A line in the log that somebody should look at.
pub fn warn(text: impl Into<String>) {
    run::log(Level::Warning, text);
}

/// Makes the struct the add-on of this package.
#[macro_export]
macro_rules! export {
    ($addon:ty) => {
        /// For `backspin test` and the tests of this package.
        #[doc(hidden)]
        pub type TheAddon = $addon;

        #[cfg(target_arch = "wasm32")]
        const _: () = {
            #[unsafe(no_mangle)]
            extern "C" fn backspin_room(len: usize) -> *mut u8 {
                $crate::wasm::room(len)
            }

            #[unsafe(no_mangle)]
            extern "C" fn backspin_handle(len: usize) -> u64 {
                $crate::wasm::handle::<$addon>(env!("CARGO_PKG_NAME"), len)
            }
        };
    };
}

/// Everything an add-on usually needs: `use backspin::prelude::*;`.
pub mod prelude {
    pub use crate::action::{Carried, Moved, With};
    pub use crate::clips::{ClipExt, Fact, fact};
    pub use crate::contract::clip::{
        Clip, ClipId, Moment, Origin, Span, Time, hours, millis, mins, secs,
    };
    pub use crate::contract::drawing::{Anchor, Color, Dot, Drawing, Face, Shape, Stroke};
    pub use crate::contract::message::GameRun;
    pub use crate::contract::op::{FaultKind, Media, Target, Track};
    pub use crate::contract::package::{Permission, Theme};
    pub use crate::contract::place::Badge;
    pub use crate::contract::view::{
        Align, BoardPart, Choice, Icon, PickRow, Picture, Sizing, Space, Spot, Tone,
    };
    pub use crate::event::{
        ClipSaved, Event, GameEnded, GameStarted, SettingsChanged, Started, event, publish,
    };
    pub use crate::interface::interface;
    pub use crate::region::region;
    pub use crate::settings::{
        Choices, Secret, Settings, change_settings, settings, settings_for, settings_on,
    };
    pub use crate::setup::{CardFace, Frame, Heading, Mark, OnWall, Setup, badge};
    pub use crate::sheet::Sheet;
    pub use crate::time::{Day, TimeExt};
    pub use crate::view::{
        Children, Entry, IntoView, Picked, Placed, View, asset, board, board_part, button, card,
        check, chip, clips as clip_grid, column, display, divider, drawing, empty, entry, field,
        grid, heading, icon, item, keyed_list, label, letters, link, list, menu, number, pick_row,
        picker, picture, player, progress, qr, row, scroll, section, segments, select, separator,
        setting, skeleton, slider, small, spacer, split, stack, stat, submenu, switch, table, tabs,
        text, text_field, title, toggle, wrap,
    };
    pub use crate::words::{Text, t, text};
    pub use crate::{
        Addon, Context, Error, Result, Saved, SavedMap, State, app, bail, clips, data, files, http,
        info, inject, input, jobs, media, recorder, sheet, spawn, warn,
    };
}
