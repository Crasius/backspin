//! The frame strip in the Background stage (`super`, Where it stands): its head names the clip
//! and the playhead's time of the clip's length, with "Change clip" at its right; under it the
//! clip's filmstrip (`ui_widgets::controls::filmstrip`, the editor's look) with the playhead.
//!
//! - **Presses.** A click on the strip jumps the playhead there, a drag scrubs; the picture shows
//!   the frame at the playhead once it decodes (`super::Loader::frame`). Nothing confirms it: the
//!   frame becomes the scope's backdrop when the pointer comes up (`super::sources`).
//! - **Keys.** The strip is one stop of the tab order, a slider to screen readers; Left and
//!   Right step the playhead by a second (`crate::logic::backdrop::STEP`). It takes the focus
//!   when a clip was just picked.
//! - **"Change clip"** opens the clip list (`super::picker`).

use bsp_i18n::{Text, t, text};
use bsp_model::time::TimeSpan;
use egui::{EventFilter, Id, Key, Rect, Sense, Ui, WidgetInfo, pos2, vec2};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self};
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::filmstrip::{self, Look, Strip};

use super::Loader;
use crate::logic::backdrop::{self, LibraryClip};

/// The strip, as screen readers name it.
pub(crate) const STRIP: Text = text!("backdrop.strip");
pub(crate) const CHANGE: Text = text!("backdrop.change");

/// The strip of `clip` in `rect` with the playhead at `at` (module doc); `is_new` when a clip
/// was just picked, when it takes the focus. "Change clip" when it was clicked, with its rect.
pub(crate) fn show(
    ui: &mut Ui,
    loader: &mut Loader,
    (clip, at): (&LibraryClip, &mut TimeSpan),
    rect: Rect,
    is_new: bool,
) -> Option<Rect> {
    let palette = theme::palette(ui.ctx());
    let change = Button::secondary(CHANGE.get());
    let width = change.width(ui);
    let button = Rect::from_min_size(
        pos2(rect.right() - width, rect.top()),
        vec2(width, tokens::ROW_CONTROL),
    );
    let response = ui_widgets::within(ui, button, |ui| change.show(ui));
    let middle = button.center().y;
    let room = (button.left() - rect.left() - tokens::SPACE_XL).max(0.0);
    let title = text::line(ui, &clip.title, TypeRole::Label.font(), palette.text_primary, room);
    let title_width = title.size().x;
    ui.painter().galley(
        pos2(rect.left(), middle - title.size().y / 2.0),
        title,
        palette.text_primary,
    );
    let ink = palette.text_secondary;
    let says = t!(
        "backdrop.time",
        at = ui_widgets::time_text::clock(*at),
        length = ui_widgets::time_text::clock(clip.duration)
    );
    let left = rect.left() + title_width + tokens::SPACE_M;
    let line = text::line(ui, &says, TypeRole::Small.font(), ink, (room - title_width).max(0.0));
    ui.painter().galley(pos2(left, middle - line.size().y / 2.0), line, ink);

    let top = button.bottom() + tokens::SPACE_M;
    let height = (rect.bottom() - top).clamp(0.0, tokens::FILMSTRIP_HEIGHT);
    let strip = Rect::from_min_size(pos2(rect.left(), top), vec2(rect.width(), height));
    scrub(ui, loader, (clip, at), strip, is_new);
    response.clicked().then_some(button)
}

/// The strip in `room`: its presses and keys move `at` (module doc).
fn scrub(
    ui: &mut Ui,
    loader: &mut Loader,
    (clip, at): (&LibraryClip, &mut TimeSpan),
    room: Rect,
    is_new: bool,
) {
    let response =
        ui.interact(room, Id::unique("ui-settings backdrop strip"), Sense::click_and_drag());
    if is_new {
        response.request_focus();
    }
    if response.has_focus() {
        let filter = EventFilter { horizontal_arrows: true, ..EventFilter::default() };
        ui.memory_mut(|memory| memory.set_focus_lock_filter(response.id, filter));
        let steps = ui.input(|input| {
            i64::from(input.key_pressed(Key::ArrowRight))
                - i64::from(input.key_pressed(Key::ArrowLeft))
        });
        if steps != 0 {
            *at = backdrop::stepped(*at, steps, clip.duration);
        }
    }
    if (response.clicked() || response.dragged())
        && let Some(pointer) = response.interact_pointer_pos()
    {
        *at = backdrop::at_of(filmstrip::fraction_at(room, pointer.x), clip.duration);
    }
    let seconds = at.as_secs_f64();
    response.widget_info(|| WidgetInfo::slider(true, seconds, STRIP.get()));
    let frames = loader.cells(ui.ctx(), clip);
    let hover = response.hover_pos().map(|pointer| filmstrip::fraction_at(room, pointer.x));
    let strip = Strip {
        frames: &frames,
        frame_aspect: 16.0 / 9.0,
        playhead: Some(backdrop::fraction_of(*at, clip.duration)),
        hover,
        look: Look::Panel,
        ..Strip::default()
    };
    strip.paint(ui.painter(), room, &theme::palette(ui.ctx()));
    ui_widgets::focus::ring_inside(ui, &response, room, tokens::RADIUS_SMALL);
}
