//! What changes a look: the states a node can be in, and the conditions made of them.

use serde::{Deserialize, Serialize};

use super::{Behaviour, Kind, Look, Paint, Room};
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
    /// The player of this name ([`super::LiveValue::Player`]) plays.
    Plays(String),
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
    /// For one of all in the view with this name, wherever they stand.
    Anywhere(String, Box<Cond>),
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

    /// Both. One after the other lie beside each other, not in each other, however many they are.
    #[must_use]
    pub fn and(self, other: Self) -> Self {
        match self {
            Self::All(mut all) => {
                all.push(other);
                Self::All(all)
            }
            own => Self::All(vec![own, other]),
        }
    }

    /// One of them, or both.
    #[must_use]
    pub fn or(self, other: Self) -> Self {
        match self {
            Self::Any(mut all) => {
                all.push(other);
                Self::Any(all)
            }
            own => Self::Any(vec![own, other]),
        }
    }

    /// Whether it asks for something the pointer or the keyboard does.
    pub fn is_of_the_hand(&self) -> bool {
        match self {
            Self::Is(own) => own.is_of_the_hand(),
            Self::Live { .. } | Self::Plays(_) | Self::Wide { .. } | Self::High { .. } => false,
            Self::Within(_, own) | Self::Anywhere(_, own) | Self::Not(own) => own.is_of_the_hand(),
            Self::All(all) | Self::Any(all) => all.iter().any(Self::is_of_the_hand),
        }
    }

    /// Whether it asks for `state` somewhere.
    pub fn asks(&self, state: State) -> bool {
        match self {
            Self::Is(own) => *own == state,
            Self::Live { .. } | Self::Plays(_) | Self::Wide { .. } | Self::High { .. } => false,
            Self::Within(_, own) | Self::Anywhere(_, own) | Self::Not(own) => own.asks(state),
            Self::All(all) | Self::Any(all) => all.iter().any(|own| own.asks(state)),
        }
    }

    /// How deep it is.
    pub fn depth(&self) -> usize {
        match self {
            Self::Is(_)
            | Self::Live { .. }
            | Self::Plays(_)
            | Self::Wide { .. }
            | Self::High { .. } => 1,
            Self::Within(_, own) | Self::Anywhere(_, own) | Self::Not(own) => 1 + own.depth(),
            Self::All(all) | Self::Any(all) => {
                1 + all.iter().map(Self::depth).max().unwrap_or_default()
            }
        }
    }

    /// Whether it holds. `None` when it asks for what nobody knows: a state of a later version, a
    /// value that is not there, a group it does not stand in. That changes no look, whatever stands
    /// around the question.
    pub fn holds(&self, own: &dyn Around) -> Option<bool> {
        let [wide, high] = own.room();
        match self {
            Self::Is(State::Newer) => None,
            Self::Is(state) => Some(own.is(*state)),
            Self::Live { key, from, to } => own.live(key).map(|[now, _]| {
                let is_so = *from <= now && now <= *to;
                let between = match now {
                    _ if is_so => [*from, *to],
                    _ if now < *from => [f32::NEG_INFINITY, *from],
                    _ => [*to, f32::INFINITY],
                };
                own.looks_the_same(key, between);
                is_so
            }),
            Self::Plays(key) => own.live(key).map(|[_, plays]| plays > 0.0),
            Self::Wide { from, below } => Some(*from <= wide && wide < *below),
            Self::High { from, below } => Some(*from <= high && high < *below),
            Self::Within(name, cond) => own.within(name, cond),
            Self::Anywhere(name, cond) => own.anywhere(name, cond),
            Self::Not(cond) => cond.holds(own).map(|is_so| !is_so),
            Self::All(all) => joined(all, own, false),
            Self::Any(all) => joined(all, own, true),
        }
    }
}

/// A node where it stands, for whoever asks whether something holds for it.
pub trait Around {
    fn is(&self, state: State) -> bool;
    /// What the value of this name is now, across and down where it has two; for an empty one what
    /// the nearest range or point is. The second number of a player is 1 while it plays.
    fn live(&self, key: &str) -> Option<[f32; 2]>;
    /// What was made of that value looks the same as long as its first number lies between these two:
    /// for whoever draws anew only what changes.
    fn looks_the_same(&self, _key: &str, _between: [f32; 2]) {}
    /// The room it is asked for ([`Cond::Wide`]) and the height of the place ([`Cond::High`]).
    fn room(&self) -> [f32; 2];
    /// Whether `cond` holds for the nearest node around it with this name.
    fn within(&self, name: &str, cond: &Cond) -> Option<bool>;
    /// Whether it holds for one of all in the view with this name; `None` when there is none.
    fn anywhere(&self, name: &str, cond: &Cond) -> Option<bool>;
}

/// One that is `decides` decides; else what nobody knows leaves all of them open.
fn joined(all: &[Cond], own: &dyn Around, decides: bool) -> Option<bool> {
    let mut is_known = true;
    for cond in all {
        match cond.holds(own) {
            Some(is_so) if is_so == decides => return Some(decides),
            Some(_) => {}
            None => is_known = false,
        }
    }
    is_known.then_some(!decides)
}

/// See [`Look::now`].
pub(super) fn now(look: &Look, own: &dyn Around, hands: bool) -> (Paint, Room) {
    let mut paint = look.paint.as_deref().cloned().unwrap_or_default();
    let mut room = look.room.as_deref().cloned().unwrap_or_default();
    for when in &look.when {
        let is_of_the_hand = when.on.is_of_the_hand();
        if (is_of_the_hand && !hands) || when.on.holds(own) != Some(true) {
            continue;
        }
        paint.lay(when.paint.clone());
        if !is_of_the_hand {
            room.lay(when.room.clone());
        }
    }
    (paint, room)
}

/// See [`super::Node::is_by_itself`]; `kind` is that of a node.
pub(crate) fn is_by_itself(look: &Look, kind: Option<&Kind>, state: State) -> Option<bool> {
    let is_on = match (look.does.as_deref(), kind) {
        (Some(Behaviour::Toggle { is_on }), _) => Some(*is_on),
        (Some(Behaviour::Pick { is_on }), _)
        | (
            _,
            Some(Kind::Toggle { is_on, .. } | Kind::Check { is_on, .. } | Kind::Tick { is_on, .. }),
        ) => Some(Some(*is_on)),
        _ => None,
    };
    Some(match state {
        State::Selected => look.is_selected,
        State::Checked => is_on == Some(Some(true)),
        State::Mixed => is_on == Some(None),
        State::Renaming => look.is_renaming,
        State::Invalid => look.invalid_because.is_some(),
        State::ReadOnly => look.is_read_only,
        State::Disabled => look.disabled_because.is_some(),
        State::Busy => look.is_busy || matches!(kind, Some(Kind::Button { is_busy: true, .. })),
        State::Empty => match kind {
            Some(Kind::Field { text, .. } | Kind::Finder { text, .. }) => text.is_empty(),
            _ => return None,
        },
        _ => return None,
    })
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
    Unsent,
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
        Self::Unsent,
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
    use super::*;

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

    /// A node that is in one state, 400 points wide, in a group `card` that is hovered.
    struct Here(State);

    impl Around for Here {
        fn is(&self, state: State) -> bool {
            self.0 == state
        }
        fn live(&self, key: &str) -> Option<[f32; 2]> {
            (key == "gain").then_some([40.0, 7.0])
        }
        fn room(&self) -> [f32; 2] {
            [400.0, 900.0]
        }
        fn within(&self, name: &str, cond: &Cond) -> Option<bool> {
            if name == "card" { cond.holds(&Here(State::Hover)) } else { None }
        }
        fn anywhere(&self, name: &str, cond: &Cond) -> Option<bool> {
            self.within(name, cond)
        }
    }

    #[test]
    fn what_nobody_knows_changes_no_look() {
        let live = |key: &str, from| Cond::Live { key: key.into(), from, to: 100.0 };
        let within = |name: &str| Cond::Within(name.into(), Box::new(Cond::Is(State::Hover)));
        let not = |own| Cond::Not(Box::new(own));
        let selected = || Cond::Is(State::Selected);
        let cases = [
            (selected(), Some(true)),
            (Cond::Is(State::Hover), Some(false)),
            (within("card"), Some(true)),
            (within("table"), None),
            (not(within("table")), None),
            (Cond::Anywhere("card".into(), Box::new(Cond::Is(State::Hover))), Some(true)),
            (not(Cond::Is(State::Newer)), None),
            (Cond::Wide { from: 0.0, below: 400.0 }, Some(false)),
            (Cond::Wide { from: 400.0, below: f32::INFINITY }, Some(true)),
            (live("gain", 40.0), Some(true)),
            (live("gain", 40.5), Some(false)),
            (live("tone", 0.0), None),
            (Cond::Any(vec![live("tone", 0.0), selected()]), Some(true)),
            (Cond::Any(vec![live("tone", 0.0), Cond::Is(State::Busy)]), None),
            (Cond::All(vec![live("tone", 0.0), Cond::Is(State::Busy)]), Some(false)),
            (Cond::default(), Some(true)),
            (Cond::Any(Vec::new()), Some(false)),
        ];
        for (cond, expected) in cases {
            assert_eq!(cond.holds(&Here(State::Selected)), expected, "{cond:?}");
        }
    }

    #[test]
    fn a_hand_moves_nothing_and_is_left_out_where_the_pointer_looks() {
        let paint = |scale: f32| Paint { scale: Some(scale.into()), ..Paint::default() };
        let room = Room { grow: Some(1.0), ..Room::default() };
        let on = |state, own| When { on: Cond::Is(state), paint: paint(own), room: room.clone() };
        let look = Look {
            when: vec![on(State::Hover, 2.0)],
            paint: Some(Box::new(paint(1.0))),
            ..Look::default()
        };
        assert_eq!(look.now(&Here(State::Hover), true), (paint(2.0), Room::default()));
        assert_eq!(look.now(&Here(State::Hover), false), (paint(1.0), Room::default()));
        let selected = Look { when: vec![on(State::Selected, 3.0)], ..look };
        assert_eq!(selected.now(&Here(State::Selected), false), (paint(3.0), room.clone()));
        assert_eq!(selected.now(&Here(State::Busy), true), (paint(1.0), Room::default()));
    }

    #[test]
    fn each_state_is_listed_once() {
        let all: std::collections::HashSet<_> = State::ALL.into_iter().collect();
        assert_eq!(all.len(), State::ALL.len());
        assert!(!all.contains(&State::Newer));
    }
}
