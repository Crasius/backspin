//! A number the user steps or types:
//!
//! - [`number`]: the stepper (`super::stepper`) whose value is an editor. A click on the value
//!   selects it for typing; Enter or a click elsewhere takes what was typed, Escape puts the value
//!   back, and words that are no number put it back too. A typed value is clamped to the setting's
//!   range and rounded to the decimals it shows; a comma counts as the decimal point, and a paste
//!   works as in any field. The signs step to the next multiple of the step, so 97 steps to
//!   100 and 95.
//! - [`rate`]: a bitrate as such a number in a unit the user picks beside it (kbit/s, Mbit/s,
//!   Gbit/s, MB/s). The unit only changes how the rate shows; the rate stays what it was. Until the
//!   user picks one the unit fits the rate ([`RateUnit::fitting`]), and the pick is kept for the
//!   setting while the program runs (egui's memory; our own choice: no settings file holds a way of
//!   showing a number).
//!
//! The stepper's width follows its card's column (`crate::layout::column`): every stepper of a
//! card is as wide as the widest, so their left edges line up.

use bsp_i18n::{language, t};
use bsp_model::units::Bitrate;
use egui::text::{CCursor, CCursorRange};
use egui::text_edit::TextEditState;
use egui::{Id, Key, Rect, Sense, Stroke, StrokeKind, TextEdit, Ui, pos2, vec2};
use ui_theme::theme::{self, tokens};

use super::dropdown::{self, Look};
use super::stepper::{CELL, cells, fitted_width, value_font};

/// What a [`number`] shows and how it moves.
#[derive(Clone, Copy, Debug)]
pub struct Number<'a> {
    pub value: f64,
    /// The least and the most the setting takes.
    pub range: (f64, f64),
    /// What a sign adds or takes away.
    pub step: f64,
    /// The decimals shown and kept at most.
    pub decimals: u8,
    /// The value's name for screen readers ("Upload speed limit").
    pub name: &'a str,
    /// The names of the minus and plus buttons.
    pub signs: (&'a str, &'a str),
}

/// A number stepper at least `width` wide (module doc); the new value when the user moved it.
pub fn number(ui: &mut Ui, number: &Number<'_>, width: f32) -> Option<f64> {
    let palette = theme::palette(ui.ctx());
    let current = rounded(number.value, number.decimals);
    let shown = format(current, number.decimals);
    let width = fitted_width(ui, &shown, width, &palette);
    let (rect, _) = ui.allocate_exact_size(vec2(width, tokens::ROW_CONTROL), Sense::hover());
    let id = ui.make_persistent_id(("ui_widgets number", number.name));
    let steps = cells(ui, (id, rect), number.signs, &palette);
    let cell = CELL;
    let room = Rect::from_min_max(
        pos2(rect.left() + cell + 1.0, rect.top()),
        pos2(rect.right() - cell - 1.0, rect.bottom()),
    );
    let words = (shown.as_str(), number.name);
    let typed = editor(ui, (id.with("value"), room, rect), words, number.range.0 < 0.0);
    let stepped = if steps.less.clicked() {
        Some(step(current, number.step, false))
    } else if steps.more.clicked() {
        Some(step(current, number.step, true))
    } else {
        None
    };
    typed
        .or(stepped)
        .map(|value| rounded(value.clamp(number.range.0, number.range.1), number.decimals))
        .filter(|value| (value - current).abs() > f64::EPSILON)
}

/// A whole count as a [`number`] stepping by one, `low` to `high`, named `names.0` with the signs
/// `names.1`; whether the user changed it.
pub fn count(
    ui: &mut Ui,
    value: &mut u32,
    (low, high): (u32, u32),
    (name, signs): (&str, (&str, &str)),
    width: f32,
) -> bool {
    let spec = Number {
        value: f64::from(*value),
        range: (f64::from(low), f64::from(high)),
        step: 1.0,
        decimals: 0,
        name,
        signs,
    };
    let Some(picked) = number(ui, &spec, width) else { return false };
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a whole number clamped to two u32 bounds"
    )]
    let picked = picked as u32;
    let changed = picked != *value;
    *value = picked;
    changed
}

/// The value's editor in `room` under `id` (module doc), ringed on the stepper's `frame` while it
/// has the focus; what the user typed, once taken.
fn editor(
    ui: &mut Ui,
    (id, room, frame): (Id, Rect, Rect),
    (shown, name): (&str, &str),
    may_be_negative: bool,
) -> Option<f64> {
    let palette = theme::palette(ui.ctx());
    let draft = id.with("draft");
    // The draft, not the focus, says what is being typed: a click elsewhere takes the focus
    // before the editor runs, and what was typed is still to be taken then.
    let mut text =
        ui.data(|data| data.get_temp::<String>(draft)).unwrap_or_else(|| shown.to_owned());
    let font = value_font();
    let line = ui.fonts_mut(|fonts| fonts.row_height(&font));
    let slot = Rect::from_center_size(room.center(), vec2(room.width().max(0.0), line));
    let response = crate::within(ui, slot, |ui| {
        ui.add(
            TextEdit::singleline(&mut text)
                .id(id)
                .frame(egui::Frame::NONE)
                .margin(egui::Margin::ZERO)
                .font(font)
                .text_color(palette.text_primary)
                .align(egui::Align2::CENTER_TOP)
                .desired_width(slot.width()),
        )
    });
    ui.ctx().accesskit_node_builder(response.id, |node| node.set_label(name));
    if response.gained_focus() {
        // The whole value selected: what the user types replaces it.
        let mut state = TextEditState::load(ui.ctx(), id).unwrap_or_default();
        let all = CCursorRange::two(CCursor::new(0), CCursor::new(text.chars().count()));
        state.cursor.set_char_range(Some(all));
        state.store(ui.ctx(), id);
    }
    if response.has_focus() {
        let ring = Stroke::new(tokens::RING_WIDTH, palette.accent);
        ui.painter().rect_stroke(frame, tokens::RADIUS_CONTROL, ring, StrokeKind::Inside);
        crate::focus::drew_own_ring(ui.ctx(), response.id);
        ui.data_mut(|data| data.insert_temp(draft, text.clone()));
    }
    if !response.lost_focus() {
        if !response.has_focus() {
            // A draft left by an editor that went away while it was typed in.
            ui.data_mut(|data| data.remove::<String>(draft));
        }
        return None;
    }
    ui.data_mut(|data| data.remove::<String>(draft));
    if ui.input(|input| input.key_pressed(Key::Escape)) {
        return None;
    }
    parse(&text, may_be_negative)
}

/// The number in `text` ("250", "1.2", "1,2"); `None` for anything else, and for one below zero
/// where the setting has none.
fn parse(text: &str, may_be_negative: bool) -> Option<f64> {
    let value: f64 = text.trim().replace(',', ".").parse().ok()?;
    (value.is_finite() && (may_be_negative || value >= 0.0)).then_some(value)
}

/// `value` with at most `decimals` decimals in the language's sign, trailing zeros left off
/// ("0.25", "250").
fn format(value: f64, decimals: u8) -> String {
    let fixed = format!("{value:.*}", usize::from(decimals));
    if fixed.contains('.') {
        let short = fixed.trim_end_matches('0').trim_end_matches('.');
        short.replace('.', language().decimal.encode_utf8(&mut [0; 4]))
    } else {
        fixed
    }
}

fn rounded(value: f64, decimals: u8) -> f64 {
    let scale = 10_f64.powi(i32::from(decimals));
    (value * scale).round() / scale
}

/// The next multiple of `step` above (`up`) or below `value`.
fn step(value: f64, step: f64, up: bool) -> f64 {
    // A hair of slack, so a value on the grid that float division left just off it moves one.
    let at = value / step;
    let next = if up { (at + 1e-9).floor() + 1.0 } else { (at - 1e-9).ceil() - 1.0 };
    next * step
}

/// The units a [`rate`] shows in (module doc).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RateUnit {
    Kbit,
    #[default]
    Mbit,
    Gbit,
    MByte,
}

impl RateUnit {
    pub const ALL: [Self; 4] = [Self::Kbit, Self::Mbit, Self::Gbit, Self::MByte];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Kbit => "kbit/s",
            Self::Mbit => "Mbit/s",
            Self::Gbit => "Gbit/s",
            Self::MByte => "MB/s",
        }
    }

    /// Bits a second in one of the unit.
    const fn bps(self) -> f64 {
        match self {
            Self::Kbit => 1e3,
            Self::Mbit => 1e6,
            Self::Gbit => 1e9,
            Self::MByte => 8e6,
        }
    }

    /// A sign's step and the decimals shown, in the unit (our own numbers).
    const fn steps(self) -> (f64, u8) {
        match self {
            Self::Kbit => (100.0, 0),
            Self::Mbit => (5.0, 1),
            Self::Gbit => (0.1, 2),
            Self::MByte => (1.0, 1),
        }
    }

    /// The unit `rate` reads best in: kbit/s under 1 Mbit/s, Gbit/s from 1 Gbit/s.
    pub fn fitting(rate: Bitrate) -> Self {
        match rate.as_bps() {
            0..1_000_000 => Self::Kbit,
            1_000_000..1_000_000_000 => Self::Mbit,
            _ => Self::Gbit,
        }
    }
}

/// What a [`rate`] is. Its parts take a settings row's widths: the stepper's and the dropdown's
/// (`tokens::ROW_STEPPER_WIDTH`, `tokens::PANEL_DROPDOWN_WIDTH`).
#[derive(Clone, Copy, Debug)]
pub struct Rate<'a> {
    /// The rate's name ("Upload speed limit"); its unit's dropdown is "`name` unit".
    pub name: &'a str,
    pub range: (Bitrate, Bitrate),
    pub signs: (&'a str, &'a str),
}

/// [`rate`] in bits a second, from `low` to `high`, named `name` with the signs `signs`; the new
/// one when the user changed it. For who has no [`Bitrate`].
pub fn bits(
    ui: &mut Ui,
    bps: f64,
    (low, high): (f64, f64),
    (name, signs): (&str, (&str, &str)),
) -> Option<f64> {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to what a rate holds"
    )]
    let of = |bps: f64| Bitrate::from_bps(bps.round().clamp(0.0, f64::from(u32::MAX)) as u32);
    let mut shown = of(bps);
    let spec = Rate { name, range: (of(low), of(high)), signs };
    rate(ui, &mut shown, &spec).then(|| f64::from(shown.as_bps()))
}

/// A bitrate as a [`number`] in a unit beside it (module doc), laid out right to left as a settings
/// row's controls are: the unit at the right. Whether the user changed the rate.
pub fn rate(ui: &mut Ui, rate: &mut Bitrate, spec: &Rate<'_>) -> bool {
    let unit_id = ui.make_persistent_id(("ui_widgets rate unit", spec.name));
    let mut unit =
        ui.data(|data| data.get_temp::<RateUnit>(unit_id)).unwrap_or(RateUnit::fitting(*rate));
    let labels = RateUnit::ALL.map(RateUnit::label);
    let mut at = RateUnit::ALL.iter().position(|each| *each == unit).unwrap_or(1);
    let unit_name = t!("rate.unit", name = spec.name);
    if dropdown::choose(ui, Look::PANEL, &labels, &mut at, &unit_name)
        && let Some(picked) = RateUnit::ALL.get(at)
    {
        unit = *picked;
    }
    ui.data_mut(|data| data.insert_temp(unit_id, unit));
    let (step, decimals) = unit.steps();
    let (low, high) = spec.range;
    let shown = Number {
        value: f64::from(rate.as_bps()) / unit.bps(),
        range: (f64::from(low.as_bps()) / unit.bps(), f64::from(high.as_bps()) / unit.bps()),
        step,
        decimals,
        name: spec.name,
        signs: spec.signs,
    };
    let Some(value) = number(ui, &shown, tokens::ROW_STEPPER_WIDTH) else { return false };
    let bps = (value * unit.bps()).round().clamp(f64::from(low.as_bps()), f64::from(high.as_bps()));
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to the range of two u32 rates above"
    )]
    let picked = Bitrate::from_bps(bps as u32);
    let changed = picked != *rate;
    *rate = picked;
    changed
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use bsp_model::units::Bitrate;
    use egui::accesskit::Role;
    use egui::{Align, Key, Layout, vec2};
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    use super::{Rate, format, parse, rate, step};

    #[test]
    fn the_words_and_the_steps_of_a_number() {
        assert_eq!(format(0.25, 2), "0.25");
        assert_eq!(format(250.0, 1), "250");
        assert_eq!(format(1.2, 2), "1.2");
        assert_eq!(parse(" 1,2 ", false), Some(1.2));
        assert_eq!(parse("fast", true), None);
        assert_eq!(parse("-3", false), None);
        assert_eq!(parse("-3", true), Some(-3.0));
        assert!((step(97.0, 5.0, true) - 100.0).abs() < 1e-9);
        assert!((step(97.0, 5.0, false) - 95.0).abs() < 1e-9);
        assert!((step(100.0, 5.0, false) - 95.0).abs() < 1e-9);
        assert!((step(0.3, 0.1, true) - 0.4).abs() < 1e-9);
    }

    fn harness(stored: &Rc<Cell<Bitrate>>) -> Harness<'static> {
        let shared = Rc::clone(stored);
        Harness::builder()
            .with_size(vec2(600.0, 120.0))
            .with_context_setup(|ctx| {
                ui_theme::test_support::install(ctx);
                crate::install(ctx);
            })
            .build_ui(move |ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let mut value = shared.get();
                    let spec = Rate {
                        name: "Upload speed limit",
                        range: (Bitrate::from_mbps(1), Bitrate::from_mbps(4000)),
                        signs: ("Slower", "Faster"),
                    };
                    if rate(ui, &mut value, &spec) {
                        shared.set(value);
                    }
                });
            })
    }

    fn typed(harness: &mut Harness<'_>, text: &str, key: Key) {
        harness.get_by_role_and_label(Role::TextInput, "Upload speed limit").click();
        harness.run();
        harness.get_by_role_and_label(Role::TextInput, "Upload speed limit").type_text(text);
        harness.run();
        harness.key_press(key);
        harness.run();
    }

    fn shown(harness: &Harness<'_>) -> String {
        let node = harness.get_by_role_and_label(Role::TextInput, "Upload speed limit");
        node.value().unwrap_or_default()
    }

    /// Type a rate, change its unit, type in that unit; words that are no number and Escape leave
    /// the rate as it was.
    #[test]
    fn a_typed_rate_is_taken_in_the_unit_shown_and_garbage_reverts() {
        let stored = Rc::new(Cell::new(Bitrate::from_mbps(97)));
        let mut harness = harness(&stored);
        harness.run();
        assert_eq!(shown(&harness), "97");
        typed(&mut harness, "250", Key::Enter);
        assert_eq!(stored.get(), Bitrate::from_mbps(250));
        harness.get_by_label("Upload speed limit unit").click();
        harness.run();
        harness.get_by_label("Gbit/s").click();
        harness.run();
        assert_eq!(shown(&harness), "0.25", "the unit changes the words only");
        assert_eq!(stored.get(), Bitrate::from_mbps(250));
        typed(&mut harness, "1.2", Key::Enter);
        assert_eq!(stored.get(), Bitrate::from_mbps(1200));
        typed(&mut harness, "lots", Key::Enter);
        assert_eq!(stored.get(), Bitrate::from_mbps(1200), "garbage reverts");
        assert_eq!(shown(&harness), "1.2");
        typed(&mut harness, "3", Key::Escape);
        assert_eq!(stored.get(), Bitrate::from_mbps(1200), "Escape reverts");
        typed(&mut harness, "9", Key::Enter);
        assert_eq!(stored.get(), Bitrate::from_mbps(4000), "clamped to the range");
        harness.get_by_label("Slower").click();
        harness.run();
        assert_eq!(stored.get(), Bitrate::from_mbps(3900), "the signs step in the unit");
    }
}
