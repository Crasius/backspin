//! The layers add-ons draw over the picture.
//!
//! An add-on paints a layer ahead of time, one [`Drawing`] per frame, and never while the app draws:
//!
//! - **While the clip plays** the stage asks for stretches of [`STRETCH`] frames: the one the
//!   position is in and the next [`AHEAD`] in the direction it plays. A stretch starts at a multiple
//!   of its length, so the same ones are asked for on every pass through the clip.
//! - **While it stands** it asks for the one frame on the screen, and while the pointer scrubs also
//!   for the one the player decodes, so that the layer comes with the picture.
//! - **Until an answer is there** the last drawing stays: a layer never blinks. A clip starts with
//!   none.
//! - **The add-on paints for one size.** A layer is asked for on a picture [`HIGH`] points high,
//!   whatever the window: sizing the window or the layer asks for nothing again.
//! - **The app moves it.** A drawing as large as the picture covers it. A smaller one stands where the
//!   add-on said ([`Contribution::stands`]) until the user moves or sizes it like the mouse pad
//!   (`ui_overlay::layer`); the app keeps that place for all clips ([`super::Editor::layer_places`]).
//!   While the overlay's inspector is open the layers only show.
//! - What a layer draws in the theme's colours has those that read on a picture
//!   (`ui_theme::theme::on_picture`).
//!
//! [`Contribution::stands`]: backspin_contract::place::Contribution::stands

use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use backspin_contract::clip::{ClipId, Span};
use backspin_contract::drawing::Drawing;
use backspin_contract::link::About;
use backspin_contract::place::{Content, Place as At};
use bsp_model::clip::overlay::Place;
use bsp_model::time::TimeSpan;
use bsp_model::units::FrameRate;
use egui::{Id, Rect, Ui, Vec2, vec2};
use ui_overlay::layer::Layer;
use ui_overlay::rules::{self, Extent};
use ui_player::{PlayerState, Rate};
use ui_view::drawing::{self, Ink};
use ui_view::{Added, Places};

use super::act::Intent;
use super::adds::{Name, name_of};
use super::video::Frame;
use super::{Shows, Stage, overlay};
use crate::logic::keys::Command;

/// The height of the picture a layer is painted for, in its points.
const HIGH: f32 = 1080.0;
/// The frames of a stretch asked for while the clip plays: half a second at the most frames.
const STRETCH: u32 = 30;
/// The stretches asked for beyond the one that plays.
const AHEAD: u64 = 2;
/// The most frames of a layer per second; a faster clip shows each for two of its own or more.
const MOST_FRAMES: u32 = 60;

/// What the stage keeps of the layers.
#[derive(Default)]
pub(super) struct Layers {
    /// Where the user put them.
    pub places: BTreeMap<Name, Place>,
    held: HashMap<Name, Held>,
}

#[derive(Default)]
struct Held {
    layer: Layer,
    /// The drawing on the screen: the clip it is of, the answer it came in and which one it is.
    last: Option<(ClipId, Rc<Content>, usize)>,
}

impl Layers {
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

/// The frames of a layer, counted from the clip's start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Steps {
    /// The length of one, in microseconds.
    us: u32,
}

impl Steps {
    /// Those for a clip of `rate`: its own frames, or every second, third.. of a faster one.
    fn of(rate: FrameRate) -> Self {
        let every = rate.rounded().div_ceil(MOST_FRAMES).max(1);
        let us = rate.frame_duration().as_hns() / 10 * i64::from(every);
        let us = u32::try_from(us).ok().filter(|us| *us > 0);
        Self { us: us.unwrap_or(1_000_000 / MOST_FRAMES) }
    }

    /// The frame on the screen at `at`. A quarter of a frame early still counts: a clip's times
    /// are rounded.
    fn at(self, at: TimeSpan) -> u64 {
        let us = u64::try_from(at.as_hns() / 10).unwrap_or(0);
        (us + u64::from(self.us / 4)) / u64::from(self.us)
    }

    fn time(self, frame: u64) -> Span {
        Span(i64::try_from(frame * u64::from(self.us) / 1000).unwrap_or(i64::MAX))
    }
}

/// A stretch of frames to ask for: its first and how many.
type Stretch = (u64, u32);

/// The stretches to ask for while `shown` is on the screen and the player is at `position`, the
/// one that holds `shown` first (module doc).
fn wanted(shown: u64, position: u64, rate: Rate, last: u64) -> Vec<Stretch> {
    if rate == Rate::Paused {
        let mut one = vec![(shown, 1)];
        if position != shown {
            one.push((position, 1));
        }
        return one;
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
        let shown = steps.at(overlay::time_shown(stage.player));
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
            let about = About::Frames {
                clip: self.clip,
                size: self.size,
                from: self.steps.time(first),
                step_us: self.steps.us,
                count,
            };
            let content = places.show(added, about);
            let at = self.shown.checked_sub(first).filter(|at| *at < u64::from(count));
            if let (Some(content), Some(at)) = (content, at.and_then(|at| usize::try_from(at).ok()))
            {
                now = now.or(Some((content, at)));
            }
        }
        now
    }
}

/// The size a layer is painted for on a picture of `width` by `height` pixels (module doc).
fn size_for((width, height): (u32, u32)) -> [u32; 2] {
    let aspect = f64::from(width.max(1)) / f64::from(height.max(1));
    let across = (f64::from(HIGH) * aspect).round().clamp(1.0, 16_384.0);
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped above")]
    let size = [across as u32, HIGH as u32];
    size
}

/// Draws the layers over the picture in `room` and takes what the user does to them.
pub(super) fn show(ui: &mut Ui, stage: &mut Stage<'_>, room: Rect, frame: Frame) {
    if stage.session.shows == Shows::Nothing {
        return;
    }
    let Some(places) = stage.painter.as_ref().map(|painter| painter.places) else { return };
    let game = stage.session.entry.sidecar.game.as_str();
    let all = places.at(&At::Overlay, Some(game));
    if all.is_empty() {
        return;
    }
    let zoomed = overlay::frame_in(stage, ui, room, frame);
    let is_live = frame == Frame::Panel && zoomed.is_none();
    let Some(picture) = zoomed.or_else(|| overlay::picture_in(stage, room)) else { return };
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
        let rect = stand(ui, stage, (&added, &name, drawing), ask.size, (picture, is_live));
        let Some(painter) = stage.painter.as_mut() else { return };
        let palette = ui_theme::theme::on_picture(ui.ctx());
        let mut ink =
            Ink { palette: &palette, addon: &added.addon, pictures: &mut *painter.pictures };
        drawing::paint(&ui.painter_at(room.intersect(picture)), rect, drawing, &mut ink);
    }
}

/// Where the layer stands on `picture` this frame, moved by the user while the stage `is_live`.
fn stand(
    ui: &mut Ui,
    stage: &mut Stage<'_>,
    (added, name, drawing): (&Added, &Name, &Drawing),
    size: [u32; 2],
    (picture, is_live): (Rect, bool),
) -> Rect {
    let own = Vec2::from(drawing.size);
    #[expect(clippy::cast_precision_loss, reason = "at most 16,384")]
    let whole = vec2(size[0] as f32, size[1] as f32);
    if own.x >= whole.x && own.y >= whole.y {
        return picture;
    }
    let extent = Extent::layer(own, whole);
    let stands = added.contribution.stands.unwrap_or([0.5, 0.5]);
    let kept = stage.layers.places.get(name).copied();
    let place = kept.unwrap_or_else(|| rules::standing(stands, extent, picture));
    if !is_live {
        return rules::part_rect(place, extent, picture);
    }
    let id = Id::unique(("layer", name));
    stage.sliders.push(id);
    let title = match added.contribution.title.as_str() {
        "" => added.addon_name.as_str(),
        title => title,
    };
    let Some(held) = stage.layers.held.get_mut(name) else { return Rect::NOTHING };
    let now = stage.tick.now;
    let (after, response) = held.layer.handle(ui, (id, title), (place, extent), picture, now);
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
    rules::part_rect(after, extent, picture)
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
    fn a_clip_that_stands_asks_for_its_frame_and_for_the_one_on_its_way() {
        assert_eq!(wanted(47, 47, Rate::Paused, 600), [(47, 1)]);
        assert_eq!(wanted(47, 210, Rate::Paused, 600), [(47, 1), (210, 1)]);
    }

    #[test]
    fn a_layers_frames_are_the_clips_or_every_second_one_of_a_faster_clip() {
        assert_eq!(Steps::of(FrameRate::fps(60)).us, 16_666);
        assert_eq!(Steps::of(FrameRate::fps(144)).us, 20_832, "48 a second");
        assert_eq!(Steps::of(FrameRate::new(0, 0)).us, 16_666);
        let steps = Steps::of(FrameRate::fps(60));
        // The times of a 60 fps clip, rounded down and up.
        for (frame, hns) in [(1, 166_666), (1, 166_667), (59, 9_833_333), (6000, 1_000_000_000)] {
            assert_eq!(steps.at(TimeSpan::from_hns(hns)), frame, "{hns}");
        }
    }
}
