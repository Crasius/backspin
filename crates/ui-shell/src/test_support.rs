//! An app opened in `egui_kittest`, without a window: [`open`] is the harness of a walkthrough.
//!
//! `egui_kittest` opens a closure over a state, or an eframe app. An [`App`] is neither: it is made
//! from the egui context, which the harness makes, and it draws into the window's whole root, while
//! the harness hands a closure a panel with a margin. So [`open`] makes the app when the harness sets
//! its context up and gives it a root of its own in every pass. [`shot`] is its last frame as a
//! picture.

mod shot;

use std::cell::RefCell;
use std::ops::{Deref, DerefMut};
use std::rc::Rc;

use egui::Shape;
use egui::epaint::ClippedShape;
use egui_kittest::{Harness, HarnessBuilder};

use crate::live::Live;
use crate::{App, Frame};

pub use shot::{Shot, keep_pictures, shot};

/// What a pass painted, with the parts that move by themselves ([`crate::live`]) as they are now.
pub fn shapes_now(painted: &[ClippedShape]) -> Vec<ClippedShape> {
    let now = |own: &ClippedShape| {
        let live = match &own.shape {
            Shape::Callback(call) => call.callback.downcast_ref::<Live>(),
            _ => None,
        };
        live.map_or_else(|| vec![own.clone()], |live| live.shapes(own.clip_rect))
    };
    painted.iter().flat_map(now).collect()
}

/// The app an open harness holds; it stands for the app itself.
pub struct Opened<A> {
    /// Made with the harness's context, before the first pass; taken from there by that pass.
    made: Rc<RefCell<Option<A>>>,
    app: Option<A>,
}

const MADE: &str = "the harness makes the app before its first pass";

impl<A> Deref for Opened<A> {
    type Target = A;

    fn deref(&self) -> &A {
        self.app.as_ref().expect(MADE)
    }
}

impl<A> DerefMut for Opened<A> {
    fn deref_mut(&mut self) -> &mut A {
        self.app.as_mut().expect(MADE)
    }
}

/// Opens the app `app` makes from the harness's context. `harness` brings no context setup of its
/// own: `app` is the one, and what it does to the context is there in the first pass.
pub fn open<A: App + 'static>(
    harness: HarnessBuilder<Opened<A>>,
    app: impl FnOnce(&egui::Context) -> A + 'static,
) -> Harness<'static, Opened<A>> {
    let made = Rc::new(RefCell::new(None));
    let making = Rc::clone(&made);
    harness
        .with_context_setup(move |ctx| drop(making.replace(Some(app(ctx)))))
        .build_ui_state(pass, Opened { made, app: None })
}

/// One pass as a window runs it: the logic, then the page into a root over the whole window.
fn pass<A: App>(ui: &mut egui::Ui, opened: &mut Opened<A>) {
    if opened.app.is_none() {
        opened.app = opened.made.take();
    }
    let ctx = ui.ctx().clone();
    let whole =
        egui::UiBuilder::new().layer_id(egui::LayerId::background()).max_rect(ctx.viewport_rect());
    let mut root = egui::Ui::new(ctx.clone(), egui::Id::unique("ui-shell root"), whole);
    opened.logic(&ctx);
    opened.ui(&mut root, &Frame::default());
}

#[cfg(test)]
mod tests {
    use egui_kittest::kittest::Queryable as _;
    use raw_window_handle::HasWindowHandle as _;

    use super::*;

    #[derive(Default)]
    struct Counting {
        logic: u32,
        clicks: u32,
        room: Option<egui::Rect>,
        has_window: bool,
    }

    impl App for Counting {
        fn forget_pictures(&mut self, _ctx: &egui::Context) {}

        fn logic(&mut self, _ctx: &egui::Context) {
            self.logic += 1;
        }

        fn ui(&mut self, ui: &mut egui::Ui, frame: &Frame<'_>) {
            assert!(self.logic > 0, "the logic runs before the page is drawn");
            self.room = Some(ui.max_rect());
            self.has_window = frame.window_handle().is_ok();
            if ui.button("Count").clicked() {
                self.clicks += 1;
            }
        }
    }

    #[test]
    fn an_app_opens_on_the_harness_s_context_and_fills_the_window() {
        let builder = Harness::builder().with_size([320.0, 200.0]);
        let mut harness = open(builder, |ctx| {
            ctx.set_zoom_factor(1.0);
            Counting::default()
        });
        let whole = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 200.0));
        assert_eq!(harness.state().room, Some(whole), "no margin around the page");
        assert!(!harness.state().has_window);
        harness.get_by_label("Count").click();
        harness.run();
        assert_eq!(harness.state().clicks, 1);
    }
}
