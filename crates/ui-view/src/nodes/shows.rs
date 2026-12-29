//! What a view shows as one piece: a number and what it counts, how far something is, content that
//! is on its way, nothing yet, a QR code, a drawing.

use std::sync::Arc;

use backspin_contract::drawing::Drawing;
use backspin_contract::view::{Align, Kind, Node};
use bsp_i18n::t;
use egui::accesskit::Role;
use egui::{Color32, Galley, Id, Rect, Ui, Vec2, pos2, vec2};
use ui_theme::text;
use ui_theme::theme::fonts::{self, TextWeight};
use ui_theme::theme::tokens::{self, TypeRole};
use ui_widgets::controls::slider;
use ui_widgets::feedback::skeleton::{self, Loading};
use ui_widgets::feedback::states;

use crate::nodes::words;
use crate::painter::Drawer;
use crate::{drawing, layout, look};

/// A number over its words.
const STAT_GAP: f32 = tokens::SPACE_2XS;
/// How high a progress bar stands, and how wide it likes to be.
const BAR: f32 = 6.0;
const BAR_WIDTH: f32 = tokens::PANEL_DROPDOWN_WIDTH;
/// A skeleton without a size: a line of text.
const SKELETON: Vec2 = vec2(160.0, 16.0);
/// The parts of an empty state: between them, and the widest its sentence runs.
const EMPTY_GAP: f32 = tokens::SPACE_M;
const EMPTY_WIDTH: f32 = 560.0;
/// A QR code's side, and the light modules around it its readers need.
const QR: f32 = 200.0;
const QUIET: i32 = 4;

/// The size of a node of this module in a room `width` wide.
pub(crate) fn size<'d>(
    d: &mut Drawer<'d, '_>,
    ui: &Ui,
    node: &'d Node,
    id: Id,
    width: f32,
) -> Vec2 {
    match &node.kind {
        Kind::Stat { value, label } => {
            let (value, label) = stat(d, ui, node, (value, label), width);
            vec2(value.size().x.max(label.size().x), value.size().y + STAT_GAP + label.size().y)
        }
        Kind::Progress(_) => vec2(BAR_WIDTH, BAR),
        Kind::Skeleton => SKELETON,
        Kind::Empty { title, text, .. } => {
            let room = width.min(EMPTY_WIDTH);
            let (title, text) = empty(d, ui, (title, text), (room, egui::Align::Min));
            let mut own = vec2(title.size().x.max(text.size().x), states::TOP_OFFSET);
            own.y += tokens::STATE_MARK + EMPTY_GAP + title.size().y + EMPTY_GAP + text.size().y;
            if node.children.iter().any(|child| child.kind != Kind::Nothing) {
                own.y += EMPTY_GAP + ways(d, ui, node, id).1;
            }
            own
        }
        Kind::Qr(_) => Vec2::splat(node.look.width.or(node.look.height).unwrap_or(QR).min(width)),
        Kind::Drawing(Drawing { size, .. }) | Kind::Board { size, .. } => {
            let [own, high] = *size;
            let own = if own > 0.0 { vec2(own, high) } else { vec2(1.0, 1.0) };
            match (node.look.width, node.look.height) {
                (Some(width), None) => own * (width / own.x),
                (None, Some(height)) => own * (height / own.y.max(1.0)),
                _ if node.look.grow > 0.0 && width.is_finite() => own * (width / own.x),
                _ if own.x > width => own * (width / own.x),
                _ => own,
            }
        }
        _ => Vec2::ZERO,
    }
}

pub(crate) fn draw<'d>(d: &mut Drawer<'d, '_>, ui: &mut Ui, node: &'d Node, id: Id, rect: Rect) {
    match &node.kind {
        Kind::Stat { value, label } => {
            words::name(ui, rect, Role::Label, &format!("{value} {label}"));
            let (value, label) = stat(d, ui, node, (value, label), rect.width());
            let left = |galley: &Galley| {
                let room = rect.width() - galley.size().x;
                rect.left() + if d.is_centred { room / 2.0 } else { 0.0 }
            };
            let (first, second) = (left(&value), left(&label));
            let below = rect.top() + value.size().y + STAT_GAP;
            let ink = look::tone(node.look.tone, &d.palette).unwrap_or(d.palette.text_primary);
            ui.painter().galley(pos2(first, rect.top()), value, ink);
            ui.painter().galley(pos2(second, below), label, d.palette.text_secondary);
        }
        Kind::Progress(part) => {
            let hint = &node.look.hint;
            let name = if hint.is_empty() { t!("progress") } else { hint };
            let bar = Rect::from_center_size(rect.center(), vec2(rect.width(), BAR));
            ui_widgets::within(ui, bar, |ui| slider::progress_bar(ui, *part, bar.width(), name));
        }
        Kind::Skeleton => {
            let radius = if node.look.is_round {
                tokens::RADIUS_PILL
            } else if rect.height() > tokens::ROW_CONTROL {
                tokens::RADIUS_MEDIUM
            } else {
                tokens::RADIUS_SMALL
            };
            skeleton::paint(ui, rect, radius.into(), Loading { id: d.id, generation: 0 });
        }
        Kind::Empty { icon, title, text } => {
            draw_empty(d, ui, node, id, (look::icon(icon), (title, text), rect));
        }
        Kind::Qr(data) => draw_qr(ui, node, id, (data, rect)),
        Kind::Drawing(own) => {
            if !node.look.hint.is_empty() {
                words::name(ui, rect, Role::Image, &node.look.hint);
            }
            let mut ink = drawing::Ink {
                palette: &d.palette,
                addon: &d.added.addon,
                pictures: &mut *d.painter.pictures,
            };
            drawing::paint(ui.painter(), rect, own, &mut ink);
        }
        _ => {}
    }
}

type Lines = (Arc<Galley>, Arc<Galley>);

fn stat(
    d: &Drawer<'_, '_>,
    ui: &Ui,
    node: &Node,
    (value, label): (&str, &str),
    width: f32,
) -> Lines {
    let ink = look::tone(node.look.tone, &d.palette).unwrap_or(d.palette.text_primary);
    let font = egui::FontId::new(TypeRole::Title.size(), fonts::family(TextWeight::Semibold));
    let value = text::line(ui, value, font, ink, width);
    let label = text::line(ui, label, TypeRole::Small.font(), d.palette.text_secondary, width);
    (value, label)
}

fn empty(
    d: &Drawer<'_, '_>,
    ui: &Ui,
    (title, words): (&str, &str),
    (width, align): (f32, egui::Align),
) -> Lines {
    let place = (width, usize::MAX, align);
    let title = (title, (TypeRole::Lead.font(), d.palette.text_primary));
    let words = (words, (TypeRole::Body.font(), d.palette.text_secondary));
    (text::wrapped(ui, title.0, title.1, place), text::wrapped(ui, words.0, words.1, place))
}

/// The ways out of an empty state in one row: how wide and how high.
fn ways<'d>(d: &mut Drawer<'d, '_>, ui: &Ui, node: &'d Node, id: Id) -> (f32, f32) {
    let mut size = (0.0_f32, 0.0_f32);
    for (child, id) in layout::children(node, id) {
        let width = layout::wide(d, ui, child, id);
        let gap = if size.0 > 0.0 { EMPTY_GAP } else { 0.0 };
        size = (size.0 + gap + width, size.1.max(layout::high(d, ui, child, id, width)));
    }
    size
}

/// Nothing here yet, as the app's own pages say it (`ui_widgets::feedback::states`): from the left,
/// or in the middle where the view centres.
fn draw_empty<'d>(
    d: &mut Drawer<'d, '_>,
    ui: &mut Ui,
    node: &'d Node,
    id: Id,
    (icon, said, rect): (ui_theme::theme::icons::Icon, (&str, &str), Rect),
) {
    let is_centred = d.is_centred || node.look.align == Align::Center;
    let align = if is_centred { egui::Align::Center } else { egui::Align::Min };
    let room = rect.width().min(EMPTY_WIDTH);
    let (title, words) = empty(d, ui, said, (room, align));
    let x = |width: f32| if is_centred { rect.center().x - width / 2.0 } else { rect.left() };
    // A centred text is laid out around its own middle.
    let text_x = if is_centred { rect.center().x } else { rect.left() };
    let mut top = rect.top() + states::TOP_OFFSET;
    let mark =
        Rect::from_min_size(pos2(x(tokens::STATE_MARK), top), Vec2::splat(tokens::STATE_MARK));
    ui.painter().circle_filled(mark.center(), tokens::STATE_MARK / 2.0, d.palette.raise);
    let ink = d.palette.text_secondary;
    ui_widgets::glyph::paint(ui, icon, mark.center(), tokens::ICON_STATE, ink);
    top = mark.bottom() + EMPTY_GAP;
    let spoken = Rect::from_min_size(
        pos2(rect.left(), top),
        vec2(rect.width(), title.size().y + EMPTY_GAP + words.size().y),
    );
    words::name(ui, spoken, Role::Label, &format!("{}. {}", said.0, said.1));
    let title_high = title.size().y;
    ui.painter().galley(pos2(text_x, top), title, d.palette.text_primary);
    top += title_high + EMPTY_GAP;
    let words_high = words.size().y;
    ui.painter().galley(pos2(text_x, top), words, ink);
    top += words_high + EMPTY_GAP;
    let (width, height) = ways(d, ui, node, id);
    let mut left = x(width);
    for (child, id) in layout::children(node, id) {
        let own = layout::wide(d, ui, child, id);
        let place = Rect::from_min_size(pos2(left, top), vec2(own, height));
        layout::draw(d, ui, child, id, place);
        left += own + EMPTY_GAP;
    }
}

/// A QR code's dark modules as runs of a row: the row, where one starts and how long it is.
#[derive(Clone)]
struct Code {
    data: u64,
    side: i32,
    runs: Arc<Vec<(i32, i32, i32)>>,
}

/// The code of `data`, made once per node and text; `None` for more than a code holds.
fn code(ui: &Ui, id: Id, data: &str) -> Option<Code> {
    let id = id.with("qr");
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
fn draw_qr(ui: &Ui, node: &Node, id: Id, (data, rect): (&str, Rect)) {
    let hint = &node.look.hint;
    words::name(ui, rect, Role::Image, if hint.is_empty() { t!("qr") } else { hint });
    let Some(code) = code(ui, id, data).filter(|_| ui.is_rect_visible(rect)) else { return };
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
