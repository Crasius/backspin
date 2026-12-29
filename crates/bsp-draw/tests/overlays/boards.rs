//! Boards of the keyboard layer for the tests, and what is drawn of one, taken apart.

use backspin_contract::drawing::Shape;
use backspin_contract::layer::Placed;
use bsp_draw::mesh::{Between, Mesh};
use bsp_input::keys::{KeyNames, label};
use bsp_model::clip::overlay::KeyPos;
use keyboard_overlay::board::{Cap, SPACE};
use keyboard_overlay::caps::{box_of, draw};
use keyboard_overlay::inspector;
use keyboard_overlay::keys::CapState;
use keyboard_overlay::look::{KeysBackdrop, KeysLook};

use crate::walked;

/// The sets of keys.
pub const SETS: [&str; 7] =
    ["minimal", "movement", "shooter", "moba", "mmo", "racing", "left_hand"];

/// The caps of a board, as the app places them where the user moved none.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub caps: Vec<Placed>,
    /// Its width and height in quarters of a key.
    pub grid: [u16; 2],
}

/// The caps `ids` at their homes, with the names a keyboard without its own has.
pub fn arrange(ids: &[String]) -> Layout {
    let mut layer = inspector::layer();
    let pieces = layer.pieces.as_mut().unwrap();
    let set = pieces.sets.iter_mut().find(|set| set.id == pieces.set).unwrap();
    set.pieces = ids.to_vec();
    let mut drawn = layer.at_first(1080.0);
    for piece in &mut drawn.pieces {
        if let Some(Cap::Key(key)) = keyboard_overlay::board::cap_of(&piece.id) {
            let name = label(KeyPos::from_bits(key.0), &KeyNames::default());
            assert_eq!(name.is_empty(), key == SPACE);
            piece.label = name;
        }
    }
    Layout { caps: drawn.pieces, grid: drawn.grid }
}

/// A set's caps, and states in which the game got the keys named and they are pressed `depth` deep.
pub fn board(set: &str, pressed: &[KeyPos], depth: f32) -> (Layout, Vec<CapState>) {
    let sets = inspector::layer().pieces.unwrap().sets;
    let layout = arrange(&sets.iter().find(|own| own.id == set).unwrap().pieces);
    let state = |cap: &Placed| {
        if pressed.iter().any(|key| cap.id == id_of(*key)) {
            CapState { down: true, press: 1.0, depth, ..CapState::SETTLED }
        } else {
            CapState::SETTLED
        }
    };
    let states = layout.caps.iter().map(state).collect();
    (layout, states)
}

fn id_of(key: KeyPos) -> String {
    format!("k{}", key.bits())
}

/// The index of `key`'s cap in `layout`.
pub fn cap_of(layout: &Layout, key: KeyPos) -> usize {
    layout.caps.iter().position(|cap| cap.id == id_of(key)).unwrap()
}

/// A word on a cap.
#[derive(Clone, Debug, PartialEq)]
pub struct LabelBox {
    /// The cap's index in the layout.
    pub cap: usize,
    pub text: String,
    pub centre: [f32; 2],
    pub text_px: f32,
    pub max_width: f32,
    pub colour: [u8; 4],
    /// The rows of the cap the text shows in, top and bottom.
    pub clip_y: [f32; 2],
    /// The whole percent it reads in place of the cap's label.
    pub percent: Option<u8>,
}

/// The plate behind the caps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plate {
    pub min: [f32; 2],
    pub max: [f32; 2],
    pub radius: f32,
    pub blurred: bool,
}

/// The keyboard at one time.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CapsMesh {
    pub mesh: Mesh,
    pub labels: Vec<LabelBox>,
    /// Each cap's box, in the layout's order.
    pub boxes: Vec<[[f32; 2]; 2]>,
    pub backdrop: Option<Plate>,
    pub size: [f32; 2],
}

/// Draws `layout` in `states` into `out`, with a key `key_px` pixels wide.
pub fn caps(
    out: &mut CapsMesh,
    layout: &Layout,
    states: &[CapState],
    look: &KeysLook,
    key_px: f32,
) {
    let size = layout.grid.map(|side| f32::from(side) / 4.0 * key_px);
    let drawing = draw(&layout.caps, states, look, (size, key_px));
    let boxes: Vec<_> = layout.caps.iter().map(|cap| box_of(cap.cell, look, key_px)).collect();
    let (mesh, between) = walked(&drawing);
    let word = |own: &Between<'_>| {
        let Between::Word(word) = own else { panic!("{own:?}") };
        let holds = |[min, max]: &[[f32; 2]; 2]| {
            (0..2).all(|axis| (min[axis]..=max[axis]).contains(&word.centre[axis]))
        };
        let cap = boxes.iter().position(holds).unwrap();
        let [min, max] = boxes[cap];
        LabelBox {
            cap,
            text: word.text.to_owned(),
            centre: word.centre,
            text_px: word.text_px,
            max_width: word.max_width,
            colour: word.colour,
            clip_y: [word.cut.min[1].max(min[1]), word.cut.max[1].min(max[1])],
            percent: word.text.strip_suffix('%').map(|own| own.parse().unwrap()),
        }
    };
    let labels = between.iter().map(word).collect();
    let backdrop = (look.backdrop != KeysBackdrop::None).then(|| match drawing.shapes[0] {
        Shape::Blur { at, size, round } => plate(at, size, round, true),
        Shape::Rect { at, size, round, .. } => plate(at, size, round, false),
        ref other => panic!("{other:?}"),
    });
    *out = CapsMesh { mesh, labels, boxes, backdrop, size: drawing.size };
}

fn plate(min: [f32; 2], size: [f32; 2], radius: f32, blurred: bool) -> Plate {
    Plate { min, max: [min[0] + size[0], min[1] + size[1]], radius, blurred }
}
