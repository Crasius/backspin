//! The keyboards with analog keys among the HID collections Windows lists, and which one is
//! read.
//!
//! - **A keyboard** is every collection with one vendor and product id: a Wooting shows two
//!   analog interfaces, a Razer board several collections. Two boards of one model count as
//!   one; the recorder reads one keyboard anyway.
//! - **Its collection.** Of a keyboard's collections that send the depth unasked
//!   (`bsp_input::analog::support`), the one with the lowest `Protocol::rank` is read, so Wooting's
//!   interface 2 before its interface 1. A Razer board is known by its device ids alone, and its
//!   depth is in the collection whose input reports carry the protocol's report id: a collection
//!   that declares that id comes before one that does not \[untested\].
//! - **Which keyboard.** The first of the enumeration that can be read. Every later one is
//!   named as not read; a board that answers only when asked is named as such and never opened
//!   (AC-03).

use bsp_i18n::t;
use bsp_input::analog::{HidId, Protocol, Support, support};
use bsp_model::control::{AnalogKeyboard, AnalogState};

use super::Collection;

/// The collection a keyboard is read from, and how well it fits (lower is better).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Source {
    collection: Collection,
    protocol: Protocol,
    fit: (u8, bool),
}

/// One keyboard with analog keys (module doc).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Keyboard {
    /// The vendor and product id.
    device: (u16, u16),
    name: String,
    /// What it is read from; `None` for a board that answers only when asked.
    source: Option<Source>,
}

/// The keyboard that is read: its collection, the protocol of its reports and its name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Target {
    pub(super) collection: Collection,
    pub(super) protocol: Protocol,
    pub(super) name: String,
}

/// The keyboards of one enumeration, in its order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Board {
    keyboards: Vec<Keyboard>,
}

/// Whether `id` is a collection the board is made of; the enumeration asks nothing of any
/// other device.
pub(super) fn wanted(id: HidId) -> bool {
    support(id).is_some()
}

/// The name the settings show: the device's product string, or its ids when it has none.
fn name_of(collection: &Collection) -> String {
    let name = collection.name.trim();
    if name.is_empty() {
        let id = format!("{:04X}:{:04X}", collection.id.vendor, collection.id.product);
        t!("keyboard.unnamed", id)
    } else {
        name.to_owned()
    }
}

impl Board {
    pub(super) fn of(collections: Vec<Collection>) -> Self {
        let mut keyboards: Vec<Keyboard> = Vec::new();
        for collection in collections {
            let Some(support) = support(collection.id) else { continue };
            let device = (collection.id.vendor, collection.id.product);
            let name = name_of(&collection);
            let source = match support {
                Support::AskedOnly => None,
                Support::Read(protocol) => {
                    let undeclared = protocol
                        .report_id()
                        .is_some_and(|id| !collection.input_reports.contains(&id));
                    Some(Source { collection, protocol, fit: (protocol.rank(), undeclared) })
                }
            };
            match keyboards.iter_mut().find(|keyboard| keyboard.device == device) {
                None => keyboards.push(Keyboard { device, name, source }),
                Some(known) => {
                    let better = match (&known.source, &source) {
                        (Some(old), Some(new)) => new.fit < old.fit,
                        (None, Some(_)) => true,
                        (_, None) => false,
                    };
                    if better {
                        (known.name, known.source) = (name, source);
                    }
                }
            }
        }
        Self { keyboards }
    }

    /// The keyboard that is read.
    pub(super) fn target(&self) -> Option<Target> {
        self.keyboards.iter().find_map(|keyboard| {
            let source = keyboard.source.as_ref()?;
            Some(Target {
                collection: source.collection.clone(),
                protocol: source.protocol,
                name: keyboard.name.clone(),
            })
        })
    }

    /// The list for the app: the keyboard that is read in the state `reading`, every other
    /// one in the state its kind has.
    pub(super) fn states(&self, reading: AnalogState) -> Vec<AnalogKeyboard> {
        let mut read = false;
        let state = |keyboard: &Keyboard| {
            let state = match &keyboard.source {
                None => AnalogState::AskedOnly,
                Some(_) if std::mem::replace(&mut read, true) => AnalogState::NotRead,
                Some(_) => reading,
            };
            AnalogKeyboard { name: keyboard.name.clone(), state }
        };
        self.keyboards.iter().map(state).collect()
    }
}
