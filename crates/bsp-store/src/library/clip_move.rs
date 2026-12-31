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
    let is_over = |clip: &ClipId| said.get(clip).is_some_and(|line| *line != Line::Again);
    order.list.into_iter().map(|(clip, _)| clip).filter(|clip| !is_over(clip)).collect()
}

#[cfg(test)]
mod tests {
    use bsp_model::addon::AddonId;

    use super::order::{Goes, Order};
    use super::*;
    use crate::scratch::Scratch;

    /// The clips that are not done are the move's while it goes on, and nobody's when it rests.
    #[test]
    fn the_clips_a_move_has_before_it_are_named_while_it_goes_on() {
        let scratch = Scratch::new("clip-move");
        let file = scratch.paths().clip_move_file();
        assert_eq!(on_the_way(&file), [], "no move");
        let [done, failed, waits, left, twice] = [1, 2, 3, 4, 5].map(ClipId::from_u128);
        let list = vec![(done, 1), (failed, 2), (waits, 3), (left, 4), (twice, 5)];
        let mut order = Order::new(AddonId::cloud_s3(), Goes::THIS_PC, true, list);
        order::save(&file, Some(&order)).unwrap();
        let mut book = Book::beside(&file);
        book.write(Some(done), &Line::Done(1)).unwrap();
        book.write(Some(failed), &Line::Failed("why".to_owned().into())).unwrap();
        // Regression: a clip that left something behind stayed the move's until the last one was done.
        book.write(Some(left), &Line::Left(4, "why".to_owned().into())).unwrap();
        book.write(Some(twice), &Line::Twice(5)).unwrap();
        assert_eq!(on_the_way(&file), [waits]);
        book.write(None, &Line::Again).unwrap();
        assert_eq!(on_the_way(&file), [failed, waits]);
        order.stand = Stand::Stopped;
        order::save(&file, Some(&order)).unwrap();
        assert_eq!(on_the_way(&file), []);
        crate::atomic::write(&file, b"{").unwrap();
        assert_eq!(on_the_way(&file), []);
    }
}
