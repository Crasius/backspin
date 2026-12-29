//! Controls of a settings page that hold a value of their own kind: a secret to type in, a rate
//! with its unit, a time of the day; and the word that shows for a moment when something is done.
//!
//! **A secret stays in the app.** What is typed is in egui's memory under the view and the
//! secret's name ([`Typed`]) for as long as its field is on the screen. The add-on hears whether
//! something stands there, and a button that names it sends it to the host, which has Windows keep
//! it ([`keep`]).

use std::time::Duration;

use backspin_contract::view::{Node, On, State, Value};
use bsp_i18n::t;
use bsp_view::Id;
use egui::{Context, Response, Sense, Ui, vec2};
use ui_theme::theme::{icons, motion, tokens};
use ui_widgets::controls::number;
use ui_widgets::controls::stepper::stepper;

use crate::controls::{field, name};
use crate::painter::{Drawer, Hand};
use crate::stage::eid;

/// How long a [`flash`] stands before it is gone (the library's own moment).
const MOMENT: f64 = 2.4;
/// The minutes of an hour and the hours of a day.
const HOUR: u16 = 60;
const DAY: u16 = 24;

/// What is typed into a secret's field.
#[derive(Clone, Default)]
struct Typed {
    text: String,
    /// The pass that drew it last.
    drawn_in: u64,
}

fn typed_id(view: Id, secret: &str) -> egui::Id {
    eid(view.with(("secret", secret)))
}

/// The field of the secret `own`: its name, its placeholder and whether its letters show.
pub(crate) fn secret(
    d: &mut Drawer<'_, '_>,
    ui: &mut Ui,
    node: &Node,
    (own, placeholder, is_shown): (&str, &str, bool),
) -> Response {
    let (at, pass) = (typed_id(d.stage.id, own), ui.ctx().cumulative_pass_nr());
    let typed = ui.data_mut(|data| data.remove_temp::<Typed>(at));
    let mut typed = typed.filter(|typed| typed.drawn_in + 1 >= pass).unwrap_or_default();
    let was_empty = typed.text.is_empty();
    let named = (placeholder, name(d, node));
    let size = field::room(ui, node, 1);
    let response = if is_shown {
        ui_widgets::controls::field::text_field(ui, &mut typed.text, named, size)
    } else {
        ui_widgets::controls::field::secret_field(ui, &mut typed.text, named, size)
    };
    if typed.text.is_empty() != was_empty {
        d.act(node, On::Change, Value::Bool(was_empty));
    }
    d.is_in(node, State::Empty, typed.text.is_empty());
    typed.drawn_in = pass;
    ui.data_mut(|data| data.insert_temp(at, typed));
    response
}

/// Has the host keep what is typed into the fields of `secrets`, all of them or, while one is
/// empty, none, and empties them.
pub(crate) fn keep(hand: &Hand<'_, '_>, ctx: &Context, secrets: &[String]) {
    let take = |own: &String| {
        let typed = ctx.data_mut(|data| data.remove_temp::<Typed>(typed_id(hand.id, own)));
        typed.unwrap_or_default().text
    };
    let all: Vec<String> = secrets.iter().map(take).collect();
    if all.iter().any(|text| text.is_empty() || text.contains(['\n', '\r'])) {
        return;
    }
    let values = secrets.iter().cloned().zip(all).collect();
    hand.painter.places.keep_secrets(&hand.added.addon, values);
}

/// What the signs of the number `node` are called.
pub(crate) fn signs(d: &Drawer<'_, '_>, node: &Node) -> [String; 2] {
    let of_name = || {
        let name = name(d, node);
        [t!("number.less", name), t!("number.more", name)]
    };
    node.look.signs.clone().unwrap_or_else(of_name)
}

/// A rate in bits a second and the unit it is shown in, from the right end of a settings row.
pub(crate) fn rate(
    d: &mut Drawer<'_, '_>,
    ui: &mut Ui,
    node: &Node,
    id: Id,
    (theirs, min, max): (f64, f64, f64),
) {
    let shown = d.shown(ui, id, &theirs);
    let [less, more] = signs(d, node);
    let names = (name(d, node), (less.as_str(), more.as_str()));
    if let Some(now) = number::bits(ui, shown, (min, max), names) {
        d.changed(ui, id, (&theirs, now));
        d.act(node, On::Change, Value::Number(now));
    }
}

/// A time of the day whose signs go by whole hours, around midnight too.
pub(crate) fn hour(d: &mut Drawer<'_, '_>, ui: &mut Ui, node: &Node, id: Id, theirs: u16) {
    let minute = d.shown(ui, id, &theirs);
    let (hour, rest) = (minute / HOUR % DAY, minute % HOUR);
    let [less, more] = signs(d, node);
    let shown = format!("{hour:02}:{rest:02}");
    let step = stepper(ui, &shown, (&less, &more), tokens::ROW_STEPPER_WIDTH);
    let moved = if step.less.clicked() {
        (hour + DAY - 1) % DAY
    } else if step.more.clicked() {
        (hour + 1) % DAY
    } else {
        return;
    };
    d.changed(ui, id, (&theirs, moved * HOUR));
    d.act(node, On::Change, Value::Number(f64::from(moved * HOUR)));
}

/// What is remembered of a [`flash`].
#[derive(Clone, Copy, Default)]
struct Seen {
    times: u32,
    /// When it began, on the frame's clock.
    since: Option<f64>,
}

/// `text` and a check mark for a moment, once `times` has risen since it was first drawn.
pub(crate) fn flash(ui: &mut Ui, id: Id, (text, times): (&str, u32)) {
    let (at, now) = (eid(id.with("flash")), ui.input(|input| input.time));
    let known = ui.data(|data| data.get_temp::<Seen>(at));
    let mut seen = known.unwrap_or(Seen { times, since: None });
    if times > seen.times {
        seen.since = Some(now);
    }
    seen.times = times;
    let left = seen.since.map(|since| MOMENT - (now - since)).filter(|left| *left > 0.0);
    if text.is_empty() || left.is_none() {
        seen.since = None;
    }
    ui.data_mut(|data| data.insert_temp(at, seen));
    if let (Some(left), Some(_)) = (left, seen.since) {
        let ink = ui_theme::theme::palette(ui.ctx()).success;
        ui.multiply_opacity(opacity(ui.ctx(), left));
        ui.label(egui::RichText::new(text).color(ink));
        let side = icons::SIZE_SMALL;
        let (rect, _) = ui.allocate_exact_size(vec2(side, side), Sense::hover());
        icons::paint(ui.painter(), icons::CHECK, rect.center(), side, ink);
    }
}

/// Whole until its last [`motion::SLOW`], then fading; under reduced motion whole to its end. Asks
/// for the frame where the fade starts, and for frames while it fades.
fn opacity(ctx: &Context, left: f64) -> f32 {
    let fade = f64::from(motion::seconds(ctx, motion::SLOW));
    if left > fade {
        ctx.request_repaint_after(Duration::from_secs_f64(left - fade));
        return 1.0;
    }
    ctx.request_repaint();
    ui_theme::narrow((left / fade).clamp(0.0, 1.0))
}
