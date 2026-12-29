//! The layers add-ons draw over the picture.
//!
//! An add-on paints a layer ahead of time, one [`Drawing`] per frame, and never while the app draws:
//!
//! - **While the clip plays** the stage asks for stretches of [`STRETCH`] frames: the one the
//!   position is in and the next [`AHEAD`] in the direction it plays. A stretch starts at a multiple
//!   of its length, so the same ones are asked for on every pass through the clip.
//! - **While it stands** it asks for the one frame the player is at, so while the pointer scrubs the
//!   layer comes with the picture that is decoded. It is one view that moves (`ui_view::places`):
//!   frames the pointer has left are not painted any more.
//! - **Until an answer is there** the last drawing stays: a layer never blinks. A clip starts with
//!   none.
//! - **Only what the user switched on** is asked for and drawn ([`super::choice`]).
//! - **The add-on paints for one size** ([`crate::logic::layers`]), whatever the window: sizing the
//!   window or the layer asks for nothing again.
//! - **The app moves it.** A drawing as large as the picture covers it. A smaller one stands where the
//!   add-on said ([`Contribution::stands`]) until the user moves or sizes it (`ui_overlay::layer`),
//!   where it also lands on the edges of another layer; the app keeps that place for all clips
//!   ([`super::Editor::layer_places`]).
//! - What a layer draws in the theme's colours has those that read on a picture
//!   (`ui_theme::theme::on_picture`).
//!
//! [`Contribution::stands`]: backspin_contract::place::Contribution::stands

use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use backspin_contract::clip::ClipId;
use backspin_contract::drawing::Drawing;
use backspin_contract::place::Content;
use bsp_model::clip::overlay::Place;
use bsp_model::settings::LayerSettings;
use bsp_model::time::TimeSpan;
use egui::{Id, Rect, Ui};
use ui_overlay::layer::Layer;
use ui_overlay::rules;
use ui_player::{PlayerState, Rate};
use ui_view::drawing::{self, Ink};
use ui_view::{Added, Places};

use super::act::Intent;
use super::adds::{Name, name_of};
use super::session::Session;
use super::video::Frame;
use super::{Shows, Stage, choice};
use crate::logic::keys::Command;
use crate::logic::layers::{STRETCH, Steps, size_for, stand};

/// The stretches asked for beyond the one that plays.
const AHEAD: u64 = 2;

/// What the stage keeps of the layers.
#[derive(Default)]
pub(super) struct Layers {
    /// Where the user put them.
    pub places: BTreeMap<Name, Place>,
    /// The layers that can stand over the open clip (`super::choice::over`).
    pub over: Vec<Rc<Added>>,
    held: HashMap<Name, Held>,
}

#[derive(Default)]
struct Held {
    layer: Layer,
    /// The drawing on the screen: the clip it is of, the answer it came in and which one it is.
    last: Option<(ClipId, Rc<Content>, usize)>,
    /// Where it stood in the frame `at` of the window, when it is smaller than the picture.
    stood: Option<(u64, Rect)>,
}

impl Layers {
    /// Whether one of them stands over the clip of `session` now; `None` where there are none.
    pub fn is_over(&self, session: &Session, defaults: &LayerSettings) -> Option<bool> {
        let shown = choice::shown(session, defaults);
        let mut over = self.over.iter();
        (!self.over.is_empty())
            .then(|| over.any(|own| shown.shows(&own.addon, &own.contribution.id)))
    }

    /// Puts a layer that is being dragged back; whether one was.
    pub fn escape(&mut self) -> bool {
        for (name, held) in &mut self.held {
            if let Some(before) = held.layer.give_up() {
                self.places.insert(name.clone(), before);
                return true;
            }
        }
        false
    }
}

/// A stretch of frames to ask for: its first and how many.
type Stretch = (u64, u32);

/// The stretches to ask for while `shown` is on the screen and the player is at `position`, the
/// one that holds `shown` first (module doc).
fn wanted(shown: u64, position: u64, rate: Rate, last: u64) -> Vec<Stretch> {
    if rate == Rate::Paused {
        return vec![(position, 1)];
    }
    let length = u64::from(STRETCH);
    let this = shown / length;
    let is_back = rate.is_backward();
    let next =
        (1..=AHEAD).filter_map(|by| if is_back { this.checked_sub(by) } else { Some(this + by) });
    let all = std::iter::once(this).chain(next).map(|own| own * length);
    all.filter(|first| *first <= last).map(|first| (first, STRETCH)).collect()
}

/// What one frame of the stage asks every layer for.
struct Ask {
    clip: ClipId,
    size: [u32; 2],
    steps: Steps,
    /// The frame on the screen.
    shown: u64,
    stretches: Vec<Stretch>,
}

impl Ask {
    fn of(stage: &Stage<'_>) -> Self {
        let sidecar = &stage.session.entry.sidecar;
        let steps = Steps::of(sidecar.video.frame_rate);
        let shown = steps.at(time_shown(stage.player));
        let position = steps.at(stage.player.position());
        let last = steps.at(sidecar.duration);
        Self {
            clip: ClipId(stage.session.entry.id.as_u128()),
            size: size_for((sidecar.video.width, sidecar.video.height)),
            steps,
            shown,
            stretches: wanted(shown, position, stage.player.rate(), last),
        }
    }

    /// Asks `added` for all of it; the answer that holds the frame on the screen, and where.
    fn put(&self, places: &Places, added: &Added) -> Option<(Rc<Content>, usize)> {
        let mut now = None;
        for &(first, count) in &self.stretches {
            let about = self.steps.about(self.clip, self.size, (first, count));
            let content = places.show(added, about);
            // The newest that came of the one frame that moves.
            let shown = if count == 1 { first } else { self.shown };
            let at = shown.checked_sub(first).filter(|at| *at < u64::from(count));
            if let (Some(content), Some(at)) = (content, at.and_then(|at| usize::try_from(at).ok()))
            {
                now = now.or(Some((content, at)));
            }
        }
        now
    }
}

/// The time on screen: the frame shown, else the player's position.
fn time_shown(player: &ui_player::Player) -> TimeSpan {
    player.shown().map_or_else(|| player.position(), |shown| shown.at)
}

/// The clip's picture as it is fitted into `room`; `None` while it has no size.
fn picture_in(stage: &Stage<'_>, room: Rect) -> Option<Rect> {
    let video = &stage.session.entry.sidecar.video;
    let picture = ui_player::fit(room, video.width.max(1), video.height.max(1));
    (picture.width() >= 1.0 && picture.height() >= 1.0).then_some(picture)
}

/// Draws the layers over the picture in `room` and takes what the user does to them.
pub(super) fn show(ui: &mut Ui, stage: &mut Stage<'_>, room: Rect, frame: Frame) {
    let Some(places) = stage.painter.as_ref().map(|painter| painter.places) else { return };
    let shown = choice::shown(stage.session, stage.layer_defaults);
    let over = stage.layers.over.iter();
    let all: Vec<_> =
        over.filter(|own| shown.shows(&own.addon, &own.contribution.id)).cloned().collect();
    if all.is_empty() || stage.session.shows == Shows::Nothing {
        return;
    }
    let is_live = frame == Frame::Panel;
    let Some(picture) = picture_in(stage, room) else { return };
    let ask = Ask::of(stage);
    for added in all {
        let name = name_of(&added);
        let held = stage.layers.held.entry(name.clone()).or_default();
        if let Some((content, at)) = ask.put(places, &added) {
            held.last = Some((ask.clip, content, at));
        }
        let Some((_, content, at)) = held.last.as_ref().filter(|last| last.0 == ask.clip) else {
            held.last = None;
            continue;
        };
        let content = Rc::clone(content);
        let Content::Frames(frames) = &*content else { continue };
        // The add-on may answer with fewer frames: nothing stands in the missing ones.
        let Some(drawing) = frames.get(*at).filter(|drawing| !drawing.shapes.is_empty()) else {
            continue;
        };
        let rect = put(ui, stage, (&added, &name, drawing), ask.size, (picture, is_live));
        let Some(painter) = stage.painter.as_mut() else { return };
        let palette = ui_theme::theme::on_picture(ui.ctx());
        let mut ink =
            Ink { palette: &palette, addon: &added.addon, pictures: &mut *painter.pictures };
        drawing::paint(&ui.painter_at(room.intersect(picture)), rect, drawing, &mut ink);
    }
}

/// Where the layer stands on `picture` this frame, moved by the user while the stage `is_live`.
fn put(
    ui: &mut Ui,
    stage: &mut Stage<'_>,
    (added, name, drawing): (&Added, &Name, &Drawing),
    size: [u32; 2],
    (picture, is_live): (Rect, bool),
) -> Rect {
    let kept = stage.layers.places.get(name).copied();
    let Some((place, extent)) = stand((&added.contribution, drawing), size, kept, picture) else {
        return picture;
    };
    if !is_live {
        return rules::part_rect(place, extent, picture);
    }
    let id = Id::unique(("layer", name));
    stage.sliders.push(id);
    let title = choice::title_of(added);
    let (now, pass) = (stage.tick.now, stage.tick.pass);
    let beside = stage.layers.held.iter().filter(|(own, _)| *own != name);
    let other = beside.filter_map(|(_, held)| held.stood).find(|(at, _)| at + 1 >= pass);
    let other = other.map(|(_, rect)| rect);
    let Some(held) = stage.layers.held.get_mut(name) else { return Rect::NOTHING };
    let (after, response) =
        held.layer.handle(ui, (id, title), (place, extent), (picture, other), now);
    let rect = rules::part_rect(after, extent, picture);
    held.stood = Some((pass, rect));
    if after != place {
        stage.layers.places.insert(name.clone(), after);
    }
    if response.double_clicked() {
        stage.intents.push(Intent::Fullscreen);
    }
    let can_play = !matches!(stage.player.state(), PlayerState::Failed(_) | PlayerState::Loading);
    if response.clicked() && can_play {
        stage.intents.push(Intent::Key(Command::TogglePlay));
    }
    rect
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clip_that_plays_asks_for_the_stretch_it_is_in_and_the_next_ones() {
        assert_eq!(wanted(47, 47, Rate::Forward1, 600), [(30, 30), (60, 30), (90, 30)]);
        assert_eq!(wanted(47, 47, Rate::Back2, 600), [(30, 30), (0, 30)], "none before the start");
        assert_eq!(
            wanted(580, 580, Rate::Forward1, 600),
            [(570, 30), (600, 30)],
            "nor past the end"
        );
    }

    #[test]
    fn a_clip_that_stands_asks_for_the_frame_it_is_at_or_on_its_way_to() {
        assert_eq!(wanted(47, 47, Rate::Paused, 600), [(47, 1)]);
        assert_eq!(wanted(47, 210, Rate::Paused, 600), [(210, 1)]);
    }
}
