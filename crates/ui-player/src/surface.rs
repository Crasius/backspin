//! Where the pictures of a player by hand go ([`Surface`]): the walkthroughs' recorders and nothing at
//! all ([`Nowhere`]). A shipped player shows its pictures on a film (`ui_shell::film`).

use egui::{Color32, Context, Id, Painter, Rect, TextureId, pos2};

use crate::render::Picture;

pub trait Surface {
    /// A frame draws the player at `rect`; `picture` is a new one.
    fn show(&mut self, painter: &Painter, rect: Rect, picture: Option<Picture>);
    /// The clip closed: nothing of it shows any more.
    fn clear(&mut self) {}
}

/// Shows nothing, or the still a test put there (`test_support::show_still`).
pub struct Nowhere;

impl Surface for Nowhere {
    fn show(&mut self, painter: &Painter, rect: Rect, _picture: Option<Picture>) {
        let still = painter.ctx().data(|data| data.get_temp::<TextureId>(still_id()));
        if let Some(still) = still {
            let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            painter.image(still, rect, whole, Color32::WHITE);
        }
    }
}

/// Every player of `ctx` that would show nothing shows `picture`, for pictures people look at.
pub(crate) fn still(ctx: &Context, picture: TextureId) {
    ctx.data_mut(|data| data.insert_temp(still_id(), picture));
}

fn still_id() -> Id {
    Id::unique("the still of a player that shows nothing")
}
