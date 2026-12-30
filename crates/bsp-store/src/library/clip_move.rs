//! A move of clips between storages: what was ordered and how far it is, on the disk ([`order`]), what a
//! clip's move does next ([`step`]), the clips that are the move's for now ([`on_the_way`]), and the
//! copy of a clip into a folder outside the library ([`folder`]).
//!
//! The move is the add-on host's (`bsp_storage::carry`), and nobody else writes its file
//! ([`crate::AppPaths::clip_move_file`]). What an add-on does by itself must leave its clips alone: two
//! uploads of one clip would share a journal, and a video the move reads is not to be removed after an
//! upload. The limits of Storage ask as well, though the move takes nothing for granted between two
//! steps.

pub mod folder;
pub mod order;
pub mod step;

use std::path::Path;

use bsp_model::ids::ClipId;

use self::order::{Book, Line, Stand};

/// The clips a move that goes on still has before it or on their way, as its `file` says now. Without
/// one, or with a file that does not read, there are none; a move that rests holds none.
pub fn on_the_way(file: &Path) -> Vec<ClipId> {
    let order = order::load(file).0.filter(|order| order.stand == Stand::Goes);
    let Some(order) = order else { return Vec::new() };
    let said = Book::beside(file).read();
    let is_over = |clip: &ClipId| matches!(said.get(clip), Some(Line::Done(_) | Line::Failed(_)));
    order.list.into_iter().map(|(clip, _)| clip).filter(|clip| !is_over(clip)).collect()
}

#[cfg(test)]
mod tests {
    use bsp_model::addon::AddonId;

    use super::order::{Goes, Order, Out};
    use super::*;
    use crate::scratch::Scratch;

    /// The clips that are not done are the move's while it goes on, and nobody's when it rests.
    #[test]
    fn the_clips_a_move_has_before_it_are_named_while_it_goes_on() {
        let scratch = Scratch::new("clip-move");
        let file = scratch.paths().clip_move_file();
        assert_eq!(on_the_way(&file), [], "no move");
        let [a, b, c] = [1, 2, 3].map(ClipId::from_u128);
        let mut order = Order {
            from: AddonId::cloud_s3(),
            to: Goes::Out(Out::ThisPc {}),
            delete: true,
            list: vec![(a, 1), (b, 2), (c, 3)],
            stand: Stand::Goes,
        };
        order::save(&file, Some(&order)).unwrap();
        let mut book = Book::beside(&file);
        book.write(Some(a), &Line::Done(1)).unwrap();
        book.write(Some(b), &Line::Failed("why".to_owned().into())).unwrap();
        assert_eq!(on_the_way(&file), [c]);
        book.write(None, &Line::Again).unwrap();
        assert_eq!(on_the_way(&file), [b, c]);
        order.stand = Stand::Stopped;
        order::save(&file, Some(&order)).unwrap();
        assert_eq!(on_the_way(&file), []);
        crate::atomic::write(&file, b"{").unwrap();
        assert_eq!(on_the_way(&file), []);
    }
}
