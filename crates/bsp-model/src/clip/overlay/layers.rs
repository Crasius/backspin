//! The way between an overlay as the app works with it ([`InputOverlay`]) and its file ([`File`]).
//!
//! - **The two layers of the file.** The mouse and the keyboard were the app's own before add-ons
//!   drew them. This module is the one place that knows which two layers they are now.
//! - **The values of a look** have the names of the file's, in one level: a colour is `#rrggbb`, the
//!   opacity of one `<name>_alpha`, and a group's values begin with its name (`idle_key`).

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::{
    Cap, CapKey, CapPlace, CapPreset, File, InputOverlay, KeyPos, KeysPart, KeysPreset, KeysStyle,
    LayerLook, MouseCap, MousePart, MousePreset, MouseStyle, Piece, PiecePlace, Style, Values,
};

/// The two layers the file knows by name.
const MOUSE: &str = "mouse-overlay/pad";
const KEYS: &str = "keyboard-overlay/keys";

impl From<File> for InputOverlay {
    fn from(File { on, mouse, keys, mut layers, films }: File) -> Self {
        layers.insert(MOUSE.to_owned(), of_mouse(&mouse));
        layers.insert(KEYS.to_owned(), of_keys(&keys));
        Self { on, layers, films }
    }
}

impl From<InputOverlay> for File {
    fn from(InputOverlay { on, mut layers, films }: InputOverlay) -> Self {
        let mouse = layers.remove(MOUSE).map(|own| to_mouse(&own)).unwrap_or_default();
        let keys = layers.remove(KEYS).map(to_keys).unwrap_or_default();
        Self { on, mouse, keys, layers, films }
    }
}

fn of_mouse(part: &MousePart) -> LayerLook {
    let style = match &part.style {
        MouseStyle::Preset(preset) => Style::Preset(id_of(preset)),
        MouseStyle::Custom(look) => Style::Custom(flat(&look.normalized())),
    };
    LayerLook { on: part.on, style, ..LayerLook::at(part.place) }
}

fn to_mouse(own: &LayerLook) -> MousePart {
    let style = match &own.style {
        Style::Preset(id) => MouseStyle::Preset(named::<MousePreset>(id)),
        Style::Custom(values) => MouseStyle::Custom(deep(values)),
    };
    MousePart { on: own.on, place: own.place, style }
}

fn of_keys(part: &KeysPart) -> LayerLook {
    let style = match &part.style {
        KeysStyle::Preset(preset) => Style::Preset(id_of(preset)),
        KeysStyle::Custom(look) => Style::Custom(flat(&look.normalized())),
    };
    let piece = |cap: &Cap| Piece { id: piece_id(cap.key), label: cap.label.clone() };
    let place = |own: &CapPlace| PiecePlace { id: piece_id(own.key), cell: own.cell };
    LayerLook {
        on: part.on,
        place: part.place,
        style,
        set: id_of(&part.preset),
        pieces: part.caps.as_ref().map(|caps| caps.iter().map(piece).collect()),
        places: part.places.iter().map(place).collect(),
    }
}

fn to_keys(own: LayerLook) -> KeysPart {
    let style = match &own.style {
        Style::Preset(id) => KeysStyle::Preset(named::<KeysPreset>(id)),
        Style::Custom(values) => KeysStyle::Custom(deep(values)),
    };
    let cap = |piece: Piece| Some(Cap { key: key_of(&piece.id)?, label: piece.label });
    let place = |own: PiecePlace| Some(CapPlace { key: key_of(&own.id)?, cell: own.cell });
    KeysPart {
        on: own.on,
        place: own.place,
        style,
        preset: named::<CapPreset>(&own.set),
        caps: own.pieces.map(|pieces| pieces.into_iter().filter_map(cap).collect()),
        places: own.places.into_iter().filter_map(place).collect(),
    }
}

/// The name a choice has in the file, which is its id.
fn id_of(choice: &impl Serialize) -> String {
    match serde_json::to_value(choice) {
        Ok(Value::String(id)) => id,
        _ => String::new(),
    }
}

/// The choice with that name; the first one for a name the file does not know.
fn named<T: for<'de> Deserialize<'de> + Default>(id: &str) -> T {
    serde_json::from_value(json!(id)).unwrap_or_default()
}

/// The piece of a cap: `k17` is the key with the bits 17, a cap of the mouse goes by its name.
fn piece_id(key: CapKey) -> String {
    match key {
        CapKey::Key(key) => format!("k{}", key.bits()),
        CapKey::Mouse(cap) => id_of(&cap),
    }
}

fn key_of(id: &str) -> Option<CapKey> {
    if let Some(bits) = id.strip_prefix('k').and_then(|bits| bits.parse().ok()) {
        return Some(CapKey::Key(KeyPos::from_bits(bits)));
    }
    serde_json::from_value::<MouseCap>(json!(id)).ok().map(CapKey::Mouse)
}

/// How a value that is one of two shapes in the file is one number here: counts, 0 for automatic.
const SENSITIVITY: (&str, &str, &str) = ("sensitivity", "counts", "counts_per_pad");

/// A look of the file in one level (module doc, The values of a look).
fn flat(look: &impl Serialize) -> Values {
    let mut values = Values::new();
    if let Ok(Value::Object(own)) = serde_json::to_value(look) {
        flatten("", own, &mut values);
    }
    values
}

fn flatten(group: &str, own: Map<String, Value>, values: &mut Values) {
    let (sensitivity, counts, own_counts) = SENSITIVITY;
    for (name, value) in own {
        if name == sensitivity {
            let own = value.get(own_counts).cloned().unwrap_or_else(|| json!(0));
            values.insert(counts.to_owned(), own);
            continue;
        }
        let name = format!("{group}{name}");
        match value {
            Value::Object(own) => flatten(&format!("{name}_"), own, values),
            Value::Array(channels) => {
                let channel = |at: usize| channels.get(at).and_then(Value::as_u64).unwrap_or(0);
                let hex = format!("#{:02x}{:02x}{:02x}", channel(0), channel(1), channel(2));
                if let Some(alpha) = channels.get(3) {
                    values.insert(format!("{name}_alpha"), alpha.clone());
                }
                values.insert(name, json!(hex));
            }
            value => drop(values.insert(name, value)),
        }
    }
}

/// The look of the file with these values; one that is missing, or does not read, is the default's.
fn deep<T: Serialize + for<'de> Deserialize<'de> + Default>(values: &Values) -> T {
    let Ok(Value::Object(mut look)) = serde_json::to_value(T::default()) else {
        return T::default();
    };
    deepen("", &mut look, values);
    serde_json::from_value(Value::Object(look)).unwrap_or_default()
}

fn deepen(group: &str, look: &mut Map<String, Value>, values: &Values) {
    let (sensitivity, counts, own_counts) = SENSITIVITY;
    for (name, value) in look {
        if name == sensitivity {
            if let Some(counts) = values.get(counts).and_then(Value::as_u64).filter(|own| *own > 0)
            {
                *value = json!({ own_counts: counts });
            }
            continue;
        }
        let name = format!("{group}{name}");
        match value {
            Value::Object(own) => deepen(&format!("{name}_"), own, values),
            Value::Array(channels) => {
                let color = values.get(&name).and_then(Value::as_str).and_then(from_hex);
                for (channel, own) in channels.iter_mut().zip(color.into_iter().flatten()) {
                    *channel = json!(own);
                }
                let alpha = values.get(&format!("{name}_alpha"));
                if let (Some(own), Some(alpha)) = (channels.get_mut(3), alpha) {
                    *own = alpha.clone();
                }
            }
            value => {
                let is_alike = |own: &&Value| match value {
                    Value::Bool(_) => own.is_boolean(),
                    Value::Number(_) => own.is_u64(),
                    _ => own.is_string(),
                };
                if let Some(own) = values.get(&name).filter(is_alike) {
                    *value = own.clone();
                }
            }
        }
    }
}

fn from_hex(text: &str) -> Option<[u8; 3]> {
    let digits = text.strip_prefix('#')?.as_bytes();
    let digit = |at: usize| char::from(*digits.get(at)?).to_digit(16);
    let channel = |at: usize| u8::try_from(digit(at)? * 16 + digit(at + 1)?).ok();
    (digits.len() == 6).then_some(())?;
    Some([channel(0)?, channel(2)?, channel(4)?])
}

#[cfg(test)]
mod tests {
    use super::super::{CapCell, KeyFont, KeysLook, MouseLook, Place, Rgb, Sensitivity};
    use super::*;

    /// An overlay with something of the user's in every part.
    fn own() -> File {
        let w = CapKey::Key(KeyPos::W);
        let wheel = CapKey::Mouse(MouseCap::WheelUp);
        let mut file = File { on: true, ..File::default() };
        file.mouse.on = false;
        file.mouse.place = Place { x: 1200, y: 3400, height: 1102 };
        file.mouse.style = MouseStyle::Custom(MouseLook {
            sensitivity: Sensitivity::CountsPerPad(4321),
            plate: Rgb(1, 2, 3).with_alpha(4),
            colour: Rgb(0xff, 0, 0x10),
            ..MousePreset::Heat.look()
        });
        let mut look = KeysPreset::Edge.look();
        look.pressed.text = Rgb(9, 8, 7).with_alpha(6);
        look.idle.outline_width = 5;
        file.keys.style = KeysStyle::Custom(look);
        file.keys.preset = CapPreset::Mmo;
        file.keys.caps = Some(vec![Cap { key: w, label: Some("Go".to_owned()) }, Cap::of(wheel)]);
        file.keys.places = vec![CapPlace { key: w, cell: CapCell { x: 8, y: 4, w: 6, h: 4 } }];
        let place = Place { x: 5000, y: 500, height: 900 };
        let other = LayerLook {
            style: Style::Custom([("size".to_owned(), json!(3))].into()),
            set: "clock".to_owned(),
            ..LayerLook::at(place)
        };
        file.layers.insert("clock/face".to_owned(), other);
        file
    }

    #[test]
    fn an_overlay_comes_back_from_its_layers_as_it_was() {
        for file in [File::default(), own()] {
            assert_eq!(File::from(InputOverlay::from(file.clone())), file);
        }
        let every_look = MousePreset::ALL.map(|preset| MouseStyle::Custom(preset.look()));
        for style in every_look {
            let part = MousePart { style, ..MousePart::default() };
            assert_eq!(to_mouse(&of_mouse(&part)), part);
        }
        for style in KeysPreset::ALL.map(|preset| KeysStyle::Custom(preset.look())) {
            let part = KeysPart { style, ..KeysPart::default() };
            assert_eq!(to_keys(of_keys(&part)), part);
        }
    }

    #[test]
    fn a_looks_values_have_one_level_and_the_names_of_the_file() {
        let overlay = InputOverlay::from(own());
        let Style::Custom(mouse) = &overlay.layers[MOUSE].style else { panic!("its own values") };
        assert_eq!((&mouse["counts"], &mouse["plate"]), (&json!(4321), &json!("#010203")));
        assert_eq!((&mouse["plate_alpha"], &mouse["mode"]), (&json!(4), &json!("spring")));
        let keys = &overlay.layers[KEYS];
        let Style::Custom(look) = &keys.style else { panic!("its own values") };
        assert_eq!(look["pressed_text"], json!("#090807"));
        assert_eq!((&look["idle_outline_width"], &look["bold"]), (&json!(5), &json!(false)));
        let ids: Vec<&str> = keys.pieces.iter().flatten().map(|own| own.id.as_str()).collect();
        assert_eq!((ids.as_slice(), keys.set.as_str()), (["k17", "wheel_up"].as_slice(), "mmo"));
        assert_eq!(InputOverlay::default().layers[KEYS].style, Style::Preset("fill".to_owned()));
    }

    /// What does not read costs that value and no other.
    #[test]
    fn a_value_that_does_not_read_is_the_defaults() {
        let values: Values = [
            ("gap", json!("wide")),
            ("bold", json!(true)),
            ("glow", json!("#12345")),
            ("font", json!("segoe_ui")),
        ]
        .map(|(name, value)| (name.to_owned(), value))
        .into();
        let look: KeysLook = deep(&values);
        let wanted = KeysLook { bold: true, font: KeyFont::SegoeUi, ..look };
        assert_eq!((look, look.gap), (wanted, KeysLook::default().gap));
        assert_eq!(look.glow, KeysLook::default().glow);
    }

    /// An earlier version reads the file, and this one reads that version's.
    #[test]
    fn the_file_has_no_new_name_while_no_other_add_on_has_a_layer() {
        let file = serde_json::to_value(InputOverlay::default()).unwrap();
        let names: Vec<&String> = file.as_object().unwrap().keys().collect();
        assert_eq!(names, ["keys", "mouse", "on"]);
        let whole = serde_json::to_string(&InputOverlay::from(own())).unwrap();
        assert_eq!(serde_json::from_str::<InputOverlay>(&whole).unwrap(), own().into());
    }
}
