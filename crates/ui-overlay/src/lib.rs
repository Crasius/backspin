//! The input overlay's editing, one implementation for the two places that edit an overlay: the
//! clip editor (`ui-editor`, on a clip's picture) and the settings (`ui-settings`, the overlay
//! editor for all games and on a game's page, on a 16:9 picture that plays the [`demo`] track).
//!
//! - **One canvas** ([`canvas`]): the picture with the mouse pad and the keyboard on it ([`pad`],
//!   [`keys`]), each moved and sized the same way ([`part`]); the keys are a group with a stage of
//!   their own, where the same picture zooms ([`view`]) until the shown caps are large and they
//!   are moved, sized, picked and hidden ([`arrange`]). Behind the parts for all games stands a
//!   drawn sample scene ([`scene`]).
//! - **Stages as tabs**: Layout, Keys and, in the settings, Background are always in view as a tab
//!   row ([`tray`], the editor's inspector); the stage is kept in [`Editing`] and a tab, a
//!   double-click or Enter on the keys changes it ([`Editing::set_stage`]).
//! - **The inspector** ([`panel`]): the selected part's values in sections, every row a value of
//!   the overlay, and on top the picked key's own rows; the editor's inspector and the settings'
//!   card draw it. **The tray** ([`tray`]) under the settings' picture lists the parts, and
//!   inside the keys picks which keys show.
//! - **Whose overlay** is the caller's ([`Target`]): the clip's own, a game's or the default for
//!   all games. Every change goes through it, and a drag keeps what it was before so Escape puts
//!   it back ([`escape`]); the line that says whether it follows another look is [`whose`].
//! - **What a caller keeps** between frames is [`Editing`]: the drags, the selected part, the
//!   canvas's stage and view and the drawn meshes. Saving is the caller's: the editor writes the
//!   clip's sidecar and tells the app the defaults, the settings commit the page's draft; both
//!   wait for the pointer to come up, so a drag saves once. Nothing waits for a Done: a change
//!   applies at once, and taking it back is [`history`]'s Undo.
//! - The rules of places, sizes and whose overlay a clip shows are pure ([`rules`]), and so are
//!   the snap lines a dragged part lands on ([`snap`]) and the zoom ([`view`]).

pub mod arrange;
pub mod canvas;
pub mod demo;
pub mod history;
pub mod keys;
pub mod layer;
pub mod pad;
pub mod panel;
pub mod part;
pub mod rules;
pub mod scene;
pub mod snap;
pub mod tray;
pub mod view;
pub mod whose;

bsp_i18n::catalog!("en", "de", "es");

#[cfg(test)]
mod language_tests;

use std::io;

use bsp_i18n::t;
use bsp_input::file::{ChunkIndex, Overview, ReadError};
use bsp_input::look::HISTORY_MS;
use bsp_model::clip::InputOverlay;
use bsp_model::clip::overlay::{CapKey, CapPreset, KeySet, KeysPart, KeysStyle, Place};
use egui::{Id, Vec2};

use rules::Corner;

/// A part of the overlay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Mouse,
    Keys,
}

impl Part {
    pub const fn index(self) -> usize {
        match self {
            Self::Mouse => 0,
            Self::Keys => 1,
        }
    }

    /// What the user reads of it: the inspector's title, the tray's tile and its tag.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Mouse => t!("part.mouse"),
            Self::Keys => t!("part.keys"),
        }
    }

    /// Where the part stands in `overlay`.
    pub fn place_mut(self, overlay: &mut InputOverlay) -> &mut Place {
        match self {
            Self::Mouse => &mut overlay.mouse.place,
            Self::Keys => &mut overlay.keys.place,
        }
    }
}

/// The overlay a place edits (crate doc, Whose overlay).
pub trait Target {
    /// What the overlays were before a drag, for Escape to put back.
    type Before: Clone;

    /// The overlay the parts and the rows show.
    fn overlay(&self) -> &InputOverlay;

    /// Makes `overlay` the one edited, wherever it goes.
    fn set(&mut self, overlay: InputOverlay);

    fn before(&self) -> Self::Before;

    fn restore(&mut self, before: Self::Before);

    /// Changes the overlay edited as the user asked.
    fn change(&mut self, change: impl FnOnce(&mut InputOverlay))
    where
        Self: Sized,
    {
        let mut overlay = self.overlay().clone();
        change(&mut overlay);
        self.set(overlay);
    }
}

/// What a press on a part holds while the pointer is down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Grip {
    /// The part, held this far from its centre.
    Move(Vec2),
    /// The handle on this corner.
    Size(Corner),
}

/// A drag of a part.
#[derive(Clone, Debug)]
pub struct PartDrag<B> {
    pub part: Part,
    pub grip: Grip,
    pub before: B,
}

/// What a place keeps of its overlay editing between frames (crate doc); `B` is its target's
/// [`Target::Before`].
pub struct Editing<B> {
    pub drag: Option<PartDrag<B>>,
    /// The input time since which the pointer rests on each part (UI-05).
    pub rest: [Option<f64>; 2],
    /// The part selected, which the inspector shows; `None` while the editor's inspector is
    /// closed.
    pub selected: Option<Part>,
    /// The canvas: its stage and its view ([`canvas`]).
    pub canvas: canvas::Canvas,
    /// The cap picked inside the keys, and its label as the field holds it.
    pub picked: Option<CapKey>,
    pub label: String,
    /// A drag of a cap inside the keys, the cap under the pointer on the last frame, and
    /// whether the last drop was refused (`arrange`, No overlap).
    pub cap_drag: Option<arrange::CapDrag>,
    pub hovered: Option<CapKey>,
    pub refused: bool,
    pub pad: pad::Drawn,
    pub keys: keys::Drawn,
    pub texts: panel::Texts,
}

impl<B> Default for Editing<B> {
    fn default() -> Self {
        Self {
            drag: None,
            rest: [None; 2],
            selected: None,
            canvas: canvas::Canvas::default(),
            picked: None,
            label: String::new(),
            cap_drag: None,
            hovered: None,
            refused: false,
            pad: pad::Drawn::default(),
            keys: keys::Drawn::default(),
            texts: panel::Texts::default(),
        }
    }
}

impl<B> Editing<B> {
    /// Closes the inspector: no part selected, the canvas back at Layout and at Fit at once.
    pub fn close(&mut self) {
        self.selected = None;
        self.drag = None;
        self.step_out();
        self.canvas.camera.set(view::View::FIT);
        self.canvas.is_sheet_open = false;
    }

    /// Selects `part`, as a click on it or on its tile does; the stage stays.
    pub fn select(&mut self, part: Part) {
        self.selected = Some(part);
    }

    /// The stage the canvas and the tray show.
    pub fn stage(&self) -> canvas::Stage {
        self.canvas.stage
    }

    /// Whether the canvas is inside the keys.
    pub fn is_in_keys(&self) -> bool {
        self.canvas.stage == canvas::Stage::Keys
    }

    /// Goes to `stage`, as its tab does: Keys steps into the keys, Layout and Background step out
    /// of them to Fit with what changed kept.
    pub fn set_stage(&mut self, stage: canvas::Stage) {
        if stage == self.canvas.stage {
            return;
        }
        match stage {
            canvas::Stage::Keys => self.step_in(),
            canvas::Stage::Layout | canvas::Stage::Background => {
                self.step_out();
                self.canvas.stage = stage;
            }
        }
    }

    /// Steps into the keys (crate doc, Stages as tabs): the keys selected, the view framing them.
    pub fn step_in(&mut self) {
        self.leave_keys();
        self.selected = Some(Part::Keys);
        let canvas = &mut self.canvas;
        canvas.stage = canvas::Stage::Keys;
        canvas.visit();
        let fit = canvas.fit.unwrap_or(egui::Rect::ZERO);
        let to = match (canvas.fit, canvas.room, canvas.keys_at_fit) {
            (Some(fit), Some(room), Some((keys, unit))) => {
                view::View::framing(fit, room, (keys, unit * canvas::STEP_MARGIN_KEYS), unit)
            }
            _ => view::View::FIT,
        };
        canvas.camera.go(to, None, fit, 0.0);
    }

    /// Goes back to Layout at Fit; what changed stays.
    pub fn step_out(&mut self) {
        self.leave_keys();
        if self.canvas.stage == canvas::Stage::Keys {
            self.canvas.visit();
        }
        self.canvas.stage = canvas::Stage::Layout;
        self.canvas.fit_view();
    }

    /// Forgets what is in progress inside the keys.
    fn leave_keys(&mut self) {
        self.picked = None;
        self.label.clear();
        self.cap_drag = None;
        self.hovered = None;
        self.refused = false;
    }
}

/// The track the parts are drawn from: what one pass over it found and the loaded span.
#[derive(Clone, Copy)]
pub struct Source<'a> {
    pub overview: &'a Overview,
    /// The loaded span; empty before the first one arrives.
    pub span: &'a bsp_input::Track,
    /// Counts the spans that arrived: what is drawn from one is drawn again from the next.
    pub spans: u64,
}

impl<'a> Source<'a> {
    /// The loaded span when it holds what the parts at `at_ms` of track time are drawn from.
    pub fn span_at(&self, at_ms: u32) -> Option<&'a bsp_input::Track> {
        let from = at_ms.saturating_sub(HISTORY_MS);
        (self.span.start_ms <= from && at_ms < self.span.end_ms).then_some(self.span)
    }
}

/// A whole track read from the bytes of its companion file, as the [`demo`] and the tests hold
/// it.
pub struct Loaded {
    overview: Overview,
    span: bsp_input::Track,
}

impl Loaded {
    /// The track in `bytes`; the overview covers `video_ms` behind the file's lead.
    pub fn of_bytes(bytes: &[u8], video_ms: u32) -> Result<Self, ReadError> {
        let mut src = io::Cursor::new(bytes);
        let index = ChunkIndex::scan(&mut src)?;
        let lead_ms = index.header().lead_ms;
        let span_ms = (lead_ms, lead_ms.saturating_add(video_ms));
        let overview = Overview::scan(&index, &mut src, span_ms, OVERVIEW_STEPS)?;
        let mut span = bsp_input::Track::default();
        index.load(&mut src, 0, index.end_ms(), &mut span)?;
        Ok(Self { overview, span })
    }

    pub fn source(&self) -> Source<'_> {
        Source { overview: &self.overview, span: &self.span, spans: 1 }
    }
}

/// The overview's steps of a [`Loaded`] track: none of its uses draws a lane (ours).
const OVERVIEW_STEPS: usize = 1;

/// What the editing borrows for a frame: whose overlay, what is in progress, the track at its
/// time, the frame's sliders (the caller keeps the arrows from its own keys while one has the
/// focus) and the input time.
pub struct Ctx<'a, T: Target> {
    pub target: T,
    pub edit: &'a mut Editing<T::Before>,
    /// `None` while the track is not read.
    pub source: Option<Source<'a>>,
    /// The track time drawn.
    pub at_ms: u32,
    pub sliders: &'a mut Vec<Id>,
    pub now: f64,
    /// The keys the capture set holds (the game's "Keys to record"), for the caps and the key
    /// picker to mark the others; `None` marks none.
    pub recorded: Option<KeySet>,
}

impl<T: Target> Ctx<'_, T> {
    /// The keyboard part without its caps, as the rows and the picture read it.
    pub fn keys_view(&self) -> KeysView {
        KeysView::of(&self.target.overlay().keys)
    }

    /// The other part's box on `picture` while it shows: what a drag of `part` snaps to.
    pub(crate) fn other_rect(&self, part: Part, picture: egui::Rect) -> Option<egui::Rect> {
        let overlay = self.target.overlay();
        match part {
            Part::Keys => overlay.mouse.on.then(|| rules::pad_rect(overlay.mouse.place, picture)),
            Part::Mouse => {
                let layout = &self.edit.keys.layout;
                let extent = rules::Extent::keys(layout.width, layout.height);
                let shows = overlay.keys.on && !layout.caps.is_empty();
                shows.then(|| rules::part_rect(overlay.keys.place, extent, picture))
            }
        }
    }

    /// The overlays as they are, for a drag to go back to.
    pub(crate) fn before(&self) -> T::Before {
        self.target.before()
    }
}

/// The keyboard part without its caps: what the rows and the picture read each frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeysView {
    pub on: bool,
    pub place: Place,
    pub style: KeysStyle,
    pub preset: CapPreset,
    /// The user chose the shown caps themselves ("Custom" in the Layout row).
    pub is_custom: bool,
}

impl KeysView {
    pub fn of(keys: &KeysPart) -> Self {
        Self {
            on: keys.on,
            place: keys.place,
            style: keys.style,
            preset: keys.preset,
            is_custom: keys.caps.is_some(),
        }
    }
}

/// Escape, one step back and never a loss: closes the shortcut sheet or gives a drag up (a cap's
/// too), else goes back to Layout from another stage, else back to Fit; whether it did one of them.
/// Leaving the page or closing the inspector after that is the caller's.
pub fn escape<T: Target>(edit: &mut Editing<T::Before>, target: &mut T) -> bool {
    if std::mem::take(&mut edit.canvas.is_sheet_open) {
        return true;
    }
    if let Some(before) = edit.drag.take().map(|drag| drag.before) {
        target.restore(before);
        return true;
    }
    if edit.cap_drag.take().is_some() {
        return true;
    }
    if edit.stage() != canvas::Stage::Layout {
        edit.step_out();
        return true;
    }
    if !edit.canvas.camera.aim().is_fit() {
        edit.canvas.fit_view();
        return true;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::Stage;

    /// A target over one overlay, for the ladder.
    struct One(InputOverlay);

    impl Target for One {
        type Before = InputOverlay;

        fn overlay(&self) -> &InputOverlay {
            &self.0
        }

        fn set(&mut self, overlay: InputOverlay) {
            self.0 = overlay;
        }

        fn before(&self) -> InputOverlay {
            self.0.clone()
        }

        fn restore(&mut self, before: InputOverlay) {
            self.0 = before;
        }
    }

    /// Escape's rungs in order: the sheet or a drag, then back to Layout from Keys or Background,
    /// then Fit, then nothing left for it: the caller leaves.
    #[test]
    fn escape_goes_one_step_back_per_press() {
        let mut target = One(InputOverlay::default());
        let mut edit: Editing<InputOverlay> = Editing::default();
        edit.set_stage(Stage::Keys);
        edit.canvas.is_sheet_open = true;
        let before = target.before();
        target.change(|overlay| overlay.mouse.on = !overlay.mouse.on);
        let grip = Grip::Move(Vec2::ZERO);
        edit.drag = Some(PartDrag { part: Part::Mouse, grip, before });

        assert!(escape(&mut edit, &mut target), "the sheet");
        assert!(!edit.canvas.is_sheet_open);
        assert!(escape(&mut edit, &mut target), "the drag");
        assert_eq!(target.0, InputOverlay::default(), "the drag is given up");
        assert_eq!(edit.stage(), Stage::Keys, "the drag's rung keeps the stage");
        assert!(escape(&mut edit, &mut target), "the keys");
        assert_eq!(edit.stage(), Stage::Layout);

        edit.set_stage(Stage::Background);
        assert!(escape(&mut edit, &mut target), "the background");
        assert_eq!(edit.stage(), Stage::Layout);

        edit.canvas.camera.set(view::View { zoom: 2.0, ..view::View::FIT });
        assert!(escape(&mut edit, &mut target), "the zoom");
        assert!(edit.canvas.camera.aim().is_fit());
        assert!(!escape(&mut edit, &mut target), "nothing left: the caller leaves");
    }

    /// A click on the Mouse tile or the pad inside the keys selects it and stays in the keys.
    #[test]
    fn selecting_a_part_keeps_the_stage() {
        let mut edit: Editing<InputOverlay> = Editing::default();
        edit.set_stage(Stage::Keys);
        edit.select(Part::Mouse);
        assert_eq!((edit.stage(), edit.selected), (Stage::Keys, Some(Part::Mouse)));
        edit.set_stage(Stage::Layout);
        assert_eq!(edit.selected, Some(Part::Mouse));
    }
}
