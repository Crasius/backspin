//! The inspector's sections of a layer, as its add-on describes them
//! (`backspin_contract::layer::Section`).
//!
//! - **A row** is one value of the look, or what the app holds: the part's size, which leaves the look
//!   alone, and the set of pieces a layer shows. Another set keeps the pieces' size and the part's
//!   centre; every piece stands at its home or at the place the user gave it, which a set keeps, and
//!   a line under the row says that some piece has one. "Custom" is listed while the user showed or
//!   hid a piece themselves.
//! - **A slider** stands at whole numbers of its own unit and writes the value they stand for
//!   ([`stand`], [`value_of`]). One over many powers of ten is logarithmic, and one that can fit the
//!   clip by itself has a switch before it; its own value starts at the clip's, so switching does not
//!   jump.
//! - **A colour** picked while its strength is 0 gets all of it, so it shows.
//! - **A row that needs another value** is there while that one is something ([`is_something`]), and a
//!   section with states shows the rows of the one its head's switch chose.
//!
//! A changed value makes the look the user's own ("Custom" in the section).

use backspin_contract::layer::{
    Control, Layer, LayerChoice, Row, Section, Slider, Swatch, Value, Values, from_hex,
};
use bsp_i18n::{decimal, message};
use bsp_model::clip::overlay::{LayerLook, SIZE_PERCENT, Style, height_at};
use egui::{Color32, Id, Ui, vec2};
use ui_theme::theme;
use ui_widgets::controls::{dropdown, swatches, toggles};

use super::{Memo, VALUE, float, note, percent, range, row, section, segments, slide, whole};
use crate::layers::{LayerOf, kept};
use crate::pieces::set_of;
use crate::rules::CUSTOM;
use crate::{Ctx, Target};

/// The switch of a section's states in its head: a word of seven letters whole with the segments'
/// room beside it.
pub(super) const STATE_WIDTH: f32 = 148.0;
/// From here on a number on a logarithmic track is written in thousands ("12k"), so the field's
/// narrow column holds every value whole.
const THOUSANDS: f64 = 10_000.0;

/// The value texts of a layer's rows, and which state each of its sections shows.
#[derive(Default)]
pub(super) struct Texts {
    rows: Vec<Memo<u64>>,
    states: Vec<usize>,
}

/// The entry `at` of `all`, made when it is not there.
fn at<K: Default>(all: &mut Vec<K>, at: usize) -> &mut K {
    if all.len() <= at {
        all.resize_with(at + 1, K::default);
    }
    &mut all[at]
}

fn number(values: &Values, key: &str) -> f64 {
    match values.get(key) {
        Some(Value::Number(number)) => *number,
        _ => 0.0,
    }
}

fn text<'a>(values: &'a Values, key: &str) -> &'a str {
    match values.get(key) {
        Some(Value::Text(text)) => text,
        _ => "",
    }
}

/// Whether the value of `key` is something, for a row that needs it: a switch that is on, a number
/// above 0, a choice that is not the first of its row.
fn is_something(layer: &Layer, values: &Values, key: &str) -> bool {
    match values.get(key) {
        None => false,
        Some(Value::Switch(is_on)) => *is_on,
        Some(Value::Number(number)) => *number > 0.0,
        Some(Value::Text(text)) => {
            let rows = layer.sections.iter().flat_map(|section| &section.rows);
            let mut firsts = rows.filter_map(|row| match &row.does {
                Control::Choice { key: own, choices, .. } if own == key => choices.first(),
                _ => None,
            });
            firsts.next().is_none_or(|first| first.value != *text)
        }
    }
}

/// Where `slider` stands for `value`.
fn stand(slider: &Slider, value: f64) -> f64 {
    if slider.is_log {
        value.max(f64::MIN_POSITIVE).log10()
    } else if (slider.keeps - 1.0).abs() < f64::EPSILON {
        value
    } else {
        (value / slider.keeps).round()
    }
}

/// The value `slider` writes when the user leaves it at `to`.
fn value_of(slider: &Slider, to: f32) -> f64 {
    let (least, most) = (slider.min * slider.keeps, slider.max * slider.keeps);
    if slider.is_log {
        return f64::from(whole(10.0_f32.powf(to))).clamp(slider.min, slider.max);
    }
    let mut stands = f64::from(whole(to));
    if slider.snaps && slider.step >= 1.0 {
        stands = ((stands + (slider.step / 2.0).floor()) / slider.step).floor() * slider.step;
    }
    // Half of a value rounds up, whatever the last bit of the factor says.
    ((stands * slider.keeps * 1e4).round() / 1e4).round().clamp(least, most)
}

/// The number written beside `slider` at `value`, with the fewest decimals that say it, or with
/// those its steps have.
fn figure(slider: &Slider, value: f64, is_level: bool) -> String {
    if slider.is_log {
        return if value < THOUSANDS {
            format!("{value:.0}")
        } else {
            format!("{}k", ((value + 500.0) / 1000.0).floor())
        };
    }
    let shown = stand(slider, value) / slider.shows;
    let places = |number: f64| {
        (0..2).find(|places| {
            let whole = number * 10_f64.powi(*places);
            (whole - whole.round()).abs() < 1e-6
        })
    };
    let places = places(if is_level { slider.step / slider.shows } else { shown }).unwrap_or(2);
    decimal(shown, usize::try_from(places).unwrap_or(0))
}

/// What stands beside `slider` at `value`: "0.9 s".
pub(super) fn shown(slider: &Slider, value: f64) -> String {
    if value <= 0.0 && !slider.zero.is_empty() {
        return slider.zero.clone();
    }
    let figure = figure(slider, value, false);
    if slider.unit.is_empty() { figure } else { format!("{figure}\u{a0}{}", slider.unit) }
}

/// What `layer` is in one line (`LayerWords::sums_up`), in `look` with so many pieces shown.
pub(super) fn sums_up(layer: &LayerOf, look: &LayerLook, count: usize) -> String {
    let values = layer.values(&look.style);
    let set = layer.pieces().and_then(|pieces| pieces.sets.get(set_of(pieces, look)?));
    let set = match look.pieces {
        Some(_) => CUSTOM.get(),
        None => set.map_or("", |set| set.label.as_str()),
    };
    let mut said = vec![("set", set.into()), ("count", count.into())];
    for row in layer.layer().sections.iter().flat_map(|section| &section.rows) {
        match &row.does {
            Control::Slider(own) => {
                said.push((&own.key, figure(own, number(&values, &own.key), true).into()));
            }
            Control::Choice { key, choices, .. } => {
                let value = text(&values, key);
                let label = choices.iter().find(|own| own.value == value).or(choices.first());
                said.push((key, label.map_or("", |own| own.label.as_str()).into()));
            }
            _ => {}
        }
    }
    message::said(&layer.layer().words.sums_up, &said)
}

/// What the rows read of the frame beside the values.
struct Around<'a> {
    layer: &'a LayerOf,
    look: &'a LayerLook,
    /// The clip's keyboard did not say how far its keys were pressed.
    lacks_depth: bool,
    /// What fits the clip's mouse.
    reach: f64,
    percent: u32,
}

/// What the user changed on one frame.
struct Asked {
    values: Values,
    size: f32,
    set: Option<String>,
}

/// The sections of `layer`, the first of the inspector unless a picked piece's stands above. What
/// the user changed goes into the overlay edited.
pub(super) fn sections<T: Target>(
    ui: &mut Ui,
    ctx: &mut Ctx<'_, T>,
    layer: &LayerOf,
    is_first: bool,
) {
    let look = layer.look(ctx.target.overlay()).clone();
    let before = layer.values(&look.style);
    let default = layer.layer().spot.height.max(1);
    let percent = u32::from(look.place.percent_of(default));
    let input = ctx.source.map(|source| source.input);
    let around = Around {
        layer,
        look: &look,
        lacks_depth: input.is_some_and(|input| !input.has_depth),
        reach: input.map_or(0.0, |input| f64::from(input.reach)),
        percent,
    };
    let mut asked = Asked { values: before.clone(), size: float(percent), set: None };
    let texts = ctx.edit.texts.rows.entry(layer.part).or_default();
    let mut first_row = 0;
    for (index, part) in layer.layer().sections.iter().enumerate() {
        let is_first = is_first && index == 0;
        let mut rows = Rows { sliders: ctx.sliders, texts: &mut texts.rows, first_row };
        if part.states.is_empty() {
            section(
                ui,
                &part.label,
                is_first,
                |_| {},
                |ui| {
                    rows.show(ui, (&around, part, 0), &mut asked);
                },
            );
        } else {
            let state = at(&mut texts.states, index);
            state_switch(ui, rows.sliders, (part, is_first), state);
            rows.show(ui, (&around, part, *state), &mut asked);
            super::section_foot(ui);
        }
        first_row += part.rows.len();
    }
    let percent_now = whole(asked.size);
    if asked.values == before && percent_now == percent && asked.set.is_none() {
        return;
    }
    ctx.target.change(|overlay| {
        let look = layer.look_mut(overlay);
        if asked.values != before {
            look.style = Style::Custom(kept(&asked.values));
        }
        if percent_now != percent {
            let to = u16::try_from(percent_now).unwrap_or(SIZE_PERCENT.1);
            look.place.height = height_at(default, to);
        }
        if let Some(set) = asked.set {
            (look.set, look.pieces) = (set, None);
        }
    });
}

/// The head of a section with states: its switch chooses which one's rows are there.
fn state_switch(
    ui: &mut Ui,
    sliders: &mut Vec<Id>,
    (part, is_first): (&Section, bool),
    state: &mut usize,
) {
    let labels: Vec<&str> = part.states.iter().map(String::as_str).collect();
    let mut chosen = (*state).min(labels.len() - 1);
    let aside = |ui: &mut Ui| {
        ui.allocate_ui_with_layout(
            vec2(STATE_WIDTH, super::ROW),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| segments(ui, sliders, (&part.label, &labels), &mut chosen),
        );
    };
    super::section_head(ui, &part.label, is_first, aside);
    *state = chosen;
}

/// The rows of one section with what they borrow of the frame.
struct Rows<'a> {
    sliders: &'a mut Vec<Id>,
    texts: &'a mut Vec<Memo<u64>>,
    /// The number of the section's first row among the layer's.
    first_row: usize,
}

impl Rows<'_> {
    fn show(
        &mut self,
        ui: &mut Ui,
        (around, part, state): (&Around<'_>, &Section, usize),
        asked: &mut Asked,
    ) {
        for (index, own) in part.rows.iter().enumerate() {
            let is_of_state = part.states.is_empty() || usize::from(own.state) == state;
            let needs = own.needs.as_deref();
            let layer = around.layer.layer();
            if !is_of_state || needs.is_some_and(|key| !is_something(layer, &asked.values, key)) {
                continue;
            }
            self.one(ui, (around, own, self.first_row + index), asked);
        }
    }

    fn one(
        &mut self,
        ui: &mut Ui,
        (around, own, index): (&Around<'_>, &Row, usize),
        asked: &mut Asked,
    ) {
        let (name, values) = (own.name(), &mut asked.values);
        match &own.does {
            Control::Size => {
                let shown = at(self.texts, index)
                    .of(u64::from(around.percent), |own| percent(u32::try_from(own).unwrap_or(0)));
                let span = range((u32::from(SIZE_PERCENT.0), u32::from(SIZE_PERCENT.1)));
                row(ui, &own.label, |ui| {
                    slide(ui, self.sliders, (name, shown), &mut asked.size, (span, 5.0))
                });
            }
            Control::Set => asked.set = set_row(ui, around, own),
            Control::Switch { key } => {
                let mut is_on = matches!(values.get(key), Some(Value::Switch(true)));
                row(ui, &own.label, |ui| {
                    if toggles::switch_compact(ui, &mut is_on, name).changed() {
                        values.insert(key.clone(), Value::Switch(is_on));
                    }
                });
            }
            Control::Choice { key, choices, is_list } => {
                let picked = row(ui, &own.label, |ui| {
                    choice(ui, self.sliders, (own, choices, *is_list), text(values, key))
                });
                if let Some(picked) = picked {
                    values.insert(key.clone(), Value::Text(picked));
                }
            }
            Control::Slider(slider) => {
                let memo = at(self.texts, index);
                row(ui, &own.label, |ui| {
                    slider_row(ui, (self.sliders, memo), (slider, name, around.reach), values);
                });
            }
            Control::Colors { key, colors, strength } => {
                let picked = row(ui, &own.label, |ui| colours(ui, name, colors, text(values, key)));
                if let Some(swatch) = picked {
                    values.insert(key.clone(), Value::Text(swatch.value.clone()));
                    values.extend(swatch.also.iter().cloned());
                    if let Some(strength) =
                        strength.as_ref().filter(|own| number(values, own) <= 0.0)
                    {
                        values.insert(strength.clone(), Value::Number(255.0));
                    }
                }
            }
            Control::NoDepth(words) => {
                if around.lacks_depth {
                    note(ui, words);
                }
            }
        }
    }
}

/// The row of a layer's sets of pieces, and the line under it while some piece has a place of its
/// own; the set it asked for.
fn set_row(ui: &mut Ui, around: &Around<'_>, own: &Row) -> Option<String> {
    let pieces = around.layer.pieces()?;
    let is_custom = around.look.pieces.is_some();
    let mut listed: Vec<&str> = pieces.sets.iter().map(|set| set.label.as_str()).collect();
    let mut chosen =
        if is_custom { listed.len() } else { set_of(pieces, around.look).unwrap_or(0) };
    // "Custom" is listed only while the pieces are the user's: it names a state.
    if is_custom {
        listed.push(CUSTOM.get());
    }
    let picked = row(ui, &own.label, |ui| {
        let look = dropdown::Look::Panel(ui.available_width());
        dropdown::choose(ui, look, &listed, &mut chosen, own.name())
    });
    if !around.look.places.is_empty() {
        note(ui, &pieces.words.moved);
    }
    picked.then(|| pieces.sets.get(chosen)).flatten().map(|set| set.id.clone())
}

/// One of `choices`, now `value`; the one the user picked.
fn choice(
    ui: &mut Ui,
    sliders: &mut Vec<Id>,
    (own, choices, is_list): (&Row, &[LayerChoice], bool),
    value: &str,
) -> Option<String> {
    let labels: Vec<&str> = choices.iter().map(|own| own.label.as_str()).collect();
    let mut chosen = choices.iter().position(|own| own.value == value).unwrap_or(0);
    let is_picked = if is_list {
        let look = dropdown::Look::Panel(ui.available_width());
        dropdown::choose(ui, look, &labels, &mut chosen, own.name())
    } else {
        segments(ui, sliders, (own.name(), &labels), &mut chosen)
    };
    is_picked.then(|| choices.get(chosen)).flatten().map(|own| own.value.clone())
}

/// A slider's row (module doc, A slider).
fn slider_row(
    ui: &mut Ui,
    (sliders, memo): (&mut Vec<Id>, &mut Memo<u64>),
    (slider, name, reach): (&Slider, &str, f64),
    values: &mut Values,
) {
    let set = |values: &mut Values, to: f64| {
        values.insert(slider.key.clone(), Value::Number(to));
    };
    let mut value = number(values, &slider.key);
    if let Some(fits) = &slider.fits {
        let mut is_auto = value <= 0.0;
        if toggles::switch_compact(ui, &mut is_auto, &fits.name).changed() {
            value = if is_auto { 0.0 } else { reach.max(slider.min) };
            set(values, value);
        }
        if is_auto {
            let palette = theme::palette(ui.ctx());
            super::words(ui, &fits.word, (super::value_font(), palette.text_secondary), VALUE);
            return;
        }
    }
    let text = memo.of(value.to_bits(), |bits| shown(slider, f64::from_bits(bits)));
    let mut stands = ui_theme::narrow(stand(slider, value));
    let ends = [slider.min, slider.max]
        .map(|own| ui_theme::narrow(if slider.is_log { own.log10() } else { own }));
    let scale = (ends[0]..=ends[1], ui_theme::narrow(slider.step));
    if slide(ui, sliders, (name, text), &mut stands, scale) {
        set(values, value_of(slider, stands));
    }
}

/// A row of swatches, `value` ringed; the one the user picked.
fn colours<'a>(ui: &mut Ui, name: &str, offered: &'a [Swatch], value: &str) -> Option<&'a Swatch> {
    let shown: Vec<(Color32, &str)> = offered
        .iter()
        .map(|own| {
            let [red, green, blue] = from_hex(&own.value).unwrap_or_default();
            (Color32::from_rgb(red, green, blue), own.label.as_str())
        })
        .collect();
    let chosen = offered.iter().position(|own| own.value == value);
    offered.get(swatches::swatches(ui, &shown, chosen, name)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The numbers a slider stands at and writes: whole percent of an alpha of 255, whole pixels of
    /// a value in tenths, steps that a pointer's drag is rounded to, and a logarithmic track.
    #[test]
    fn a_slider_writes_the_value_its_number_stands_for() {
        let strength = Slider::new("alpha", (0.0, 100.0), 5.0).keeps(2.55).shows(1.0, "%");
        for percent in 0..=100_u8 {
            let value = value_of(&strength, f32::from(percent));
            let whole = (u32::from(percent) * 255 + 50) / 100;
            assert_eq!(value, f64::from(whole), "{percent} %");
            assert_eq!(stand(&strength, value), f64::from(percent));
        }
        assert_eq!(shown(&strength, 140.0), "55\u{a0}%");
        let corners = Slider::new("corners", (0.0, 22.0), 1.0).keeps(10.0).shows(1.0, "px");
        assert_eq!((value_of(&corners, 7.4), shown(&corners, 80.0)), (70.0, "8\u{a0}px".into()));
        let steps = |slider| Slider { snaps: true, ..slider };
        let length = steps(Slider::new("ms", (100.0, 5_000.0), 100.0).shows(1_000.0, "s"));
        assert_eq!((value_of(&length, 949.0), value_of(&length, 950.0)), (900.0, 1_000.0));
        assert_eq!([900.0, 1_000.0].map(|ms| shown(&length, ms)), ["0.9\u{a0}s", "1\u{a0}s"]);
        assert_eq!(figure(&length, 1_000.0, true), "1.0", "as its steps are written");
        let width = steps(Slider::new("width", (10.0, 60.0), 5.0).shows(10.0, "px"));
        assert_eq!((value_of(&width, 12.0), value_of(&width, 13.0)), (10.0, 15.0));
        let counts = Slider { is_log: true, ..Slider::new("counts", (50.0, 200_000.0), 0.01) };
        assert_eq!(value_of(&counts, 3.0), 1_000.0);
        assert_eq!(value_of(&counts, 9.0), 200_000.0);
        let written = [50.0, 9_999.0, 12_345.0, 200_000.0].map(|own| shown(&counts, own));
        assert_eq!(written, ["50", "9999", "12k", "200k"]);
        let glow = Slider { zero: "Off".into(), ..corners };
        assert_eq!(shown(&glow, 0.0), "Off");
    }
}
