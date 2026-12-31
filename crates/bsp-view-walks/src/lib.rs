//! What every painter of an add-on's view has to hold.
//!
//! An add-on says what it shows and what its hands are, the core ([`bsp_view`]) finds out whom a
//! hand is for, and a painter brings the hand and the pixels. These walks go the whole way: a hand on
//! the painter's own screen, the core, a real add-on on the SDK, and the view it shows then. They
//! know no node and no id, only what can be read on the screen and where it stands, so they hold for
//! any framework. A new painter implements [`Screen`] in its tests and writes
//!
//! ```ignore
//! bsp_view_walks::walks!(MyScreen);
//! ```
//!
//! which makes one test of each walk.

#![expect(clippy::unwrap_used, clippy::panic, reason = "a walk fails by panicking")]

mod board;
mod walk;
pub mod walks;

use backspin_contract::view::{Keys, Node, Value};
use bsp_view::{Event, Rect};

/// What a hand does between two frames.
#[derive(Clone, Copy, Debug)]
pub enum Hand {
    Pointer(Event),
    /// A key that is pressed, named as an add-on names it.
    Key(&'static str, Keys),
}

/// What came from the add-on since the frame before.
#[derive(Clone, Copy, Debug)]
pub enum Said<'a> {
    Nothing,
    /// It is done with what it heard ([`bsp_view::View::heard`]) and shows nothing new.
    Done,
    /// It is done with it, and shows this now.
    Shows(&'a Node),
}

/// A painter with its window of at least 640 by 480 points, seen from outside.
pub trait Screen: Sized {
    fn new() -> Self;

    /// Draws the next frame, so many seconds after the one before. The first one has something to
    /// show. Gives back what the view told the add-on in this frame.
    fn frame(&mut self, said: Said<'_>, hands: &[Hand], seconds: f64) -> Vec<(u32, Value)>;

    /// Where these words can be read in the last frame. Words nobody can see are not there.
    fn find(&self, words: &str) -> Option<Rect>;

    /// Whether the last frame asked for another one by itself.
    fn is_moving(&self) -> bool;
}

/// One test for each walk, on the [`Screen`] it is given.
#[macro_export]
macro_rules! walks {
    ($screen:ty) => {
        $crate::walks!($screen:
            each_way_to_press_a_row_is_heard_as_its_own
            a_button_in_a_row_keeps_its_click
            a_click_is_heard_once_whatever_else_there_is_to_hear
            a_click_that_waits_is_heard_by_who_was_clicked
            a_drag_is_the_rows_it_began_on_wherever_that_goes
            the_middle_of_a_drag_waits_until_the_add_on_has_answered
            the_middle_of_a_drag_comes_also_when_nothing_looks_new
            a_drag_is_cancelled_when_nothing_is_left_that_hears_it
            what_the_pointer_shows_moves_nothing
            what_a_flag_shows_opens_gently
            a_range_is_turned_by_the_pointer_the_arrows_and_the_wheel
            what_the_add_on_says_anew_takes_the_place_of_what_the_user_made_of_it
            a_part_of_a_drawing_is_pressed_where_it_is_drawn
            a_part_of_a_drawing_is_pressed_by_a_key_wherever_the_pointer_is
            a_straight_line_in_a_drawing_is_pressed_beside_it
            a_link_among_words_is_pressed_alone
            what_opens_over_a_view_takes_the_hand_and_gives_it_back
            the_keyboard_goes_into_what_opens_and_back_to_what_opened_it
            the_keyboard_reaches_what_only_shows_for_it
            a_key_is_heard_once_by_the_innermost_that_has_it
            tab_stops_once_at_the_tiles_and_the_arrows_go_on_from_there
            what_cannot_be_used_hears_no_hand
            what_nobody_sees_hears_no_hand
            a_tip_comes_when_the_pointer_rests_and_goes_with_it
            a_switch_shows_what_the_user_made_of_it_before_the_add_on_answers
            a_drag_says_what_it_ends_on
            a_chart_brings_the_number_under_the_hand_and_the_one_the_arrows_went_to
            the_names_of_the_columns_stand_above_the_rows_and_nothing_is_asked_for_twice
        );
    };
    ($screen:ty: $($walk:ident)*) => {
        $(
            #[test]
            fn $walk() {
                $crate::walks::$walk::<$screen>();
            }
        )*
    };
}
