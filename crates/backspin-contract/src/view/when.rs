//! What changes a look: the states a node can be in, and the conditions made of them.

use serde::{Deserialize, Serialize};

use super::{Paint, Room};
use crate::is_default;

/// A look for as long as something holds.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct When {
    pub on: Cond,
    #[serde(skip_serializing_if = "is_default")]
    pub paint: Paint,
    /// Left out where `on` asks for something the hand does ([`Cond::is_of_the_hand`]): a card that
    /// grew under the pointer would push its neighbour under it.
    #[serde(skip_serializing_if = "is_default")]
    pub room: Room,
}

/// What a [`When`] waits for. At most [`Cond::DEEPEST`] in each other.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Cond {
    Is(State),
    /// The value [`super::Live::key`] is between these two, both included. Without a name it is what
    /// the nearest range is, as for [`super::Follows::key`].
    Live {
        key: String,
        from: f32,
        to: f32,
    },
    /// The room is at least `from` and less than `below` points wide. The room is that of the view,
    /// of a part of a split, a cell of a grid, a row of a list, or of a node with a width: the
    /// nearest around it that has its width before anybody asks what stands in it.
    Wide {
        from: f32,
        below: f32,
    },
    /// The same for the height of the place the whole view has.
    High {
        from: f32,
        below: f32,
    },
    /// For the nearest node around it with this name ([`super::Look::group`]).
    Within(String, Box<Cond>),
    All(Vec<Cond>),
    Any(Vec<Cond>),
    Not(Box<Cond>),
}

impl Default for Cond {
    /// Always.
    fn default() -> Self {
        Self::All(Vec::new())
    }
}

impl Cond {
    pub const DEEPEST: usize = 4;

    /// Whether it asks for something the pointer or the keyboard does.
    pub fn is_of_the_hand(&self) -> bool {
        match self {
            Self::Is(own) => own.is_of_the_hand(),
            Self::Live { .. } | Self::Wide { .. } | Self::High { .. } => false,
            Self::Within(_, own) | Self::Not(own) => own.is_of_the_hand(),
            Self::All(all) | Self::Any(all) => all.iter().any(Self::is_of_the_hand),
        }
    }

    /// How deep it is.
    pub fn depth(&self) -> usize {
        match self {
            Self::Is(_) | Self::Live { .. } | Self::Wide { .. } | Self::High { .. } => 1,
            Self::Within(_, own) | Self::Not(own) => 1 + own.depth(),
            Self::All(all) | Self::Any(all) => {
                1 + all.iter().map(Self::depth).max().unwrap_or_default()
            }
        }
    }
}

/// What a node can be in, by itself or with others. The app knows all of them; what only the add-on
/// knows it says without one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum State {
    // What the hand does.
    /// The pointer is over it, or over something in it.
    Hover,
    /// The button or its key is down on it.
    Pressed,
    /// It has the keyboard.
    Focus,
    /// It has the keyboard and the user moves with it: when the app draws its ring.
    FocusSeen,
    /// It or something in it has the keyboard.
    FocusWithin,
    /// It is being dragged.
    Dragged,
    /// Something is dragged that it takes.
    CanDrop,
    /// What it takes is over it.
    DropOver,
    /// What it does not take is over it.
    DropRefused,

    // What it says of itself.
    Selected,
    /// It is on.
    Checked,
    /// It is on for some of what it is about.
    Mixed,
    /// What it opens is open, or its lines are unfolded.
    Open,
    /// Its label is being typed over.
    Renaming,
    /// Nothing is typed in it.
    Empty,
    /// What the user made of it is not with the add-on yet.
    Draft,
    Invalid,
    ReadOnly,
    /// Never together with [`State::Hover`], [`State::Pressed`] and [`State::Dragged`].
    Disabled,
    Busy,

    // What is around.
    Light,
    Dark,
    /// The user wants less motion. The app leaves it out by itself.
    LessMotion,
    /// Another window is in front.
    WindowBehind,
    GameRuns,
    /// The add-ons are being started again: what is shown is from before.
    HostGone,

    /// One this version does not know yet: never.
    #[serde(other)]
    Newer,
}

impl State {
    /// Every one there is, for the gallery and the tests.
    pub const ALL: [Self; 26] = [
        Self::Hover,
        Self::Pressed,
        Self::Focus,
        Self::FocusSeen,
        Self::FocusWithin,
        Self::Dragged,
        Self::CanDrop,
        Self::DropOver,
        Self::DropRefused,
        Self::Selected,
        Self::Checked,
        Self::Mixed,
        Self::Open,
        Self::Renaming,
        Self::Empty,
        Self::Draft,
        Self::Invalid,
        Self::ReadOnly,
        Self::Disabled,
        Self::Busy,
        Self::Light,
        Self::Dark,
        Self::LessMotion,
        Self::WindowBehind,
        Self::GameRuns,
        Self::HostGone,
    ];

    /// Whether the pointer or the keyboard brings it.
    pub const fn is_of_the_hand(self) -> bool {
        matches!(
            self,
            Self::Hover
                | Self::Pressed
                | Self::Focus
                | Self::FocusSeen
                | Self::FocusWithin
                | Self::Dragged
                | Self::CanDrop
                | Self::DropOver
                | Self::DropRefused
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Cond, State};

    #[test]
    fn a_condition_is_of_the_hand_as_soon_as_a_part_of_it_is() {
        let narrow = || Cond::Wide { from: 0.0, below: 500.0 };
        let hover = Cond::Is(State::Hover);
        assert!(!Cond::All(vec![narrow(), Cond::Is(State::Selected)]).is_of_the_hand());
        let inside = Cond::Within("card".into(), Box::new(hover));
        assert!(Cond::Any(vec![narrow(), Cond::Not(Box::new(inside.clone()))]).is_of_the_hand());
        assert_eq!(Cond::Not(Box::new(inside)).depth(), 3);
        assert_eq!(Cond::default().depth(), 1);
    }

    #[test]
    fn each_state_is_listed_once() {
        let all: std::collections::HashSet<_> = State::ALL.into_iter().collect();
        assert_eq!(all.len(), State::ALL.len());
        assert!(!all.contains(&State::Newer));
    }
}
