//! How the clips of a view stand one after the other, from the tree its add-on made: past what is
//! seen of them, as far as a list has its rows. What is behind a closed line, hidden or left out by
//! its condition stands nowhere.

use backspin_contract::clip::ClipId;
use backspin_contract::view::{Kind, Node};
use bsp_view::{Id, child_id, row_number};
use egui::Ui;

use super::there;
use crate::nodes::items;
use crate::painter::Drawer;

/// Where something stands in a view: what of the view it is or lies in, from the first on; the row of
/// that where it is a list; and how many clips stand before it in there. They sort as they stand.
pub type At = [u32; 3];

/// The clips of a view as they stand ([`crate::Parts::stand`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Order {
    /// Each clip with its place, and each row that is made and has none.
    pub clips: Vec<(At, Option<ClipId>)>,
    /// The lists among them, each by the first number of its places, and how many rows it has in all.
    pub lists: Vec<(u32, u32)>,
}

/// What is gathered so far.
#[derive(Default)]
struct Gathered {
    order: Order,
    /// How many clips and lists came before.
    parts: u32,
    /// The list and its row they stand in now, and how many of them are there.
    row: Option<At>,
}

impl Gathered {
    fn comes(&mut self, clip: ClipId) {
        let at = if let Some(at) = &mut self.row {
            at[2] += 1;
            [at[0], at[1], at[2] - 1]
        } else {
            self.parts += 1;
            [self.parts - 1, 0, 0]
        };
        self.order.clips.push((at, Some(clip)));
    }
}

/// The clips of the view of `d`, which is drawn.
pub(crate) fn of(d: &mut Drawer<'_, '_>, ui: &Ui) -> Order {
    let mut own = Gathered::default();
    let (root, id) = (d.stage.root(), d.stage.id);
    gather(d, ui, (root, id), &mut own);
    own.order
}

fn gather<'d>(d: &mut Drawer<'d, '_>, ui: &Ui, (node, id): (&'d Node, Id), own: &mut Gathered) {
    d.each_there(node, id, &mut |d, node, id| {
        if d.is_hidden(node) {
            return false;
        }
        if let Some(clip) = node.look.clip {
            own.comes(clip);
        }
        match &node.kind {
            Kind::Player { clip, key, .. } if key.is_empty() => own.comes(*clip),
            Kind::Clips { clips, .. } => {
                let shown = d.stage.shown_of(id).unwrap_or(usize::MAX);
                there(&d.stage, clips).iter().take(shown).for_each(|(clip, _)| own.comes(*clip));
            }
            // A list in a row of another one is a part of that row.
            Kind::List { count, .. } if own.row.is_none() => {
                rows(d, ui, (node, id), *count, own);
                return false;
            }
            _ => {}
        }
        !items::is_folded(d, ui, node, id)
    });
}

fn rows<'d>(
    d: &mut Drawer<'d, '_>,
    ui: &Ui,
    (node, id): (&'d Node, Id),
    count: u32,
    own: &mut Gathered,
) {
    let list = own.parts;
    own.parts += 1;
    own.order.lists.push((list, count));
    for (index, child) in node.children.iter().enumerate() {
        let Ok(row) = u32::try_from(row_number(node, index)) else { continue };
        own.row = Some([list, row, 0]);
        gather(d, ui, (child, child_id((node, id), child, index)), own);
        if own.row == Some([list, row, 0]) {
            own.order.clips.push(([list, row, 0], None));
        }
    }
    own.row = None;
}
