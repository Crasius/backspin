//! The app's one dialog: every modal question, log and sheet of the app and its add-ons is this
//! frame with these parts, so a dialog reads the same wherever it opens.
//!
//! - **The frame** ([`show`]): egui's modal on the menus' floating surface over the scrim,
//!   24 inside, at most [`tallest`] high, [`WIDTH`] wide for a question and [`WIDE`] for a dialog that holds a card or a
//!   list. An add-on's sheet takes the frame without its padding on the page colour ([`show_bare`])
//!   and draws its parts inside with the same functions.
//! - **The parts**, top to bottom: the [`title`] (16/600, a heading for screen readers), its
//!   [`text()`] lines (13/400 in the secondary ink, 8 below the title), a body of the dialog's own
//!   ([`gap`] before it: a card, a list, a picture), and the [`foot`]: one row of buttons at the
//!   right end, 8 apart, 16 below what stands above it, the dialog's own action at the right
//!   end; buttons of the dialog's state (a picked region's Remove) stand at the left end of the
//!   same row.
//! - **A question** ([`ask`]): a title that names what it acts on, its lines, Cancel and the one
//!   button that does it; a destructive one is `Button::danger` (no icon), and which of the two
//!   has the focus as it opens is the question's ([`Focus`]). Escape, a click on the scrim and
//!   Cancel answer no.
//!
//! The words wrap to the dialog's width; nothing in a dialog is cut.

use bsp_i18n::t;
use egui::accesskit::Role;
use egui::{Align, Color32, Context, Id, Layout, Margin, Modal, ModalResponse, Sense, Ui};
use egui::{WidgetInfo, vec2};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, style};

use crate::controls::buttons::Button;

/// A question's width (our own number: a long title wraps to two lines at most).
pub const WIDTH: f32 = 400.0;
/// A dialog that holds a card or a list: a log line of about 70 characters, an add-on's sheet.
pub const WIDE: f32 = 560.0;
/// The frame's padding (`tokens::SPACE_XL` in whole points).
const PAD: i8 = 24;

/// The dialog `id` (module doc) `width` wide over the scrim; `add` draws its parts.
pub fn show<R>(
    ctx: &Context,
    id: Id,
    width: f32,
    add: impl FnOnce(&mut Ui) -> R,
) -> ModalResponse<R> {
    let palette = theme::palette(ctx);
    let frame = style::popup_frame(&palette).inner_margin(Margin::same(PAD));
    Modal::new(id).frame(frame).backdrop_color(palette.scrim).show(ctx, |ui| {
        ui.set_width(width);
        // egui gives a dialog 400 points as it opens and from then on what it took, so a list in it that is
        // higher would scroll in that for good.
        ui.set_max_height(tallest(ctx));
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        add(ui)
    })
}

/// The most room a dialog's parts have: all of the window but 48 above and below it.
pub fn tallest(ctx: &Context) -> f32 {
    let around = 2.0 * tokens::SPACE_3XL + padding().sum().y;
    (ctx.content_rect().height() - around).max(1.0)
}

/// The dialog `id` without its padding on the page colour: an add-on's sheet, whose view draws
/// the parts inside (module doc).
pub fn show_bare<R>(ctx: &Context, id: Id, add: impl FnOnce(&mut Ui) -> R) -> ModalResponse<R> {
    let palette = theme::palette(ctx);
    let frame = style::popup_frame(&palette).fill(palette.frame).inner_margin(Margin::ZERO);
    Modal::new(id).frame(frame).backdrop_color(palette.scrim).show(ctx, add)
}

/// The padding an add-on's sheet keeps inside the bare frame, the same as [`show`]'s.
pub const fn padding() -> Margin {
    Margin::same(PAD)
}

/// The dialog's title (module doc).
pub fn title(ui: &mut Ui, words: &str) {
    let ink = theme::palette(ui.ctx()).text_primary;
    paragraph(ui, words, (TypeRole::Lead, ink), Role::Heading);
}

/// A line of the dialog's text under the title (module doc).
pub fn text(ui: &mut Ui, words: &str) {
    let ink = theme::palette(ui.ctx()).text_secondary;
    text_in(ui, words, ink);
}

/// A line of the dialog's text in `ink` (a warning's).
pub fn text_in(ui: &mut Ui, words: &str, ink: Color32) {
    ui.add_space(tokens::SPACE_S);
    paragraph(ui, words, (TypeRole::Body, ink), Role::Label);
}

/// The room before the dialog's own body (a card, a list, a picture).
pub fn gap(ui: &mut Ui) {
    ui.add_space(tokens::SPACE_L);
}

/// The foot (module doc): `add` lays out its buttons from the right end leftwards, the first
/// added at the right end.
pub fn foot<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    gap(ui);
    let size = vec2(ui.available_width(), tokens::ROW_CONTROL);
    ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), |ui| {
        ui.spacing_mut().item_spacing = vec2(tokens::SPACE_S, 0.0);
        add(ui)
    })
    .inner
}

fn paragraph(ui: &mut Ui, words: &str, (role, ink): (TypeRole, Color32), kind: Role) {
    let width = ui.available_width().max(1.0);
    let galley = text::wrapped(ui, words, (role.font(), ink), (width, usize::MAX, Align::LEFT));
    let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(kind, true, words));
    ui.painter().galley(rect.min, galley, ink);
}

/// Who asks, over the title of a dialog that is not Backspin's own.
pub fn signature(ui: &mut Ui, words: &str) {
    let ink = theme::palette(ui.ctx()).text_secondary;
    paragraph(ui, words, (TypeRole::Small, ink), Role::Label);
    ui.add_space(tokens::SPACE_XS);
}

/// Which of a question's two buttons has the focus as it opens: its own action ("Delete clip",
/// so Delete then Enter deletes from the keyboard) or Cancel (where a slip would lose more).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    Yes,
    No,
}

/// A question (module doc).
#[derive(Clone, Copy, Debug)]
pub struct Question<'a> {
    pub id: Id,
    pub title: &'a str,
    pub lines: &'a [&'a str],
    /// The words of the button that does it.
    pub yes: &'a str,
    /// It is destructive: the button is `Button::danger`.
    pub is_destructive: bool,
    pub focus: Focus,
    /// It opened this frame: the focus goes to [`Self::focus`].
    pub is_new: bool,
}

/// What the user answered a question this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Yes,
    No,
    /// The question stands.
    Open,
}

/// Draws `question` (module doc); the answer this frame.
pub fn ask(ctx: &Context, question: &Question<'_>) -> Answer {
    ask_signed(ctx, None, question)
}

/// [`ask`] for somebody else, with who asks over the title ([`signature`]).
pub fn ask_signed(ctx: &Context, from: Option<&str>, question: &Question<'_>) -> Answer {
    ask_or(ctx, from, question, t!("dialog.cancel"))
}

/// [`ask_signed`] whose other button says `no`: what goes on when the user does not do it.
pub fn ask_or(ctx: &Context, from: Option<&str>, question: &Question<'_>, no: &str) -> Answer {
    let modal = show(ctx, question.id, WIDTH, |ui| {
        if let Some(from) = from {
            signature(ui, from);
        }
        title(ui, question.title);
        for line in question.lines.iter().filter(|line| !line.is_empty()) {
            text(ui, line);
        }
        foot(ui, |ui| {
            let yes = if question.is_destructive {
                Button::danger(question.yes)
            } else {
                Button::primary(question.yes)
            };
            let yes = yes.show(ui);
            let no = Button::secondary(no).show(ui);
            if question.is_new {
                match question.focus {
                    Focus::Yes => yes.request_focus(),
                    Focus::No => no.request_focus(),
                }
            }
            (yes.clicked(), no.clicked())
        })
    });
    let (is_yes, is_no) = modal.inner;
    if is_yes {
        Answer::Yes
    } else if is_no || modal.should_close() {
        Answer::No
    } else {
        Answer::Open
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use egui::epaint::RectShape;
    use egui::{Id, Rect, Shape, vec2};
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    use ui_theme::theme::{self, tokens};

    use super::{Answer, Focus, Question, ask};
    use crate::controls::buttons;

    /// The plate painted on `rect` in the last frame.
    fn plate_on(harness: &Harness<'_>, rect: Rect) -> Option<RectShape> {
        fn plates(shape: &Shape, found: &mut Vec<RectShape>) {
            match shape {
                Shape::Vec(shapes) => shapes.iter().for_each(|shape| plates(shape, found)),
                Shape::Rect(plate) => found.push(plate.clone()),
                _ => {}
            }
        }
        let mut found = Vec::new();
        for clipped in &harness.output().shapes {
            plates(&clipped.shape, &mut found);
        }
        let near =
            |a: Rect, b: Rect| (a.min - b.min).length() < 0.5 && (a.max - b.max).length() < 0.5;
        found.into_iter().find(|plate| near(plate.rect, rect))
    }

    #[test]
    fn a_destructive_question_has_its_buttons_in_the_foot_and_a_red_confirmation_without_icon() {
        let answer = Rc::new(Cell::new(Answer::Open));
        let plain = Rc::new(Cell::new(0.0));
        let (said, measured) = (answer.clone(), plain.clone());
        let mut frames = 0;
        let mut harness = Harness::builder()
            .with_size(vec2(800.0, 600.0))
            .with_context_setup(|ctx| {
                ui_theme::test_support::install(ctx);
                crate::install(ctx);
            })
            .build_ui(move |ui| {
                measured.set(buttons::width_of(ui, "Delete clip", false));
                let question = Question {
                    id: Id::unique("test question"),
                    title: "Delete \u{201c}Round 2\u{201d}?",
                    lines: &["It is deleted permanently."],
                    yes: "Delete clip",
                    is_destructive: true,
                    focus: Focus::No,
                    is_new: frames == 0,
                };
                frames += 1;
                // The answer of the frame that had one: run() goes on drawing after the click.
                let answer = ask(ui.ctx(), &question);
                if answer != Answer::Open {
                    said.set(answer);
                }
            });
        harness.run();
        let line = harness.get_by_label("It is deleted permanently.").rect();
        let yes = harness.get_by_label("Delete clip");
        let no = harness.get_by_label("Cancel");
        let (yes_rect, no_rect) = (yes.rect(), no.rect());
        assert!(no.is_focused(), "Cancel has the focus as the question opens");
        assert_eq!(yes_rect.center().y, no_rect.center().y, "one row of buttons");
        assert!(no_rect.right() < yes_rect.left(), "the question's own action at the right end");
        assert!(
            yes_rect.top() >= line.bottom() + tokens::SPACE_L,
            "the foot stands under the text"
        );
        assert_eq!(yes_rect.width(), plain.get(), "the confirmation has no icon");
        let plate = plate_on(&harness, yes_rect).expect("a plate");
        assert_eq!(plate.fill, theme::DARK.danger, "a destructive confirmation is red");
        harness.get_by_label("Delete clip").click();
        harness.run();
        assert_eq!(answer.get(), Answer::Yes);
    }
}
