//! States put on a view from outside, to see it in each without a hand.
//!
//! Two halves, because a state comes from two sides. What a node says of itself (that it is on, that
//! it cannot be used) is written into the tree ([`Forced::say`]), so the app's own controls show it
//! like any other view's. What the hand or the app knows is answered where a look asks for it
//! (`alive`), and shown on what says nothing itself ([`super`]).

use backspin_contract::drawing::{Drawing, Part, Shape};
use backspin_contract::view::{Behaviour, Cond, Kind, Look, Node, On, State};

use crate::alive::{States, World};
use crate::view::{is_control, takes_click};

/// The states a tool puts on a view, or on one line of its source.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Forced {
    states: States,
    source: Option<String>,
}

/// What stands where a node says why, for a state that needs a reason.
const WHY: &str = "The reason stands here";

impl Forced {
    /// On everything that can be in them. One that never comes alone brings the others.
    pub fn all(states: impl IntoIterator<Item = State>) -> Self {
        let mut own = States::default();
        for state in states {
            own.put(state, true);
            let with: &[State] = match state {
                State::Pressed => &[State::Hover],
                State::Focus => &[State::FocusWithin],
                State::FocusSeen => &[State::Focus, State::FocusWithin],
                State::DropOver | State::DropRefused => &[State::CanDrop],
                _ => &[],
            };
            for state in with {
                own.put(*state, true);
            }
        }
        Self { states: own, source: None }
    }

    /// Only on what is made in this line ([`Node::source`]).
    #[must_use]
    pub fn only(mut self, source: &str) -> Self {
        self.source = Some(source.to_owned());
        self
    }

    pub(crate) fn is_none(&self) -> bool {
        self.states == States::default()
    }

    pub(crate) fn has(&self, state: State, source: &str) -> bool {
        self.states.has(state) && self.means(source)
    }

    fn means(&self, source: &str) -> bool {
        self.source.as_deref().is_none_or(|own| own == source)
    }

    /// What is around the view, where that is what is forced.
    pub(crate) fn around(&self, own: World) -> World {
        let is = |state, own| own || self.states.has(state);
        World {
            is_still: is(State::LessMotion, own.is_still),
            is_behind: is(State::WindowBehind, own.is_behind),
            game_runs: is(State::GameRuns, own.game_runs),
            is_host_gone: is(State::HostGone, own.is_host_gone),
            ..own
        }
    }

    /// Writes what a node says of itself into the tree, before it is shown.
    pub fn say(&self, root: &mut Node) {
        if self.is_none() {
            return;
        }
        let asked = Asked::by(root);
        let says = State::ALL.into_iter().filter(|own| self.states.has(*own));
        let says: Vec<State> = says.collect();
        self.say_to(root, &asked, &says);
    }

    fn say_to(&self, node: &mut Node, asked: &Asked, says: &[State]) {
        if self.means(&node.source) {
            for state in says {
                if asked.can_be(node, *state) {
                    of_kind(&mut node.kind, *state);
                    of_look(&mut node.look, *state);
                }
            }
            if let Kind::Drawing(Drawing { shapes, .. }) = &mut node.kind {
                change_parts(shapes, &mut |part| {
                    let can_be = |own: &&State| asked.part_can_be(part, **own);
                    let states: Vec<_> = says.iter().filter(can_be).copied().collect();
                    for own in states {
                        of_look(&mut part.look, own);
                    }
                });
            }
        }
        let above = node.look.above.as_deref_mut().map(|own| &mut own.node);
        for own in node.children.iter_mut().chain(&mut node.tools).chain(above) {
            self.say_to(own, asked, says);
        }
    }
}

fn change_parts(all: &mut [Shape], change: &mut impl FnMut(&mut Part)) {
    for shape in all {
        match shape {
            Shape::Cut { shapes, .. } => change_parts(shapes, change),
            Shape::Part(own) => {
                change(own);
                change_parts(&mut own.shapes, change);
            }
            _ => {}
        }
    }
}

fn each_part(all: &[Shape], look: &mut impl FnMut(&Part)) {
    for shape in all {
        match shape {
            Shape::Cut { shapes, .. } => each_part(shapes, look),
            Shape::Part(own) => {
                look(own);
                each_part(&own.shapes, look);
            }
            _ => {}
        }
    }
}

fn of_kind(kind: &mut Kind, state: State) {
    match (state, kind) {
        (
            State::Checked,
            Kind::Toggle { is_on, .. } | Kind::Check { is_on, .. } | Kind::Tick { is_on, .. },
        ) => *is_on = true,
        (State::Busy, Kind::Button { is_busy, .. }) => *is_busy = true,
        (State::Empty, Kind::Field { text, .. } | Kind::Finder { text, .. }) => text.clear(),
        _ => {}
    }
}

fn of_look(look: &mut Look, state: State) {
    let reason = |own: &mut Option<String>| {
        own.get_or_insert_with(|| WHY.to_owned());
    };
    match state {
        State::Selected => look.is_selected = true,
        State::Renaming => look.is_renaming = true,
        State::Invalid => reason(&mut look.invalid_because),
        State::ReadOnly => look.is_read_only = true,
        State::Disabled => reason(&mut look.disabled_because),
        State::Busy => look.is_busy = true,
        State::Checked | State::Mixed => match look.does.as_deref_mut() {
            Some(Behaviour::Toggle { is_on }) => {
                *is_on = (state == State::Checked).then_some(true);
            }
            Some(Behaviour::Pick { is_on }) if state == State::Checked => *is_on = true,
            _ => {}
        },
        _ => {}
    }
}

/// The states of `root` a tool can show: those something in it changes its look for, or the app
/// draws in another way. Light and dark are the theme's, not a view's.
pub fn applies(root: &Node) -> Vec<State> {
    let asked = Asked::by(root);
    let mut own = States::default();
    root.each(&mut |node| {
        for state in State::ALL {
            own.put(state, own.has(state) || asked.can_be(node, state));
        }
        if let Kind::Drawing(Drawing { shapes, .. }) = &node.kind {
            each_part(shapes, &mut |part| {
                for state in State::ALL {
                    own.put(state, own.has(state) || asked.part_can_be(part, state));
                }
            });
        }
    });
    let is_shown = |state: &State| !matches!(state, State::Light | State::Dark);
    State::ALL.into_iter().filter(|state| own.has(*state)).filter(is_shown).collect()
}

/// What is asked of the groups of a tree by what stands in them (`within`).
#[derive(Default)]
struct Asked(Vec<(String, State)>);

impl Asked {
    fn by(root: &Node) -> Self {
        let mut own = Self::default();
        root.each(&mut |node| {
            own.look(&node.look);
            if let Kind::Drawing(Drawing { shapes, .. }) = &node.kind {
                each_part(shapes, &mut |part| own.look(&part.look));
            }
        });
        own
    }

    fn look(&mut self, look: &Look) {
        for when in &look.when {
            each_state(&when.on, None, &mut |group, state| {
                if let Some(group) = group {
                    self.0.push((group.to_owned(), state));
                }
            });
        }
    }

    /// Whether a look asks whether it is in `state`: its own, or one that stands in it.
    fn asks(&self, look: &Look, state: State) -> bool {
        let mut is_asked = false;
        for when in &look.when {
            each_state(&when.on, None, &mut |group, own| {
                is_asked |= group.is_none() && own == state;
            });
        }
        is_asked || self.0.iter().any(|(group, own)| *own == state && *group == look.group)
    }

    fn can_be(&self, node: &Node, state: State) -> bool {
        let look = &node.look;
        let is_line = matches!(node.kind, Kind::Item { .. });
        let is_used = is_control(node)
            || is_line
            || takes_click(node)
            || !look.hands.is_empty()
            || look.does.is_some();
        let by_itself = match state {
            State::Hover | State::Pressed | State::FocusSeen | State::Disabled => is_used,
            State::Selected => is_line,
            State::Checked => {
                matches!(node.kind, Kind::Toggle { .. } | Kind::Check { .. } | Kind::Tick { .. })
            }
            State::Renaming => node.action(On::Rename).is_some(),
            State::Empty => matches!(node.kind, Kind::Field { .. } | Kind::Finder { .. }),
            State::Busy => matches!(node.kind, Kind::Button { .. }),
            _ => false,
        };
        by_itself || of_every(look, state) || self.asks(look, state)
    }

    fn part_can_be(&self, part: &Part, state: State) -> bool {
        let is_used =
            !part.on.is_empty() || !part.look.hands.is_empty() || part.look.does.is_some();
        let is_of_use = matches!(state, State::FocusSeen | State::Disabled) && is_used;
        is_of_use || of_every(&part.look, state) || self.asks(&part.look, state)
    }
}

/// What a node and a part can be in alike.
fn of_every(look: &Look, state: State) -> bool {
    let does = look.does.as_deref();
    match state {
        State::Checked => {
            matches!(does, Some(Behaviour::Toggle { .. } | Behaviour::Pick { .. }))
        }
        State::Mixed => matches!(does, Some(Behaviour::Toggle { .. })),
        State::Open => look.above.as_deref().is_some_and(|own| !own.flag.is_empty()),
        State::LessMotion => look.ease.is_some() || look.appears.is_some(),
        _ => false,
    }
}

/// Every state `cond` asks for, with the group it asks it of.
fn each_state<'a>(
    cond: &'a Cond,
    group: Option<&'a str>,
    each: &mut impl FnMut(Option<&str>, State),
) {
    match cond {
        Cond::Is(state) => each(group, *state),
        Cond::Live { .. } | Cond::Wide { .. } | Cond::High { .. } => {}
        Cond::Within(name, own) => each_state(own, Some(name), each),
        Cond::Not(own) => each_state(own, group, each),
        Cond::All(all) | Cond::Any(all) => {
            for own in all {
                each_state(own, group, each);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use backspin_contract::view::{Paint, When};

    use super::*;

    fn button() -> Node {
        let kind = Kind::Button {
            label: "Save".into(),
            icon: None,
            weight: backspin_contract::view::Weight::Normal,
            is_busy: false,
        };
        Node { source: "src/lib.rs:3".into(), ..kind.into() }
    }

    fn waits_for(on: Cond) -> Node {
        let mut own = Node::from(Kind::Row);
        own.look.when.push(When { on, paint: Paint::default(), ..When::default() });
        own
    }

    #[test]
    fn a_view_can_be_in_what_it_shows_and_in_nothing_else() {
        let hand = [State::Hover, State::Pressed, State::FocusSeen];
        let with = |more: &[State]| [&hand, more].concat();
        assert_eq!(applies(&button()), with(&[State::Disabled, State::Busy]));
        let toggle = Kind::Toggle { label: "on".into(), is_on: false };
        assert_eq!(applies(&toggle.into()), with(&[State::Checked, State::Disabled]));
        assert_eq!(applies(&Node::from(Kind::Divider)), []);
        assert_eq!(applies(&waits_for(Cond::Is(State::GameRuns))), [State::GameRuns]);
        assert_eq!(applies(&waits_for(Cond::Is(State::Dark))), [], "that is the theme's");
    }

    #[test]
    fn what_is_asked_of_a_group_is_said_to_the_group() {
        let on = Cond::Within("card".into(), Box::new(Cond::Is(State::Selected)));
        let mut card = Node::from(Kind::Card);
        card.look.group = "card".into();
        card.children.push(waits_for(on));
        assert_eq!(applies(&card), [State::Selected]);
        Forced::all([State::Selected]).say(&mut card);
        assert!(card.look.is_selected && !card.children[0].look.is_selected);
    }

    #[test]
    fn a_state_is_said_to_all_that_can_be_in_it_or_to_one_line() {
        let page = || {
            let other = Node { source: "src/lib.rs:9".into(), ..button() };
            let text = Kind::text("words", backspin_contract::view::TextStyle::Label);
            Node { children: vec![button(), other, text.into()], ..Kind::Column.into() }
        };
        let off = |own: &Node| -> Vec<bool> {
            own.children.iter().map(|own| own.look.disabled_because.is_some()).collect()
        };
        let mut all = page();
        Forced::all([State::Disabled]).say(&mut all);
        assert_eq!(off(&all), [true, true, false]);
        let mut one = page();
        Forced::all([State::Disabled]).only("src/lib.rs:9").say(&mut one);
        assert_eq!(off(&one), [false, true, false]);
        let mut none = page();
        Forced::default().say(&mut none);
        assert_eq!(none, page());
    }

    #[test]
    fn a_state_brings_those_it_never_comes_without() {
        let own = Forced::all([State::Pressed, State::FocusSeen]);
        for state in [State::Hover, State::Pressed, State::Focus, State::FocusWithin] {
            assert!(own.has(state, "anywhere"), "{state:?}");
        }
        assert!(!own.has(State::Dragged, "anywhere"));
        assert!(!own.only("a").has(State::Hover, "b"));
    }
}
