//! The window's frame: no rail and no sheet; each page fills the window on the frame colour and
//! draws its page, its 56 px head first. That head is the window's title bar
//! (`ui_base::platform::title_bar`): its free space drags the window and the caption buttons stand
//! at its right end, so every head's row ends before them.
//!
//! - **Library** (home): [`library_head`] is the page head with the app's mark at the left
//!   ([`mark`]: the icon alone, no wordmark), the library's search and its filter button after it
//!   (or its selection bar), and the recorder's state with its dot and the gear at the right; the
//!   gear opens Settings. While the date rail stands at the wall's right, the head's right end
//!   keeps clear of it (`padding-right: 92px`). The state line is a button: a click, Enter or Space
//!   opens the quick settings under it (`quick`), so it always takes the pointer
//!   ([`title_bar::hole`]). The library's search gives way for its words; where that is not enough
//!   it is shorter, cut, or left out, before it takes the row's last [`HEAD_DRAG_ROOM`] between the
//!   library's controls and itself: that stretch drags the window.
//!   While an add-on that is on has a page, the navigation stands after the mark (`host::pages`); an
//!   add-on's page wears this head too, without the library's controls. A word of an add-on
//!   (`Place::Status`) stands before the state.
//! - **Settings**: the sidebar and the section ([`sidebar`]).
//! - **Viewer**: the clip stage's overlay over the library (`stage`, `ui_editor`'s `viewer`). The
//!   library stays drawn under it where it was, behind its scrim ([`behind`]): it takes neither the
//!   pointer nor the keys, its hover previews rest, and it repaints only for its own work (a
//!   thumbnail landing), so it neither reflows nor loses its scroll and is there as it was when the
//!   Viewer closes (UL-10). The Viewer fades in over `motion::REVEAL`.
//! - **Trim**, and the Viewer in full screen: the stage's page over the whole body. Trim opened
//!   from the library comes in with a fade and a [`SLIDE`] from below; while that runs the
//!   library behind still draws in place and takes no pointer. Once the page stands the library is
//!   not drawn. Instant under reduced motion. Escape and Back return to the library.
//!
//! The head takes its numbers from `header` (56 high, 20 in, a 7 px dot 7 before 13 px words, the
//! 34 px gear) and from the one page head (`ui_widgets::layout::panel::page_head`: the state button
//! is a head control as the gear is, 34 high on the control fill, 10 before it); the mark's 28 px,
//! its 14 px before what follows, the state button's 8 px beside its words and the slide's 16 px
//! are ours.

#[cfg(test)]
mod head_room_tests;
pub mod mark;
pub mod sidebar;

use bsp_i18n::{Text, t, text};
use egui::accesskit::Role;
use egui::{Context, Id, Rect, Response, Sense, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use ui_base::platform::title_bar;
use ui_library::{HEAD_DRAG_ROOM, Library};
use ui_theme::theme::tokens;
use ui_theme::theme::{self, icons, motion};
use ui_widgets::controls::dropdown;
use ui_widgets::feedback::status_line::StatusLine;
use ui_widgets::focus;
use ui_widgets::layout::{panel, row as state_row};

use super::host::Host;
use super::host::pages::{self, Tab};
use super::nav::Page;

/// The date rail's width, which the head keeps clear of while it stands.
const RAIL_WIDTH: f32 = 72.0;
/// How far a page of the stage rises while it reveals (our own number).
pub const SLIDE: f32 = 16.0;
/// Between the app's mark and what follows (our own number).
const MARK_GAP: f32 = tokens::GAP_14;
/// What the navigation's tabs leave of the row: the library's narrowest controls, the drag room and
/// the gear (our own number). With less they are one list.
const NAVIGATION_KEEP: f32 = 560.0;
/// The narrowest state that still says something (our own number).
const STATE_MIN: f32 = 96.0;
/// The state button's room beside its words, which its hover fill takes (our own number).
const STATE_PAD: f32 = tokens::SPACE_S;
/// The state button's name: what it opens (`quick`).
pub const QUICK_SETTINGS: Text = text!("quick.name");

/// What the user did in the library head this frame.
pub struct Head {
    /// A page of the navigation was picked (`host::pages`).
    pub page: Option<Page>,
    /// The gear was clicked.
    pub gear: bool,
    /// The recorder's state, the button of the quick settings; `None` while the row has no room
    /// for it.
    pub state: Option<Response>,
}

/// The add-ons' part of the library head: their pages, the page shown, and what draws their words.
pub struct AddonHead<'a> {
    pub host: &'a Host,
    pub pages: &'a [Tab],
    pub current: Page,
    pub pictures: &'a mut dyn ui_view::Pictures,
}

/// The library's page head at the top of `ui` showing `state` and `library`'s controls; the
/// state button stays lit while the quick settings are open (`is_quick_open`). On an add-on's page
/// there is no `library`, and nothing of it in the head.
pub fn library_head(
    ui: &mut Ui,
    (state, is_quick_open): (&StatusLine, bool),
    mut library: Option<&mut Library>,
    addons: &mut AddonHead<'_>,
) -> Head {
    let has_rail = library.as_ref().is_some_and(|library| library.has_rail());
    let rail = if has_rail { RAIL_WIDTH } else { 0.0 };
    // The rail's room from the page's right edge; the caption buttons' room is the head's own.
    let rail_edge = ui.max_rect().right() - tokens::HEAD_PAD - rail;
    panel::page_head(ui, |ui| {
        mark::show(ui);
        ui.add_space(MARK_GAP - ui.spacing().item_spacing.x);
        let row = ui.available_rect_before_wrap();
        let right = Rect::from_min_max(row.min, pos2(row.right().min(rail_edge), row.bottom()));
        // The gear first, then the library's controls in what is left of the row, then the
        // state between them as far as it fits: on a narrow window the state goes first.
        let mut ends = ui.new_child(
            UiBuilder::new()
                .max_rect(right)
                .layout(egui::Layout::right_to_left(egui::Align::Center)),
        );
        ends.spacing_mut().item_spacing.x = tokens::HEAD_GAP;
        let gear = dropdown::head_button(
            &mut ends,
            icons::GEAR,
            (t!("settings.name"), t!("settings.tip")),
        );
        let free_right = ends.min_rect().left() - tokens::HEAD_GAP;
        let middle = Rect::from_min_max(row.min, pos2(free_right.max(row.left()), row.bottom()));
        let mut controls = ui.new_child(
            UiBuilder::new()
                .max_rect(middle)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        controls.spacing_mut().item_spacing.x = tokens::HEAD_GAP;
        let natural = state.width(&ends) + 2.0 * STATE_PAD;
        let page = pages::navigation(&mut controls, addons.pages, addons.current, NAVIGATION_KEEP);
        if let Some(library) = &mut library {
            library.show_head(&mut controls, natural + tokens::HEAD_GAP);
        }
        let used = controls.min_rect().right();
        let status = Rect::from_min_max(
            pos2((used + tokens::HEAD_GAP).min(free_right), row.top()),
            pos2(free_right, row.bottom()),
        );
        let room = (free_right - used - tokens::HEAD_GAP).max(0.0);
        // A hole in the caption, the state leaves the drag room free (module doc).
        let words = room - HEAD_DRAG_ROOM - 2.0 * STATE_PAD;
        let width = state.width_in(&ends, words) + 2.0 * STATE_PAD;
        let button = (width >= STATE_MIN).then(|| {
            let (rect, response) =
                ends.allocate_exact_size(vec2(width, tokens::HEAD_CONTROL), Sense::click());
            state_button(&ends, &response, (&state.text(), is_quick_open));
            state.show(&mut ends, rect.shrink2(vec2(STATE_PAD, 0.0)));
            title_bar::hole(ui.ctx(), rect);
            // The button takes the pointer over its words, so a cut line's tooltip is its own,
            // also while the head stands disabled behind the Viewer (`behind`).
            if width < natural {
                let words = state.text();
                response.on_hover_text(words.clone()).on_disabled_hover_text(words)
            } else {
                response
            }
        });
        let mut status = ends.new_child(UiBuilder::new().max_rect(status.with_max_x(
            button.as_ref().map_or(free_right, |button| button.rect.left() - tokens::HEAD_GAP),
        )));
        pages::status(&mut status, addons.host, addons.pictures);
        ui.advance_cursor_after_rect(row);
        Head { page, gear: gear.clicked(), state: button }
    })
}

/// The state button under its words: named for what it opens with the state as its value, the
/// control fill at rest as the gear's (module doc), lit while the quick settings are open, and
/// the focus ring.
fn state_button(ui: &Ui, response: &Response, (line, is_open): (&str, bool)) {
    response.widget_info(|| {
        let mut info = WidgetInfo::labeled(Role::Button, true, QUICK_SETTINGS.get());
        info.current_text_value = Some(line.to_owned());
        info
    });
    let palette = theme::palette(ui.ctx());
    let rest = if is_open { palette.raise } else { palette.control };
    let fill = state_row::state_fill(ui, response, rest);
    ui.painter().rect_filled(response.rect, tokens::RADIUS_CONTROL, fill);
    focus::ring_control(ui, response, response.rect);
}

/// The stage's reveal this frame, from 0 (just opened) to 1 (standing); 0 while it is closed.
/// Instant under reduced motion; asks for frames only while it runs.
pub fn reveal(ctx: &Context, is_open: bool) -> f32 {
    let id = Id::unique("bsp-app editor reveal");
    if !is_open {
        ctx.data_mut(|data| data.remove::<f64>(id));
        return 0.0;
    }
    let now = ctx.input(|input| input.time);
    let since = ctx.data_mut(|data| *data.get_temp_mut_or_insert_with(id, || now));
    let duration = motion::seconds(ctx, motion::REVEAL);
    if duration <= 0.0 {
        return 1.0;
    }
    let t = ui_theme::narrow((now - since) / f64::from(duration)).clamp(0.0, 1.0);
    if t < 1.0 {
        ctx.request_repaint();
    }
    motion::ease_out(t)
}

/// The page under the Viewer (module doc): no pointer, no keys, no focus, drawn as it is (a
/// disabled `Ui` would fade it; the Viewer's scrim dims it instead).
pub fn behind(ui: &mut Ui) {
    let opacity = ui.opacity();
    ui.disable();
    ui.set_opacity(opacity);
}

/// How the stage stands this frame.
#[derive(Clone, Copy, Debug)]
pub struct View {
    /// The reveal, from 0 to 1 ([`reveal`]).
    pub t: f32,
    /// The Viewer over the library: no veil and no slide, its own scrim covers the library.
    pub is_over: bool,
}

/// Draws the stage over `body` as `view` says through `draw`: a page over a veil in the frame
/// colour that grows with the reveal and rises by [`SLIDE`], or the Viewer fading in over the
/// library; while the reveal runs a blocker keeps the pointer off the library behind.
pub fn stage_view<R>(ui: &mut Ui, body: Rect, view: View, draw: impl FnOnce(&mut Ui) -> R) -> R {
    let palette = theme::palette(ui.ctx());
    let View { t, is_over } = view;
    if t < 1.0 {
        let _blocked =
            ui.interact(body, Id::unique("bsp-app editor reveal blocker"), Sense::click_and_drag());
    }
    let slide = if is_over {
        0.0
    } else {
        ui.painter().rect_filled(body, 0, palette.frame.gamma_multiply(t));
        (1.0 - t) * SLIDE
    };
    let rect = body.translate(vec2(0.0, slide));
    let mut builder = UiBuilder::new().id_salt("editor view").max_rect(rect);
    if is_over {
        // Keep the floating cards on their own layer above the still library.
        let parent = ui.layer_id();
        let viewer = egui::LayerId::new(parent.order, parent.id.with("clip viewer"));
        ui.ctx().set_sublayer(parent, viewer);
        builder = builder.layer_id(viewer);
    }
    let mut view = ui.new_child(builder);
    view.set_clip_rect(body.intersect(ui.clip_rect()));
    view.multiply_opacity(t);
    draw(&mut view)
}
