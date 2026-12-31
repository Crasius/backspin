//! The widget: the place of the film in the caller's rect, contained or covering it when only slivers
//! would show beside it ([`crate::render::fit`], UL-11). The film shows its pictures there by itself, so
//! the widget asks for no frame.
//!
//! `ByHand` is the player under a test's clock: each frame of the interface moves the core on, hands a
//! new picture to the test's surface, and asks for the frame at which the next one is due: at most one of
//! the clip's frames later, since nobody else wakes it. A play that waits for its first picture and a
//! paused clip ask for none: the decode thread wakes the interface.

#[cfg(feature = "test-support")]
use super::core::Core;
use egui::{CornerRadius, Rect, Ui};
#[cfg(feature = "test-support")]
use {
    super::frames::Chosen,
    super::turn::{interval, turn},
    crate::render::Picture,
    crate::state::PlayerState,
    crate::surface::Surface,
    egui::{Context, Painter},
    std::time::Duration,
    ui_theme::theme::motion::Presence,
};

use super::{Player, Way, lock, rest};
use crate::render::fit;

/// [`Player::show`].
pub(super) fn show(player: &mut Player, ui: &mut Ui, rect: Rect, corners: CornerRadius) {
    if lock(&player.core).is_resting() && player.has_place() {
        player.command(rest::show_up);
    }
    let place = player.clip().map(|clip| fit(rect, clip.width, clip.height));
    let painter = ui.painter_at(rect);
    match &mut player.way {
        Way::Film(film) => {
            if let Some(place) = place {
                film.show(&painter, place, corners);
            }
        }
        #[cfg(feature = "test-support")]
        Way::ByHand(hand) => {
            if let Some(place) = place {
                hand.show(&painter, place);
            }
            hand.ask(ui.ctx(), &lock(&player.core));
        }
    }
}

/// The player without a thread (module doc).
#[cfg(feature = "test-support")]
pub(super) struct ByHand {
    surface: Box<dyn Surface>,
    /// The picture for the surface's next frame.
    picture: Option<Picture>,
    /// When the next turn is due, as of the last.
    next: Option<Duration>,
}

#[cfg(feature = "test-support")]
impl ByHand {
    pub(super) fn new(surface: Box<dyn Surface>) -> Self {
        Self { surface, picture: None, next: None }
    }

    pub(super) fn turn(&mut self, core: &mut Core) {
        let turned = turn(core);
        self.next = turned.next;
        if let Some(Chosen { picture, .. }) = turned.picture {
            // The surface takes it with this frame. A clock that waited for it runs from here on.
            let was_held = core.waits_for_picture();
            core.accept(picture.index());
            if was_held && !core.waits_for_picture() {
                self.next = turn(core).next;
            }
            self.picture = Some(picture);
        }
    }

    pub(super) fn clear(&mut self) {
        self.picture = None;
        self.surface.clear();
    }

    fn show(&mut self, painter: &Painter, place: Rect) {
        self.surface.show(painter, place, self.picture.take());
    }

    fn ask(&self, ctx: &Context, core: &Core) {
        if Presence::of(ctx) == Presence::Hidden {
            return;
        }
        if let Some(next) = asked(core, self.next) {
            ctx.request_repaint_after(next);
        }
    }
}

/// When the interface draws next for a turn due in `next`.
#[cfg(feature = "test-support")]
pub(super) fn asked(core: &Core, next: Option<Duration>) -> Option<Duration> {
    let is_playing = core.state() == PlayerState::Playing;
    next.map(|next| if is_playing { next.min(interval(core)) } else { next })
}
