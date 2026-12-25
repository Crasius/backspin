//! An open view and its page host: what the app draws where an add-on's page or sheet belongs (a
//! page or a sheet). A page's layers stand among the app's panels, a sheet's in the foreground over
//! its modal (`super`, Layers).
//!
//! - **Opening off the UI thread** (requirement c). The section and its events are made and
//!   `OpenView` is sent on a thread of their own ([`OpenView::opening`]), which wakes the app
//!   once it handed the transport over; the page shows "Opening" until the transport is there
//!   and the view's first list arrived, and asks for no frame of its own meanwhile.
//! - **The states the view cannot draw** (opening, not responding, refused, failed) are drawn by
//!   the app in the page's rectangle, in the app's own words and colours.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};

use bsp_i18n::{Kept, kept, t, text};
use bsp_model::time::Clock;
use egui::{Align2, Order, Rect, Ui};
use ui_theme::theme::{self, tokens::TypeRole};

use super::{Transport, View, ViewState};

enum Phase {
    Opening(Receiver<Result<Box<dyn Transport>, Kept>>),
    Open(Box<View>),
    Failed(Kept),
}

/// One view the app opened.
pub struct OpenView {
    /// The add-on's id and the number `OpenView` carried.
    pub addon: String,
    pub open: u32,
    phase: Phase,
    clock: Arc<dyn Clock>,
    order: Order,
    /// The view takes the keyboard once it is open (`View::take_focus`).
    focus: bool,
}

/// What a page shows now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PageState {
    Opening,
    Ready,
    /// In words: not responding, refused, failed.
    Trouble(Kept),
}

impl OpenView {
    /// A view whose transport `ready` hands over once it is made, drawn on `order`: a page's
    /// `Middle`, a sheet's `Foreground`.
    pub fn opening(
        (addon, open): (String, u32),
        ready: Receiver<Result<Box<dyn Transport>, Kept>>,
        clock: Arc<dyn Clock>,
        order: Order,
    ) -> Self {
        Self { addon, open, phase: Phase::Opening(ready), clock, order, focus: false }
    }

    /// The view takes the keyboard as soon as it is open.
    pub fn take_focus(&mut self) {
        match &mut self.phase {
            Phase::Open(view) => view.take_focus(),
            _ => self.focus = true,
        }
    }

    /// The size the view's list asks for its one anchor, once it has one.
    pub fn wanted(&self) -> Option<egui::Vec2> {
        match &self.phase {
            Phase::Open(view) => view.wanted(0),
            _ => None,
        }
    }

    /// The view's two layers (`View::layers`), once it is open.
    pub fn layers(&self) -> Option<[egui::LayerId; 2]> {
        match &self.phase {
            Phase::Open(view) => Some(view.layers()),
            _ => None,
        }
    }

    /// The view failed or its add-on ended under it.
    pub fn fail(&mut self, ctx: &egui::Context, sentence: Kept) {
        if let Phase::Open(view) = std::mem::replace(&mut self.phase, Phase::Failed(sentence)) {
            view.close(ctx);
        }
    }

    fn settle(&mut self) {
        let Phase::Opening(ready) = &self.phase else { return };
        self.phase = match ready.try_recv() {
            Ok(Ok(transport)) => {
                let id = u64::from(self.open);
                let mut view = View::new(transport, Arc::clone(&self.clock), id, self.order);
                if self.focus {
                    view.take_focus();
                }
                Phase::Open(Box::new(view))
            }
            Ok(Err(sentence)) => Phase::Failed(sentence),
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Phase::Failed(text!("view.unopened").into()),
        };
    }

    pub fn state(&self) -> PageState {
        match &self.phase {
            Phase::Opening(_) => PageState::Opening,
            Phase::Failed(sentence) => PageState::Trouble(sentence.clone()),
            Phase::Open(view) => match view.state() {
                ViewState::Opening => PageState::Opening,
                ViewState::Ready => PageState::Ready,
                ViewState::Silent => PageState::Trouble(text!("view.silent").into()),
                ViewState::Refused(refusal) => {
                    PageState::Trouble(kept!("view.refused", what = format!("{refusal:?}")))
                }
            },
        }
    }

    /// Draws the view as a page or a sheet into `rect` (module doc).
    pub fn page(&mut self, ui: &mut Ui, rect: Rect) {
        self.settle();
        // Opening: the thread that opens the view wakes the app once the transport is there
        // (`Addons::open_view`).
        if let Phase::Open(view) = &mut self.phase {
            view.anchor(ui, 0, rect, true);
            view.send(ui.ctx());
            view.show(ui.ctx());
        }
        let words = match self.state() {
            PageState::Ready => return,
            PageState::Opening => t!("view.opening").to_owned(),
            PageState::Trouble(sentence) => sentence.said(),
        };
        let palette = theme::palette(ui.ctx());
        let font = TypeRole::Body.font();
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            words,
            font,
            palette.text_secondary,
        );
    }

    /// Frees what the view holds in the app's frame.
    pub fn close(self, ctx: &egui::Context) {
        if let Phase::Open(view) = self.phase {
            view.close(ctx);
        }
    }

    /// The open view, for the host's assertions.
    #[cfg(test)]
    pub fn view(&self) -> Option<&View> {
        match &self.phase {
            Phase::Open(view) => Some(view),
            _ => None,
        }
    }
}
