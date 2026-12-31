//! How often the page draws while its clip plays ([`watch`]): the video shows itself, so only for what
//! changes beside it.
//!
//! - **What follows the playhead** ([`Playhead`]) is drawn anew with every pixel it moves, without the
//!   page.
//! - **The page** draws when the clock's text changes, when another moment's row is lit, and in full
//!   screen, beside a clip of another aspect, when the ambient fill takes the next cell of the strip.
//! - **A layer over the video** (an add-on's, `super::overlay`) is drawn anew without the page, with the
//!   picture from which on it looks different. The page draws where the layer comes or goes, and for the
//!   next stretch of its drawings once a second. It is drawn with every picture only while the user arranges
//!   a layer, or for a layer that only a page can paint.
//! - **A view of an add-on** that shows something of the player's time (`super::steered`) has the page drawn
//!   when that changes; one that asks for the time only when somebody clicks changes nothing.
//! - **A clip read from far away** is looked after ten times a second (`super::remote`): the play has to
//!   stop before its bytes run out.

use bsp_model::time::TimeSpan;
use egui::{Color32, Context, Painter, Rect, Shape, pos2};
use ui_player::{Head, Marks, Player};
use ui_theme::theme::tokens;
use ui_widgets::controls::filmstrip;

use super::layout::Places;
use super::session::{self, Session};
use super::{Editor, act, overlay, video};

const SECOND: TimeSpan = TimeSpan::from_secs(1);
const FAR_AWAY: TimeSpan = TimeSpan::from_millis(100);
/// The strip's cells, from which the ambient fill takes its picture.
const CELLS: usize = tokens::FILMSTRIP_FRAMES;

/// The playhead over the length of the page's clip.
#[derive(Clone)]
pub(super) struct Playhead {
    head: Head,
    length: TimeSpan,
}

impl Playhead {
    pub(super) fn of(player: &Player, session: &Session) -> Self {
        Self { head: player.head(), length: session.duration() }
    }

    /// The same for a row of pictures in a view on the page.
    pub(super) fn along(self) -> ui_view::Playhead {
        Box::new(move |painter, rect, shapes| self.paint(painter, rect, shapes))
    }

    /// Paints in `rect` what `shapes` gives for the playhead's fraction of the clip, wherever it goes.
    pub(super) fn paint(
        &self,
        painter: &Painter,
        rect: Rect,
        shapes: impl Fn(f32) -> Vec<Shape> + Send + Sync + 'static,
    ) {
        let length = self.length;
        self.head.paint(painter, rect, move |at| shapes(session::share(at, length)));
    }

    /// Paints its line through a lane at `rect`.
    pub(super) fn line(&self, painter: &Painter, rect: Rect, ink: Color32) {
        self.paint(painter, rect, move |at| {
            let x = filmstrip::x_at(rect, at);
            let line = Rect::from_min_max(pos2(x - 1.0, rect.top()), pos2(x, rect.bottom()));
            vec![Shape::rect_filled(line, 0, ink)]
        });
    }
}

/// Tells the player when the page wants to draw.
pub(super) fn watch(editor: &mut Editor, places: &Places, ctx: &Context) {
    let over = overlay::over(editor);
    let marks = editor.session.as_ref().zip(over).map(|(session, over)| {
        let is_full = editor.fullscreen.is_on;
        // Full screen has the line at its foot when the strip is hidden.
        let line = if is_full { places.picture } else { places.strip };
        let lead = act::lead_in(editor.mode);
        let moments = session.moments.iter().flat_map(|own| [own.landing(lead), own.at]);
        let moments = moments.chain(overlay::changes(editor));
        let moments = moments.chain(editor.adds.changes.iter().copied());
        let has_fill = is_full && video::has_room_beside(&session.entry, places.picture);
        Marks {
            every: if editor.remote.is_some() { FAR_AWAY } else { SECOND },
            at: at((session.duration(), if has_fill { CELLS } else { 1 }), moments),
            head: Some(step(session.duration(), line.width() * ctx.pixels_per_point())),
            over: over.changes,
            turns: over.turns,
        }
    });
    editor.player.watch(marks);
}

/// The time a playhead takes for one of `pixels` through `length`.
fn step(length: TimeSpan, pixels: f32) -> TimeSpan {
    TimeSpan::from_secs_f64(length.as_secs_f64() / f64::from(pixels.max(1.0)))
}

/// The `moments`, and where each but the first of `cells` parts of `length` begins, in order.
fn at(
    (length, cells): (TimeSpan, usize),
    moments: impl Iterator<Item = TimeSpan>,
) -> Vec<TimeSpan> {
    let cells = i64::try_from(cells).unwrap_or(1);
    let begins = (1..cells).map(|cell| TimeSpan::from_hns(length.as_hns() * cell / cells));
    let mut at: Vec<TimeSpan> = begins.chain(moments).collect();
    at.sort_unstable();
    at
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_draws_for_its_moments_and_cells_and_only_the_playhead_for_each_pixel() {
        let ms = TimeSpan::from_millis;
        assert_eq!(step(ms(30_000), 1_000.0), ms(30));
        assert_eq!(step(ms(30_000), 0.0), ms(30_000), "a page that has no strip yet");
        let at = at((ms(16_000), CELLS), [ms(2_500), ms(500)].into_iter());
        assert_eq!(at[..4], [ms(500), ms(1_000), ms(2_000), ms(2_500)]);
        assert_eq!((at.len(), at.last()), (17, Some(&ms(15_000))));
    }
}
