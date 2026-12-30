//! The stills that wait for the card, each under its name (`super`, Many at once). A name goes in with
//! its picture and comes out with it: whatever drops the pictures of the card drops their names too,
//! so no still ever gets the picture of another.
//!
//! - **Room first** ([`Queue::put`]). A picture that does not fit behind the ones that wait, because
//!   they are as many as fit, it is larger than all before it or it lies on another device, waits until
//!   enough of them have left.
//! - **A picture that does not come** ([`Queue::hand_on`]) fails its still and every one behind it on
//!   the card: the card is let go of, and what lay on it with it. The stills after them begin anew.

use std::collections::VecDeque;

use bsp_media::RgbaImage;

use super::StillError;
use crate::error::DecodeError;

/// What makes the small pictures: they come out in the order they were put in.
pub(super) trait Press {
    type Piece;

    /// Whether `piece` can go in behind the ones that wait.
    fn has_room(&self, piece: &Self::Piece) -> bool;
    fn put(&mut self, piece: Self::Piece) -> Result<(), DecodeError>;
    /// The picture that went in first, waited for.
    fn take(&mut self) -> Result<RgbaImage, DecodeError>;
    /// Drops every picture that waits.
    fn clear(&mut self);
}

/// Who hears of each still.
pub(super) type Made<'a, T> = &'a mut dyn FnMut(T, Result<RgbaImage, StillError>);

pub(super) struct Queue<'a, T> {
    names: VecDeque<T>,
    made: Made<'a, T>,
}

impl<'a, T> Queue<'a, T> {
    pub(super) fn new(made: Made<'a, T>) -> Self {
        Self { names: VecDeque::with_capacity(bsp_gpu::IN_FLIGHT), made }
    }

    /// Has `press` make the small picture of the still `name` out of `piece`.
    pub(super) fn put<P: Press>(&mut self, press: &mut P, name: T, piece: P::Piece) {
        while !self.names.is_empty() && !press.has_room(&piece) {
            self.hand_on(press);
        }
        match press.put(piece) {
            Ok(()) => self.names.push_back(name),
            Err(error) => self.pass(press, name, Err(error.into())),
        }
    }

    /// Hands on a still that needs no card, or failed before it got there, behind those before it.
    pub(super) fn pass<P: Press>(
        &mut self,
        press: &mut P,
        name: T,
        result: Result<RgbaImage, StillError>,
    ) {
        self.finish(press);
        (self.made)(name, result);
    }

    /// Hands on every still that waits.
    pub(super) fn finish<P: Press>(&mut self, press: &mut P) {
        while !self.names.is_empty() {
            self.hand_on(press);
        }
    }

    /// Hands on the still that waits longest.
    fn hand_on<P: Press>(&mut self, press: &mut P) {
        let Some(name) = self.names.pop_front() else { return };
        match press.take() {
            Ok(picture) => (self.made)(name, Ok(picture)),
            Err(error) => {
                press.clear();
                for name in std::iter::once(name).chain(self.names.drain(..)) {
                    (self.made)(name, Err(error.into()));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gpu::Backend;

    const LOST: DecodeError =
        DecodeError::Failed { backend: Backend::Pattern, call: "take", code: 0 };

    /// Makes of a piece, a number and a size, a picture whose bytes are the number.
    #[derive(Default)]
    struct Fake {
        waiting: VecDeque<(u8, u32)>,
        largest: u32,
        takes: u32,
        /// Which take fails, from 1.
        fails: Option<u32>,
    }

    impl Press for Fake {
        type Piece = (u8, u32);

        fn has_room(&self, (_, size): &(u8, u32)) -> bool {
            self.waiting.is_empty() || (self.waiting.len() < 4 && *size <= self.largest)
        }

        fn put(&mut self, piece: (u8, u32)) -> Result<(), DecodeError> {
            assert!(self.has_room(&piece));
            self.largest = self.largest.max(piece.1);
            self.waiting.push_back(piece);
            Ok(())
        }

        fn take(&mut self) -> Result<RgbaImage, DecodeError> {
            self.takes += 1;
            let (number, size) = self.waiting.pop_front().unwrap();
            if self.fails == Some(self.takes) {
                return Err(LOST);
            }
            Ok(RgbaImage { width: size, height: 1, pixels: vec![number] })
        }

        fn clear(&mut self) {
            self.waiting.clear();
        }
    }

    /// Puts pieces named by their number through `press`; per still its name and the number in its
    /// picture, `None` for one that failed.
    fn run(press: &mut Fake, sizes: &[u32]) -> Vec<(u8, Option<u8>)> {
        let mut heard = Vec::new();
        let mut made = |name: u8, result: Result<RgbaImage, StillError>| {
            heard.push((name, result.ok().map(|picture| picture.pixels[0])));
        };
        let mut queue = Queue::new(&mut made);
        for (name, size) in (1..).zip(sizes) {
            queue.put(press, name, (name, *size));
        }
        queue.finish(press);
        heard
    }

    #[test]
    fn a_picture_that_does_not_come_fails_those_behind_it_and_no_still_gets_anothers() {
        let mut press = Fake { fails: Some(1), ..Fake::default() };
        // The fifth makes the first leave, which fails: the four on the card go together.
        let heard = run(&mut press, &[9; 6]);
        assert_eq!(heard, [(1, None), (2, None), (3, None), (4, None), (5, Some(5)), (6, Some(6))]);
        let mut press = Fake { fails: Some(3), ..Fake::default() };
        let heard = run(&mut press, &[9; 4]);
        assert_eq!(heard, [(1, Some(1)), (2, Some(2)), (3, None), (4, None)]);
    }

    /// Regression: a clip in 4:3 behind one in 16:9 got no picture.
    #[test]
    fn a_larger_picture_waits_until_the_ones_before_it_have_left() {
        let mut press = Fake::default();
        let heard = run(&mut press, &[4, 9, 3, 12, 12]);
        assert_eq!(heard, [1, 2, 3, 4, 5].map(|name| (name, Some(name))));
    }

    #[test]
    fn a_still_that_needs_no_card_comes_behind_those_that_wait() {
        let (mut press, mut heard) = (Fake::default(), Vec::new());
        let mut made = |name: u8, _: Result<RgbaImage, StillError>| heard.push(name);
        let mut queue = Queue::new(&mut made);
        queue.put(&mut press, 1, (1, 4));
        queue.put(&mut press, 2, (2, 4));
        queue.pass(&mut press, 3, Err(StillError::Decode(LOST)));
        queue.finish(&mut press);
        assert_eq!(heard, [1, 2, 3]);
    }
}
