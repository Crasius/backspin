//! The layers an overlay has: what add-ons draw over a picture and describe to the app
//! (`backspin_contract::layer`), with what the user chose for each.
//!
//! - **In the add-ons' order** ([`Layers::of`]): the tiles, the tabs and the sections stand in it,
//!   and a later one lies over an earlier one. An add-on that is off brings none.
//! - **A layer is named** by its add-on and its contribution ([`LayerOf::name`]), under which an
//!   overlay keeps the user's choice (`bsp_model::clip::overlay`). [`Part`] is that name as the
//!   editing holds it: the same one again when an add-on goes and comes back.
//! - **What the user did not choose** is the add-on's: its place, its first look, its set of pieces
//!   ([`LayerOf::look`]).

use std::rc::Rc;

use backspin_contract::layer::{Layer, Pieces, Value, Values as LookValues};
use backspin_contract::place::Place as At;
use bsp_model::clip::InputOverlay;
use bsp_model::clip::overlay::{LayerLook, Place, Style, Values};
use egui::Id;
use ui_view::{Added, Places};

use crate::rules::Extent;

/// A layer as the editing holds it (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Part(Id);

impl Part {
    /// The layer of `name`, `<add-on>/<contribution>`.
    pub fn of(name: &str) -> Self {
        Self(Id::unique(("overlay layer", name)))
    }

    /// The id of something of the layer, `what` telling it from the rest.
    pub fn id(self, what: impl std::hash::Hash + std::fmt::Debug) -> Id {
        self.0.with(what)
    }
}

/// One layer (module doc).
#[derive(Clone, Debug)]
pub struct LayerOf {
    pub part: Part,
    /// `<add-on>/<contribution>`
    pub name: String,
    pub added: Rc<Added>,
    layer: Box<Layer>,
    /// What stands for a layer nothing was chosen for.
    first: LayerLook,
}

impl LayerOf {
    fn new(added: Rc<Added>) -> Option<Self> {
        let layer = added.contribution.layer.clone()?;
        let name = format!("{}/{}", added.addon, added.contribution.id);
        let spot = layer.spot;
        let first = LayerLook::at(Place { x: spot.x, y: spot.y, height: spot.height });
        Some(Self { part: Part::of(&name), name, added, layer, first })
    }

    pub fn layer(&self) -> &Layer {
        &self.layer
    }

    /// What the user reads of it: the inspector's title, the tray's tile and its tag.
    pub fn title(&self) -> &str {
        &self.added.contribution.title
    }

    /// The pieces it is made of, for a layer that has a stage of its own for them.
    pub fn pieces(&self) -> Option<&Pieces> {
        self.layer.pieces.as_deref()
    }

    /// What the user chose for it in `overlay`, or what the add-on says.
    pub fn look<'a>(&'a self, overlay: &'a InputOverlay) -> &'a LayerLook {
        overlay.layers.get(&self.name).unwrap_or(&self.first)
    }

    /// The same, to be changed.
    pub fn look_mut<'a>(&self, overlay: &'a mut InputOverlay) -> &'a mut LayerLook {
        overlay.layers.entry(self.name.clone()).or_insert_with(|| self.first.clone())
    }

    /// The box of a layer without pieces: a square.
    pub fn square(&self) -> Extent {
        Extent::of([1.0; 2], self.layer.spot.height)
    }

    /// Its box while the box of its pieces is `width` by `height` steps of their grid.
    pub fn board(&self, width: u16, height: u16) -> Extent {
        let units =
            |steps: u16| f32::from(steps.max(1)) / f32::from(backspin_contract::layer::UNIT);
        Extent::of([units(width), units(height)], self.layer.spot.height)
    }

    /// The place among the add-on's looks of the one `style` names; `None` for the user's own
    /// values.
    pub fn preset(&self, style: &Style) -> Option<usize> {
        let Style::Preset(id) = style else { return None };
        Some(self.layer.looks.iter().position(|look| look.id == *id).unwrap_or(0))
    }

    /// Every value of `style`. One the user's own values lack is as in the first look.
    pub fn values(&self, style: &Style) -> LookValues {
        let looks = &self.layer.looks;
        let ready = looks.get(self.preset(style).unwrap_or(0));
        let mut values = ready.map(|look| look.values.clone()).unwrap_or_default();
        if let Style::Custom(own) = style {
            values.extend(own.iter().filter_map(|(key, value)| {
                Some((key.clone(), serde_json::from_value::<Value>(value.clone()).ok()?))
            }));
        }
        values
    }
}

/// `values` as an overlay keeps them.
pub(crate) fn kept(values: &LookValues) -> Values {
    let own =
        |(key, value): (&String, &Value)| Some((key.clone(), serde_json::to_value(value).ok()?));
    values.iter().filter_map(own).collect()
}

/// The layers of an overlay (module doc).
#[derive(Clone, Debug, Default)]
pub struct Layers {
    all: Vec<LayerOf>,
    /// What they were made from.
    of: Vec<Rc<Added>>,
}

impl Layers {
    /// Those the add-ons that are on bring, for a clip of `game` or for every one.
    pub fn of(places: &Places, game: Option<&str>) -> Self {
        Self::from_added(places.at(&At::Overlay, game))
    }

    /// The same, made anew only when an add-on brings another layer than before; without those that
    /// draw from recorded input where there is none (`has_input`).
    pub fn follow(&mut self, places: &Places, game: Option<&str>, has_input: bool) {
        let mut now = places.at(&At::Overlay, game);
        now.retain(|own| has_input || !own.contribution.needs_input);
        let is_same = now.len() == self.of.len()
            && now.iter().zip(&self.of).all(|(new, old)| Rc::ptr_eq(new, old));
        if !is_same {
            *self = Self::from_added(now);
        }
    }

    pub fn from_added(added: impl IntoIterator<Item = Rc<Added>>) -> Self {
        let of: Vec<Rc<Added>> = added.into_iter().collect();
        Self { all: of.iter().cloned().filter_map(LayerOf::new).collect(), of }
    }

    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    pub fn iter(&self) -> std::slice::Iter<'_, LayerOf> {
        self.all.iter()
    }

    pub fn get(&self, part: Part) -> Option<&LayerOf> {
        self.all.iter().find(|own| own.part == part)
    }

    /// The layers with a stage of their own for their pieces.
    pub fn of_pieces(&self) -> impl Iterator<Item = &LayerOf> {
        self.all.iter().filter(|own| own.pieces().is_some())
    }
}

impl<'a> IntoIterator for &'a Layers {
    type Item = &'a LayerOf;
    type IntoIter = std::slice::Iter<'a, LayerOf>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}
