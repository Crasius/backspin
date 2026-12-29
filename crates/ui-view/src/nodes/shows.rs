//! What a view shows as one piece that is no shape: the place of what is on its way, a code to scan.

use std::sync::Arc;

use bsp_i18n::t;
use bsp_view::Id;
use egui::accesskit::Role;
use egui::{Color32, CornerRadius, Rect, Ui, Vec2, vec2};
use ui_theme::theme::{self, tokens};
use ui_widgets::controls::slider;
use ui_widgets::feedback::skeleton::{self, Loading};

use crate::nodes::words;
use crate::painter::Hand;
use crate::stage::eid;

/// The light modules around a code its readers need.
const QUIET: i32 = 4;

/// How far something is, in the theme's accent or a colour of the add-on's own.
pub(crate) fn bar(
    ui: &mut Ui,
    (part, place): (Option<f32>, Rect),
    name: &str,
    own: Option<Color32>,
) {
    let ink = own.unwrap_or_else(|| theme::palette(ui.ctx()).accent);
    ui_widgets::within(ui, place, |ui| {
        slider::progress_bar_in(ui, part, place.size(), (name, ink));
    });
}

pub(crate) fn skeleton(hand: &Hand<'_, '_>, ui: &Ui, rect: Rect, radius: CornerRadius) {
    skeleton::paint(ui, rect, radius, Loading { id: eid(hand.id), generation: 0 });
}

/// A QR code's dark modules as runs of a row: the row, where one starts and how long it is.
#[derive(Clone)]
struct Code {
    data: u64,
    side: i32,
    runs: Arc<Vec<(i32, i32, i32)>>,
}

/// The code of `data`, made once per node and text; `None` for more than a code holds.
fn modules(ui: &Ui, id: Id, data: &str) -> Option<Code> {
    let id = eid(id.with("qr"));
    let hash = egui::epaint::util::hash(data);
    if let Some(known) = ui.data(|all| all.get_temp::<Code>(id)).filter(|own| own.data == hash) {
        return Some(known);
    }
    let made = qrcodegen::QrCode::encode_text(data, qrcodegen::QrCodeEcc::Medium).ok()?;
    let side = made.size();
    let mut runs = Vec::new();
    for y in 0..side {
        let mut start = None;
        for x in 0..=side {
            match (made.get_module(x, y), start) {
                (true, None) => start = Some(x),
                (false, Some(from)) => {
                    runs.push((y, from, x - from));
                    start = None;
                }
                _ => {}
            }
        }
    }
    let own = Code { data: hash, side, runs: Arc::new(runs) };
    ui.data_mut(|all| all.insert_temp(id, own.clone()));
    Some(own)
}

/// The code on a white plate in every theme: a phone reads dark on light only. Its modules are whole
/// pixels, so their edges stay sharp.
pub(crate) fn code(ui: &Ui, (id, name): (Id, &str), data: &str, rect: Rect) {
    words::name(ui, rect, Role::Image, if name.is_empty() { t!("qr") } else { name });
    let Some(code) = modules(ui, id, data).filter(|_| ui.is_rect_visible(rect)) else { return };
    let scale = ui.ctx().pixels_per_point();
    #[expect(clippy::cast_precision_loss, reason = "a code has at most 177 modules")]
    let points = |modules: i32| modules as f32;
    let all = points(code.side + 2 * QUIET);
    let module = ((rect.width() * scale / all).floor().max(1.0)) / scale;
    ui.painter().rect_filled(rect, tokens::RADIUS_CONTROL, Color32::WHITE);
    let own = module * points(code.side);
    let start = ((rect.center() - Vec2::splat(own / 2.0)).to_vec2() * scale).round() / scale;
    let mut mesh = egui::Mesh::default();
    for (y, x, length) in code.runs.iter() {
        let at = start.to_pos2() + module * vec2(points(*x), points(*y));
        let run = Rect::from_min_size(at, module * vec2(points(*length), 1.0));
        mesh.add_colored_rect(run, Color32::BLACK);
    }
    ui.painter().add(mesh);
}
