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
//!         webhook.ask_if_missing().await?;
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
//! | make a part with a state of its own | [`mod@component`] |
//! | open a dialog, or a window like the clip viewer | [`sheet`] |
//! | show long work | [`jobs`] |
//! | make a video, change sound | [`media`] |
//! | save clips, record | [`recorder`] |
//! | keep clips elsewhere | [`storage`] |
//! | read a game's files | [`files`] |
//! | draw over the picture | [`Setup::overlay`], [`input`]: the mouse and the keys of a clip, [`layer`]: what the user changes of it |
//! | let the user lay a picture over a clip | [`Setup::film`] |
//! | hear what happens | [`event`] |
//! | change a part of the app itself | [`area`]: beside it, around it or instead of it |
//! | stand together with what is alike, of any add-on | [`mod@group`]: a submenu, tabs, one button |
//! | open a place to other add-ons | [`mod@region`] |
//! | take values from other add-ons | [`mod@point`] |
//! | work with another add-on | [`mod@interface`] |
//! | test it | [`mod@test`]: `cargo test`, without the app |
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
pub mod area;
pub mod component;
mod error;
mod memo;
#[cfg(doctest)]
mod mistakes;
mod others;
#[doc(hidden)]
pub mod platform;
mod run;
mod services;
pub mod settings;
pub mod setup;
pub mod sheet;
pub mod state;
pub mod test;
pub mod view;
pub mod words;

// `#[interface]` writes `::backspin`, also for the interface this crate declares.
extern crate self as backspin;

use std::rc::Rc;

use backspin_contract::message::Level;

pub use backspin_contract as contract;
pub use backspin_contract::layer;
pub use backspin_macros::data;
pub use error::{Context, Error, Result};
pub use memo::Memo;
pub use others::{group, interface, point, region};
#[doc(hidden)]
pub use serde;
pub use services::{app, clips, event, files, http, input, jobs, media, recorder, storage, time};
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
pub fn spawn(work: impl Future<Output = Result> + 'static) -> Task {
    if run::only_reads("started work") {
        return Task(None);
    }
    let own = run::at_work();
    let what = if own.is_empty() { "background".to_owned() } else { own };
    Task(run::spawn(what, Some(Box::pin(work))))
}

/// Work that [`spawn`] started. It goes on when this is dropped.
///
/// What a button of a dialog starts, and another button or the end of the dialog stops:
///
/// ```ignore
/// #[derive(Default)]
/// struct SendDialog {
///     sending: State<Task>,
/// }
///
/// impl SendDialog {
///     fn send(&self) {
///         self.sending.set(spawn(upload(self.clip.clone())).while_shown());
///     }
///
///     fn stop(&self) {
///         self.sending.get().stop();
///     }
/// }
/// ```
#[derive(Clone, Debug, Default)]
pub struct Task(Option<u64>);

impl Task {
    /// Ends the work where it waits; what it holds is dropped, and it says nothing.
    pub fn stop(&self) {
        if let Some(id) = self.0 {
            run::cancel(id);
        }
    }

    /// The same work, which ends by itself as soon as the dialog or the component whose handler
    /// started it is not shown any more; what a handler of the add-on itself started, with the view it was
    /// started in.
    #[expect(clippy::return_self_not_must_use, reason = "it ends then whoever keeps this")]
    pub fn while_shown(self) -> Self {
        if self.0.is_some_and(|id| !run::ends_with_owner(id)) {
            warn("`while_shown` was called outside of a view: the work goes on");
        }
        self
    }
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

/// Everything an add-on usually needs: `use backspin::prelude::*;`.
pub mod prelude {
    pub use crate::action::{Carried, Moved, With};
    pub use crate::clips::{ClipExt, Fact, fact};
    pub use crate::component::{Binding, Component, Output, component};
    pub use crate::contract::clip::{
        Clip, ClipId, Moment, Origin, Span, Time, hours, millis, mins, secs,
    };
    pub use crate::contract::drawing::{Anchor, Color, Dot, Drawing, Face, Hue, Shape, Stroke};
    pub use crate::contract::message::GameRun;
    pub use crate::contract::op::{FaultKind, Media, Target, Track};
    pub use crate::contract::package::{Matter, Permission, Theme};
    pub use crate::contract::place::Badge;
    pub use crate::contract::view::{
        Align, BoardPart, Choice, Icon, Phrase, PickRow, Picture, Shows, Sizing, Space, Spot, Tone,
    };
    pub use crate::contract::view::{
        Amount, Axis, Column, Corners, Cursor, Curve, Dist, Ease, Fill, HandAt, Length, Letters,
        Pads, Phase, Scrolls, Side, Sides, Spread, Turn, Walk,
    };
    pub use crate::event::{
        ClipSaved, Event, GameEnded, GameStarted, MenuAsked, SettingsChanged, Started, event,
        publish,
    };
    pub use crate::group::{self, Group};
    pub use crate::interface::interface;
    pub use crate::point::{Gift, gifts, point};
    pub use crate::region::{Arrange, Part, Parts, added, original, region};
    pub use crate::settings::{Choices, Secret, Settings, change_settings, settings, settings_for};
    pub use crate::setup::{CardFace, Frame, Heading, Mark, OnWall, Setup, badge};
    pub use crate::sheet::{Sheet, Width};
    pub use crate::time::{Day, TimeExt, Weekday};
    pub use crate::view::{
        Alive, Area, Busy, CanDrop, Checked, Click, Clock, Condition, Dark, Disabled, DoubleClick,
        Drag, Dragged, DropOver, DropRefused, Empty, Flag, Focus, FocusSeen, FocusWithin, GameRuns,
        Hold, HostGone, Hover, Invalid, Key, LessMotion, Light, Mixed, Number, Open, Painted,
        Paints, Piece, Player, Pointer, PointerOver, Position, Press, Pressed, Read, ReadOnly,
        Reading, Release, Renaming, Roomed, Selected, SingleClick, Style, Unsent, Wheel,
        WindowBehind, Words, anywhere, clock, each, flag, high, kit, local, low, narrow, path,
        pickable, piece, place, point, pointer, pressable, range, scope, share, time_text,
        toggleable, value, walk, wide, within,
    };
    pub use crate::view::{
        Children, Entry, IntoView, Picked, Placed, Set, Shelf, View, asset, board, board_part,
        button, card, check, chip, clips as clip_grid, column, columns, display, divider, drawing,
        empty, entry, field, figure, figures, finder, flash, grid, heading, hour, icon, item,
        keyed_list, label, lead, letters, level, link, list, menu, message, meter, number, opener,
        options, phrase, pick_action, pick_choice, pick_row, picker, picture, player, progress, qr,
        rate, row, scroll, secret_field, section, segments, select, sentence, separator, setting,
        shelf, shown_count, sign, skeleton, slider, small, spacer, split, stack, stat, surface,
        switch, table, tabs, text, text_field, tick, title, toggle, tokens, wrap,
    };
    pub use crate::words::{Text, message, t, text};
    pub use crate::{
        Addon, Context, Error, Memo, Result, Saved, SavedMap, State, Task, app, area, bail, clips,
        data, files, http, info, inject, input, jobs, media, recorder, sheet, spawn, warn,
    };
}
