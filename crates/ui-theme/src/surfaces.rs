//! Screen regions that behave differently under app-wide gestures, marked while painting.
//!
//! - [`mark_self_zoom`]: a surface that zooms itself (the editor's timeline). Ctrl+wheel over it,
//!   and Ctrl+Plus/Minus/0 over it or with keyboard focus inside it, are its own, not the app
//!   zoom's ([`crate::zoom`]).
//! - [`mark_clipping`]: content cut at its edges by design (a scrolled filmstrip, a waveform);
//!   the clip audit leaves it alone.
//! - [`mark_capturing`]: a hotkey field that listens. While any does, the app's own keys and
//!   mouse buttons (navigation, zoom) are the field's to bind ([`capture_listens`]). Each
//!   listening field marks every pass, so one that stops does not clear another's mark.
//! - [`mark_popup`]: a menu, a list or a popover that is open. What lies under it leaves the keys to it
//!   ([`popup_is_open`]). They are layers of our own, which egui's `Popup::is_any_open` does not know.
//! - [`mark_area`]: a part of the app that add-ons can stand in, by its name. Who draws a map of the
//!   window reads where it is ([`area`]).
//!
//! Views mark every pass they draw; the readers see the marks of this pass and the last, so a
//! view that stops marking stops counting one pass later. No call at the start of a frame is
//! needed: the first mark of a pass moves the last pass's marks aside.

use egui::{Context, Id, Pos2, Rect, Ui};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    SelfZoom,
    Clipping,
    Capture,
    Popup,
    /// The part of the app with this name.
    Area(Id),
}

#[derive(Clone, Default)]
struct Marks {
    pass: u64,
    current: Vec<(Kind, Rect)>,
    previous: Vec<(Kind, Rect)>,
}

fn store_id() -> Id {
    Id::unique("ui-theme surfaces")
}

/// `rect` (clipped to what `ui` shows) zooms itself; a self-zooming surface also cuts its
/// content at its edges.
pub fn mark_self_zoom(ui: &Ui, rect: Rect) {
    mark(ui, Kind::SelfZoom, rect);
}

/// `rect` (clipped to what `ui` shows) cuts its content at its edges by design.
pub fn mark_clipping(ui: &Ui, rect: Rect) {
    mark(ui, Kind::Clipping, rect);
}

/// `rect` (clipped to what `ui` shows) is a hotkey field that listens for the next key or button.
pub fn mark_capturing(ui: &Ui, rect: Rect) {
    mark(ui, Kind::Capture, rect);
}

/// A menu, a list or a popover stands open at `rect` in the window.
pub fn mark_popup(ctx: &Context, rect: Rect) {
    mark_in(ctx, Kind::Popup, rect);
}

/// `rect` (clipped to what `ui` shows) is the app's own `area`.
pub fn mark_area(ui: &Ui, area: &str, rect: Rect) {
    mark(ui, Kind::Area(Id::unique(area)), rect);
}

/// Where the app's own `area` was drawn this pass or the last.
pub fn area(ctx: &Context, area: &str) -> Option<Rect> {
    let wanted = Kind::Area(Id::unique(area));
    marked(ctx).into_iter().find_map(|(kind, rect)| (kind == wanted).then_some(rect))
}

/// A hotkey field listened this pass or the last: the app's own shortcuts stand down.
pub fn capture_listens(ctx: &Context) -> bool {
    marked(ctx).iter().any(|(kind, _)| *kind == Kind::Capture)
}

/// A menu, a list or a popover was open this pass or the last.
pub fn popup_is_open(ctx: &Context) -> bool {
    marked(ctx).iter().any(|(kind, _)| *kind == Kind::Popup)
}

/// A self-zooming surface lies under `pos`.
pub fn zooms_itself_at(ctx: &Context, pos: Pos2) -> bool {
    marked(ctx).iter().any(|(kind, rect)| *kind == Kind::SelfZoom && rect.contains(pos))
}

/// A self-zooming surface holds `rect` (a focused widget).
pub fn zooms_itself_around(ctx: &Context, rect: Rect) -> bool {
    marked(ctx).iter().any(|(kind, surface)| *kind == Kind::SelfZoom && surface.contains_rect(rect))
}

/// Every region marked this pass or the last that cuts its content by design.
pub fn clipping_regions(ctx: &Context) -> Vec<Rect> {
    marked(ctx)
        .into_iter()
        .filter(|(kind, _)| matches!(kind, Kind::SelfZoom | Kind::Clipping))
        .map(|(_, rect)| rect)
        .collect()
}

fn mark(ui: &Ui, kind: Kind, rect: Rect) {
    let shown = rect.intersect(ui.clip_rect());
    if shown.is_positive() {
        mark_in(ui.ctx(), kind, shown);
    }
}

fn mark_in(ctx: &Context, kind: Kind, rect: Rect) {
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|data| {
        let marks = data.get_temp_mut_or_default::<Marks>(store_id());
        if marks.pass != pass {
            let current = std::mem::take(&mut marks.current);
            marks.previous = if marks.pass + 1 == pass { current } else { Vec::new() };
            marks.pass = pass;
        }
        marks.current.push((kind, rect));
    });
}

/// The marks of this pass and the last.
fn marked(ctx: &Context) -> Vec<(Kind, Rect)> {
    let pass = ctx.cumulative_pass_nr();
    ctx.data(|data| {
        let Some(marks) = data.get_temp::<Marks>(store_id()) else {
            return Vec::new();
        };
        if marks.pass == pass {
            marks.current.iter().chain(&marks.previous).copied().collect()
        } else if marks.pass + 1 == pass {
            marks.current
        } else {
            Vec::new()
        }
    })
}

#[cfg(test)]
mod tests {
    use egui::{Context, RawInput, Rect, pos2};

    use super::{
        area, clipping_regions, mark_area, mark_clipping, mark_self_zoom, zooms_itself_at,
    };

    #[test]
    fn marks_count_for_their_pass_and_the_next_only() {
        let ctx = Context::default();
        let timeline = Rect::from_min_max(pos2(0.0, 300.0), pos2(400.0, 380.0));
        let inside = pos2(200.0, 340.0);
        let mut seen = Vec::new();
        for step in 0..4 {
            let mut output = ctx.run_ui(RawInput::default(), |ui| {
                seen.push(zooms_itself_at(ui.ctx(), inside));
                if step == 0 {
                    mark_self_zoom(ui, timeline);
                    mark_clipping(ui, timeline);
                }
            });
            // No renderer takes the font atlas here.
            output.textures_delta.clear();
        }
        assert_eq!(seen, [false, true, false, false], "read at the start of the next pass");
        assert!(clipping_regions(&ctx).is_empty(), "stale marks are gone");
    }

    #[test]
    fn an_area_is_where_it_was_drawn_as_far_as_it_shows() {
        let ctx = Context::default();
        let window = Rect::from_min_max(pos2(0.0, 0.0), pos2(400.0, 300.0));
        let rail = Rect::from_min_max(pos2(0.0, 56.0), pos2(80.0, 900.0));
        let input = RawInput { screen_rect: Some(window), ..RawInput::default() };
        let mut output = ctx.run_ui(input, |ui| mark_area(ui, "app/rail", rail));
        // No renderer takes the font atlas here.
        output.textures_delta.clear();
        assert_eq!(area(&ctx, "app/rail"), Some(rail.with_max_y(300.0)));
        assert_eq!(area(&ctx, "app/wall"), None);
        assert!(clipping_regions(&ctx).is_empty(), "an area is no reason to cut words");
    }
}
