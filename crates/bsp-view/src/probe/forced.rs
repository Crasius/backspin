//! States put on a view from outside, to see it in each without a hand.
//!
//! Two halves, because a state comes from two sides. What a node says of itself (that it is on, that
//! it cannot be used) is written into the tree ([`Forced::say`]), so the app's own controls show it
//! like any other view's. What the hand or the app knows is answered where a look asks for it
//! (`alive`), and shown on what says nothing itself ([`super`]).

use backspin_contract::drawing::{Drawing, Part, Shape};
use backspin_contract::view::{Behaviour, Button, Cond, Gesture, Kind, Look, Node, On, State};

use crate::alive::{States, What, World, turned};
use crate::view::{is_control, takes_click};

/// The states a tool puts on a view, or on some of its nodes.
#[derive(Clone, Debug, Default)]
pub struct Forced(Vec<Ask>);

#[derive(Clone, Debug)]
struct Ask {
    states: States,
    whom: Whom,
}

#[derive(Clone, Debug)]
enum Whom {
    All,
    /// What is made in this line ([`Node::source`]).
    Line(String),
    /// What has this name, by whoever knows how nodes are called.
    Called(String, fn(&Node, &str) -> bool),
}

impl Ask {
    /// Whether `what`, made in the line `source`, is to be in `state`.
    fn means(&self, state: State, what: What<'_>, source: &str) -> bool {
        self.states.has(state)
            && match (&self.whom, what) {
                (Whom::All, _) => true,
                (Whom::Line(own), _) => own == source,
                // The pointer on something is on all it stands in, and so is the keyboard within.
                (Whom::Called(name, is_it), What::Node(node))
                    if matches!(state, State::Hover | State::FocusWithin) =>
                {
                    let mut holds = false;
                    node.each(&mut |own| {
                        holds |= is_it(own, name);
                        if let Kind::Drawing(own) = &own.kind {
                            holds |= holds_part(&own.shapes, name);
                        }
                    });
                    holds
                }
                (Whom::Called(name, is_it), What::Node(node)) => is_it(node, name),
                (Whom::Called(name, _), What::Part(part)) => {
                    is_part(part, name) || (state == State::Hover && holds_part(&part.shapes, name))
                }
            }
    }
}

/// An area of a drawing is called by its key or by the name it has for a screen reader.
fn is_part(own: &Part, name: &str) -> bool {
    own.key == name || own.look.said() == name
}

fn holds_part(all: &[Shape], name: &str) -> bool {
    all.iter().any(|own| match own {
        Shape::Part(own) => is_part(own, name) || holds_part(&own.shapes, name),
        Shape::Cut { shapes, .. } => holds_part(shapes, name),
        _ => false,
    })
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
        Self(vec![Ask { states: own, whom: Whom::All }])
    }

    /// Only on what is made in this line ([`Node::source`]).
    #[must_use]
    pub fn only(self, source: &str) -> Self {
        self.on(&Whom::Line(source.to_owned()))
    }

    /// Only on what has this name, which `is_it` finds out. The pointer is then on what it stands in
    /// as well, and what opens because of it opens.
    #[must_use]
    pub fn called(self, name: &str, is_it: fn(&Node, &str) -> bool) -> Self {
        self.on(&Whom::Called(name.to_owned(), is_it))
    }

    fn on(mut self, whom: &Whom) -> Self {
        for own in &mut self.0 {
            own.whom.clone_from(whom);
        }
        self
    }

    /// These and `other`.
    #[must_use]
    pub fn and(mut self, other: Self) -> Self {
        self.0.extend(other.0);
        self
    }

    pub(crate) fn is_none(&self) -> bool {
        self.0.iter().all(|own| own.states == States::default())
    }

    pub(crate) fn has(&self, state: State, what: What<'_>, source: &str) -> bool {
        self.0.iter().any(|own| own.means(state, what, source))
    }

    /// Whether it is one node that is in it, as by a hand, and not all of a view.
    pub(crate) fn has_by_name(&self, state: State, what: What<'_>) -> bool {
        let mut named = self.0.iter().filter(|own| matches!(own.whom, Whom::Called(..)));
        named.any(|own| own.means(state, what, ""))
    }

    /// What is around the view, where that is what is forced.
    pub(crate) fn around(&self, own: World) -> World {
        let is = |state, own| own || self.0.iter().any(|ask| ask.states.has(state));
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
        self.say_to(root, &asked);
    }

    fn say_to(&self, node: &mut Node, asked: &Asked) {
        for state in State::ALL {
            let is_so = self.has(state, What::Node(node), &node.source);
            if is_so && asked.can_be(node, state) {
                of_kind(&mut node.kind, state);
                of_look(&mut node.look, state);
            }
        }
        if let Kind::Drawing(Drawing { shapes, .. }) = &mut node.kind {
            let source = &node.source;
            change_parts(shapes, &mut |part| {
                for state in State::ALL {
                    let is_so = self.has(state, What::Part(part), source);
                    if is_so && asked.part_can_be(part, state) {
                        of_look(&mut part.look, state);
                    }
                }
            });
        }
        let above = node.look.above.as_deref_mut().map(|own| &mut own.node);
        for own in node.children.iter_mut().chain(&mut node.tools).chain(above) {
            self.say_to(own, asked);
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
        // What is only turned has the ring of the keyboard, and else what it says itself.
        let is_clicked = is_control(node)
            || look.drags.is_some()
            || is_line
            || takes_click(node)
            || look.hands.iter().any(|own| own.what == Gesture::Click(Button::Left))
            || matches!(
                look.does.as_deref(),
                Some(Behaviour::Press | Behaviour::Toggle { .. } | Behaviour::Pick { .. })
            );
        let by_itself = match state {
            State::FocusSeen => is_clicked || turned(look).is_some(),
            State::Hover | State::Pressed | State::Disabled => is_clicked,
            State::Selected => is_line || look.clip.is_some(),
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
        of_every(&part.look, state) || self.asks(&part.look, state)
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
        Cond::Live { .. } | Cond::Plays(_) | Cond::Wide { .. } | Cond::High { .. } => {}
        Cond::Within(name, own) | Cond::Anywhere(name, own) => each_state(own, Some(name), each),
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
    fn a_hand_on_an_area_is_on_the_drawing_and_on_no_other_area() {
        let area = |key: &str| Shape::Part(Box::new(Part { key: key.into(), ..Part::default() }));
        let shapes = vec![area("tide"), area("kiln")];
        let map = Node::from(Kind::Drawing(Drawing { shapes, ..Drawing::new(10.0, 10.0) }));
        let hover = Forced::all([State::Hover]).called("tide", |_, _| false);
        let Kind::Drawing(own) = &map.kind else { unreachable!("it is one") };
        let parts = own.shapes.iter().map(|own| match own {
            Shape::Part(own) => hover.has(State::Hover, What::Part(own), ""),
            _ => false,
        });
        assert_eq!(parts.collect::<Vec<_>>(), [true, false]);
        assert!(hover.has(State::Hover, What::Node(&map), ""));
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
        let node = button();
        let has = |own: &Forced, state, source| own.has(state, What::Node(&node), source);
        for state in [State::Hover, State::Pressed, State::Focus, State::FocusWithin] {
            assert!(has(&own, state, "anywhere"), "{state:?}");
        }
        assert!(!has(&own, State::Dragged, "anywhere"));
        assert!(!has(&own.only("a"), State::Hover, "b"));
    }

    #[test]
    fn what_has_a_name_is_under_the_hand_with_all_it_stands_in() {
        let is_it = |node: &Node, name: &str| {
            let mut words = Vec::new();
            node.own_words(&mut words);
            words.contains(&name)
        };
        let hover = Forced::all([State::Hover]).called("Save", is_it);
        let own = Forced::all([State::FocusSeen]).called("Zed", is_it).and(hover);
        let (save, other) = (button(), Node::from(Kind::Row));
        let card = Node { children: vec![save.clone()], ..Kind::Card.into() };
        let has = |state, node: &Node| own.has(state, What::Node(node), "");
        assert_eq!([&save, &card, &other].map(|own| has(State::Hover, own)), [true, true, false]);
        assert!(!has(State::FocusSeen, &save), "the keyboard is on another");
        assert!(own.has_by_name(State::Hover, What::Node(&save)));
        assert!(!Forced::all([State::Hover]).has_by_name(State::Hover, What::Node(&save)));
    }
}
