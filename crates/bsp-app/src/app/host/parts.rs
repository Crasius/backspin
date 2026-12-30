//! What an add-on's page has of the app ([`ui_view::Parts`]): its clips and its wall.
//!
//! A click on a clip opens it in the Viewer over the page, so Back leads to where the user was. What
//! a view asked for is done after it was drawn ([`run`]): the page borrows the library meanwhile.

use backspin_contract::clip::ClipId;
use backspin_contract::view::Shows;
use bsp_store::library::ClipEntry;
use egui::{Context, Response};
use ui_library::Library;
use ui_library::logic::words;
use ui_view::{Own, Parts};

use super::library_id;
use crate::app::nav::{Move, Page};
use crate::app::{App, actions};

/// What a view asked of the app.
enum Does {
    Open(ClipId),
    /// An add-on's clips on the wall.
    ShowOnWall(String, Shows),
}

/// The parts of one page in one frame.
pub struct AppParts<'a> {
    library: &'a Library,
    does: Vec<Does>,
    is_closed: bool,
}

/// What came of a frame; [`run`] does it.
pub struct Done {
    does: Vec<Does>,
    /// The view wants what it stands in closed.
    pub is_closed: bool,
}

impl<'a> AppParts<'a> {
    pub const fn new(library: &'a Library) -> Self {
        Self { library, does: Vec::new(), is_closed: false }
    }

    pub fn done(self) -> Done {
        Done { does: self.does, is_closed: self.is_closed }
    }

    fn entry(&self, clip: ClipId) -> Option<&'a ClipEntry> {
        library_id(clip).and_then(|clip| self.library.entry(clip))
    }
}

impl Parts for AppParts<'_> {
    fn title_of(&self, clip: ClipId) -> Option<String> {
        self.entry(clip).map(|entry| words::title(&entry.sidecar))
    }

    fn touched(&mut self, clip: ClipId, response: &Response, _: Own) {
        if response.clicked() {
            self.does.push(Does::Open(clip));
        }
    }

    fn show_on_wall(&mut self, addon: &str, shows: &Shows) {
        self.does.push(Does::ShowOnWall(addon.to_owned(), shows.clone()));
    }

    fn on_wall(&self, addon: &str) -> Option<String> {
        self.library.shown_of().filter(|(own, _)| *own == addon).map(|(_, key)| key.to_owned())
    }

    fn close(&mut self) {
        self.is_closed = true;
    }
}

/// Does what a view asked for.
pub fn run(app: &mut App, ctx: &Context, done: Done) {
    for does in done.does {
        match does {
            Does::Open(clip) => {
                if let Some(clip) = library_id(clip) {
                    app.stage.open(ctx, &app.library, clip);
                }
            }
            Does::ShowOnWall(addon, shows) => {
                app.library.show_of(&addon, &shows);
                actions::navigate(app, ctx, Move::Open(Page::Library));
            }
        }
        ctx.request_repaint();
    }
}
