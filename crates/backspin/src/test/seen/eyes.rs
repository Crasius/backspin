//! What the user has done to a view so far: where the pointer is, what has the keyboard, and the values that
//! live in the app.

use std::collections::BTreeMap;

use backspin_contract::clip::Span;
use backspin_contract::op::SheetKind;
use backspin_contract::place::{Content, Contribution};
use backspin_contract::view::{Effect, Gesture, Heard, Kind, Live, LiveValue, Lives, Node};

use super::called;
use crate::test::shown::find_node;
use crate::test::{InHand, OnIt, Shot};

/// What a test has the user do with a view, besides the clicks.
#[derive(Default)]
pub(in crate::test) struct Eyes {
    pub(super) lives: Lives,
    /// In seconds since the test began.
    pub(super) now: f64,
    /// The name of what the pointer is over, and of what has the keyboard.
    pub(in crate::test) hovered: Option<OnIt>,
    pub(super) focused: Option<String>,
    /// The field that took the keyboard as it appeared, while nothing else got it; empty for one without a
    /// name.
    pub(super) types_in: Option<String>,
    /// The field that asked for it when the view was shown last.
    has_taken: Option<String>,
    /// What the user typed into the fields for secrets, by the secret's name.
    pub(in crate::test) typed: BTreeMap<String, String>,
    /// Where the test says so; [`SIZE`] otherwise.
    pub(super) size: Option<[f32; 2]>,
    /// What the hand holds and has not let go, and the keys of all that goes with it.
    pub held: Option<(InHand, Vec<String>)>,
    /// What the hand does in a picture alone, and how long that lasts when it is a film.
    pub(super) hand: Option<(String, Gesture)>,
    pub(super) film: Option<Span>,
    pub(super) is_still: bool,
}

/// A page of the window the app opens with.
const SIZE: [f32; 2] = [1100.0, 760.0];

/// In seconds; no clock comes around to the same place in it.
const MOMENT: f64 = 1e-4;

impl Eyes {
    /// The add-on showed the view anew. Nothing is on its way in a test: what eases is there.
    #[track_caller]
    pub fn look_at(&mut self, tree: &Node) {
        self.lives.follow(&tree.look.lives, self.now);
        let field = find_node(tree, &takes_the_keyboard);
        let name = field.map(|own| called(own).to_owned());
        if name.is_some() && name != self.has_taken {
            self.focused = None;
            self.types_in.clone_from(&name);
        }
        if name.is_none() {
            self.types_in = None;
        }
        self.has_taken = name;
    }

    /// The name of what has the keyboard.
    pub(super) fn keyboard(&self) -> Option<&str> {
        self.focused.as_deref().or(self.types_in.as_deref()).filter(|own| !own.is_empty())
    }

    #[track_caller]
    pub(in crate::test) fn does(&mut self, effects: &[Effect]) -> Vec<Heard> {
        self.does_by(effects, true)
    }

    /// The same for a hand that presses something, or does not.
    pub(in crate::test) fn does_by(&mut self, effects: &[Effect], is_press: bool) -> Vec<Heard> {
        let now = self.now;
        let does = if is_press { Lives::does } else { Lives::does_in_passing };
        let mut heard: Vec<_> =
            effects.iter().filter_map(|own| does(&mut self.lives, own, now)).collect();
        // What a player has to say of it.
        heard.extend(self.lives.tick(now).heard);
        heard
    }

    /// The view's player, the first where there are several, and its second.
    ///
    /// # Panics
    /// When there is none.
    #[track_caller]
    pub(super) fn player(&self) -> (String, f64) {
        let key = self.lives.players().next().map(|(key, _)| key.to_owned());
        let key = key.expect("the view has no player");
        let time = self.lives.number(&key, self.now).unwrap_or_default();
        (key, time)
    }

    pub(super) fn turned(&mut self, key: &str, to: [f64; 2]) -> Option<Heard> {
        self.lives.turned(key, to, self.now)
    }

    /// The pointer is on the view or the area that says `.group(name)`, at these shares of it.
    #[track_caller]
    pub(in crate::test) fn points(&mut self, group: &str, at: [f32; 2]) {
        self.lives.point(group, at);
    }

    pub(super) fn size(&self) -> [f32; 2] {
        self.size.unwrap_or(SIZE)
    }

    /// `tree` as it is seen now, for somebody who was not there: each value begins where it is.
    pub fn hands_over(
        &self,
        (own, sheet): (Contribution, Option<SheetKind>),
        mut tree: Node,
    ) -> Shot {
        for own in &mut tree.look.lives {
            self.begins_here(own);
        }
        if self.focused.is_some() {
            // One thing has the keyboard, also in the picture.
            leaves_the_keyboard(&mut tree);
        }
        let (hovered, focused) = (self.hovered.clone(), self.focused.clone());
        let held = self.held.as_ref().map(|own| own.0.clone());
        let (content, size, is_still) = (Content::View(tree), self.size, self.is_still);
        let film = self.film.map(|own| u32::try_from(own.millis()).unwrap_or_default());
        let hand = self.hand.clone();
        Shot { own, sheet, content, size, hovered, focused, held, hand, film, is_still }
    }

    #[expect(clippy::cast_possible_truncation, reason = "a share, and a time in a clip")]
    fn begins_here(&self, live: &mut Live) {
        let Some([now, down]) = self.lives.place(&live.key, self.now) else { return };
        match &mut live.value {
            LiveValue::Flag(is_on) => *is_on = now != 0.0,
            LiveValue::Number(at) => *at = now,
            LiveValue::Place(at) => *at = [now, down],
            LiveValue::Clock { is_running, at, .. } => {
                // The user may have stopped it, or it is over: then it is there a moment later too.
                let later = self.lives.place(&live.key, self.now + MOMENT);
                *is_running = later.is_some_and(|[own, _]| own.to_bits() != now.to_bits());
                *at = now as f32;
            }
            LiveValue::Pointer { .. } => {}
            LiveValue::Player(own) => own.at = Span((now * 1000.0).round() as i64),
        }
    }
}

/// Whether it is a field that has the keyboard once it appears.
const fn takes_the_keyboard(node: &Node) -> bool {
    matches!(
        node.kind,
        Kind::Field { takes_focus: true, .. }
            | Kind::Tokens { takes_focus: true, .. }
            | Kind::Finder { .. }
    )
}

fn leaves_the_keyboard(node: &mut Node) {
    if let Kind::Field { takes_focus, .. } | Kind::Tokens { takes_focus, .. } = &mut node.kind {
        *takes_focus = false;
    }
    let above = node.look.above.as_deref_mut().map(|own| &mut own.node);
    let inside = node.children.iter_mut().chain(&mut node.tools).chain(above);
    inside.for_each(leaves_the_keyboard);
}

#[cfg(test)]
mod tests {
    use backspin_contract::place::Place;

    use super::*;

    #[test]
    fn a_view_is_handed_over_as_the_test_has_it() {
        let live = |key: &str, value| Live { key: key.into(), value, ..Live::default() };
        let clock = |is_running, at| LiveValue::Clock { ms: 8000, is_running, repeats: false, at };
        let mut tree = Node::default();
        tree.look.lives = vec![
            live("runs", clock(true, 0.0)),
            live("stopped", clock(true, 0.0)),
            live("over", clock(true, 0.75)),
            live("open", LiveValue::Flag(false)),
        ];
        let page = Contribution::new("page", Place::Page, "");
        let mut eyes = Eyes::default();
        let shot = eyes.hands_over((page.clone(), None), tree.clone());
        assert_eq!(shot.size, None, "nobody gave it a room");
        eyes.look_at(&tree);
        eyes.does(&[Effect::Flip("open".into())]);
        eyes.now = 2.0;
        eyes.does(&[Effect::Flip("stopped".into())]);
        eyes.now = 4.0;
        let ace = Some(OnIt { name: "Ace".into(), at: None });
        (eyes.size, eyes.hovered) = (Some([380.0, 700.0]), ace.clone());
        let shot = eyes.hands_over((page, None), tree);
        assert_eq!((shot.size, shot.hovered), (Some([380.0, 700.0]), ace));
        let Content::View(tree) = shot.content else { panic!("a view") };
        let values: Vec<LiveValue> = tree.look.lives.into_iter().map(|own| own.value).collect();
        let expected =
            [clock(true, 0.5), clock(false, 0.25), clock(false, 1.0), LiveValue::Flag(true)];
        assert_eq!(values, expected);
    }
}
