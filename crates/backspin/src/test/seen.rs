//! What a user sees of a view and does to it with a hand: the app's side of looks, for a test.
//!
//! It knows what the pointer is over, how much room the view has and the values that live in the
//! app, and asks the same rules the app draws by ([`Look::now`]). It measures nothing: a width is
//! the view's, or what a view around it says of itself.
//!
//! [`Look::now`]: backspin_contract::view::Look::now

use std::collections::BTreeMap;

use backspin_contract::drawing::{Part, Shape};
use backspin_contract::view::{
    Around, Behaviour, Button, Effect, Gesture, Hand, HandAt, Keys, Kind, Live, LiveValue, Look,
    MenuEntry, Need, Node, On, Reaction, State, Value, answering,
};

use super::Shown;
use crate::Addon;
use crate::view::Trigger;

/// What a test has the user do with a view, besides the clicks.
pub(super) struct Eyes {
    /// What each value in the app was said to begin with, and what it is.
    lives: BTreeMap<String, (LiveValue, f64)>,
    /// The name of what the pointer is over, and of what has the keyboard.
    hovered: Option<String>,
    focused: Option<String>,
    size: [f32; 2],
}

impl Default for Eyes {
    /// A page of the window the app opens with.
    fn default() -> Self {
        let size = [1100.0, 760.0];
        Self { lives: BTreeMap::new(), hovered: None, focused: None, size }
    }
}

impl Eyes {
    /// The add-on showed the view anew: another start than before takes the place of what the user
    /// made of a value, and one that is not named any more is gone.
    pub fn look_at(&mut self, lives: &[Live]) {
        let before = std::mem::take(&mut self.lives);
        let now = lives.iter().map(|own| {
            let kept = before.get(&own.key).filter(|(start, _)| *start == own.value);
            let start = match &own.value {
                LiveValue::Flag(is_on) => f64::from(u8::from(*is_on)),
                LiveValue::Number(at) => *at,
                LiveValue::Clock { at, .. } => f64::from(*at),
                LiveValue::Pointer { .. } => 0.0,
            };
            (own.key.clone(), (own.value.clone(), kept.map_or(start, |(_, now)| *now)))
        });
        self.lives = now.collect();
    }

    fn does(&mut self, effects: &[Effect]) {
        for effect in effects {
            let (key, to) = match effect {
                Effect::Flip(key) => (key, None),
                Effect::Set(key, to) => (key, Some(*to)),
            };
            if let Some((_, now)) = self.lives.get_mut(key) {
                *now = to.unwrap_or(if *now == 0.0 { 1.0 } else { 0.0 });
            }
        }
    }
}

/// A node where it stands.
struct Stand<'a> {
    node: &'a Node,
    around: Option<&'a Self>,
    eyes: &'a Eyes,
    width: f32,
}

fn is_called(node: &Node, name: &str) -> bool {
    super::shown::own_name(node) == name || node.look.hint == name || node.look.name == name
}

fn holds(node: &Node, name: Option<&String>) -> bool {
    let Some(name) = name else { return false };
    let mut is_in = false;
    node.each(&mut |own| is_in |= is_called(own, name));
    is_in
}

impl Around for Stand<'_> {
    fn is(&self, state: State) -> bool {
        if let Some(is_so) = self.node.is_by_itself(state) {
            return is_so;
        }
        let focused = self.eyes.focused.as_ref();
        match state {
            State::Hover => {
                self.node.look.disabled_because.is_none()
                    && holds(self.node, self.eyes.hovered.as_ref())
            }
            State::Focus | State::FocusSeen => {
                focused.is_some_and(|name| is_called(self.node, name))
            }
            State::FocusWithin => holds(self.node, focused),
            State::Dark => true,
            _ => false,
        }
    }

    #[expect(clippy::cast_possible_truncation, reason = "a look is drawn with these")]
    fn live(&self, key: &str) -> Option<f32> {
        if !key.is_empty() {
            return self.eyes.lives.get(key).map(|(_, now)| *now as f32);
        }
        match self.node.look.does.as_deref() {
            Some(Behaviour::Range(own)) if own.live.is_empty() => Some(own.at as f32),
            Some(Behaviour::Range(own)) => self.live(&own.live),
            _ => self.around?.live(key),
        }
    }

    fn room(&self) -> [f32; 2] {
        [self.width, self.eyes.size[1]]
    }

    fn group(&self, name: &str) -> Option<&dyn Around> {
        let around = self.around?;
        if around.node.look.group == name { Some(around) } else { around.group(name) }
    }
}

/// Hands every node that is seen to `look`, from the top.
fn walk<'a>(own: &Stand<'_>, node: &'a Node, look: &mut impl FnMut(&'a Node)) {
    let (paint, room) = own.node.look.now(own, true);
    let is_hidden = paint.is_hidden == Some(true)
        && !(node.look.can_be_revealed() && own.is(State::FocusWithin));
    if room.is_gone == Some(true) || is_hidden {
        return;
    }
    look(node);
    let given = room.width.filter(|own| !own.is_share).map(|own| own.to.at);
    let width = given.or(node.look.width).unwrap_or(own.width);
    let above = node.look.above.as_deref().filter(|above| {
        let is_open = own.live(&above.flag).is_some_and(|now| now > 0.0);
        if above.flag.is_empty() { own.is(State::Hover) || own.is(State::Focus) } else { is_open }
    });
    // The tools of a line show under the pointer.
    let tools = if own.is(State::Hover) { node.tools.as_slice() } else { &[] };
    let inside = node.children.iter().chain(tools).chain(above.map(|own| &own.node));
    for child in inside {
        walk(&Stand { node: child, around: Some(own), eyes: own.eyes, width }, child, look);
    }
}

pub(super) fn words<'a>(tree: &'a Node, eyes: &Eyes) -> Vec<&'a str> {
    let mut words = Vec::new();
    let root = Stand { node: tree, around: None, eyes, width: eyes.size[0] };
    walk(&root, tree, &mut |node| node.own_words(&mut words));
    words
}

/// What a hand meets: a node or a part of a drawing.
struct Met<'a> {
    look: &'a Look,
    on: &'a [Reaction],
}

/// What is called so and answers this hand, from the top; what happens then.
fn meets(node: &Node, name: &str, hand: (&Gesture, Keys)) -> Option<(Option<u32>, Vec<Effect>)> {
    let is_it = is_called(node, name) || node.words().first() == Some(&name);
    let own = is_it.then(|| answer(&Met { look: &node.look, on: &node.on }, hand)).flatten();
    let own = own.or_else(|| match &node.kind {
        Kind::Drawing(drawn) => part(&drawn.shapes, name, hand),
        Kind::Text { runs, .. } => {
            let link = runs.iter().find(|own| own.text == name && own.action.is_some());
            link.map(|own| (own.action, Vec::new()))
        }
        _ => None,
    });
    let own = own.or_else(|| {
        let of_kind =
            if let Kind::Menu { entries, .. } = &node.kind { entries.as_slice() } else { &[] };
        entry(node.look.menu.iter().chain(of_kind), name)
    });
    let above = node.look.above.as_deref().map(|own| &own.node);
    let mut inside = node.children.iter().chain(&node.tools).chain(above);
    own.or_else(|| inside.find_map(|child| meets(child, name, hand)))
}

/// The entry of a menu that is called so.
fn entry<'a>(
    mut all: impl Iterator<Item = &'a MenuEntry>,
    name: &str,
) -> Option<(Option<u32>, Vec<Effect>)> {
    all.find_map(|own| {
        let is_it = own.label == name && (own.action.is_some() || !own.does.is_empty());
        if is_it { Some((own.action, own.does.clone())) } else { entry(own.entries.iter(), name) }
    })
}

fn part(all: &[Shape], name: &str, hand: (&Gesture, Keys)) -> Option<(Option<u32>, Vec<Effect>)> {
    all.iter().find_map(|shape| match shape {
        Shape::Cut { shapes, .. } => part(shapes, name, hand),
        Shape::Part(own) => {
            let Part { key, look, on, .. } = own.as_ref();
            let is_it = key == name || look.said() == name;
            let answer = is_it.then(|| answer(&Met { look, on }, hand)).flatten();
            answer.or_else(|| part(&own.shapes, name, hand))
        }
        _ => None,
    })
}

fn answer(met: &Met<'_>, (what, keys): (&Gesture, Keys)) -> Option<(Option<u32>, Vec<Effect>)> {
    if met.look.disabled_because.is_some() {
        return None;
    }
    if let Some(at) = answering(&met.look.hands, |own| same(own, what), keys) {
        let Hand { action, does, .. } = met.look.hands.get(at)?;
        return Some((*action, does.clone()));
    }
    let on = match what {
        Gesture::Click(Button::Left) => On::Click,
        Gesture::Double(Button::Left) => On::Open,
        _ => return None,
    };
    let own = met.on.iter().find(|own| own.on == on)?;
    Some((Some(own.action), Vec::new()))
}

/// Whether these are the same thing to do; how long and with what it comes is the view's to say.
fn same(own: &Gesture, asked: &Gesture) -> bool {
    match (own, asked) {
        (Gesture::Hold { button: own, .. }, Gesture::Hold { button: asked, .. })
        | (Gesture::Drag { button: own, .. }, Gesture::Drag { button: asked, .. }) => own == asked,
        _ => own == asked,
    }
}

impl<T: Addon> Shown<'_, T> {
    fn eyes(&mut self) -> &mut Eyes {
        self.app.eyes.entry(self.view).or_default()
    }

    /// The pointer rests on what is called so.
    pub fn hovers(&mut self, name: &str) -> &mut Self {
        self.eyes().hovered = Some(name.to_owned());
        self
    }

    /// The keyboard is on what is called so.
    pub fn focuses(&mut self, name: &str) -> &mut Self {
        self.eyes().focused = Some(name.to_owned());
        self
    }

    /// The view has so much room, in points. It is 1100 by 760 in a new test.
    pub fn sized(&mut self, width: f32, height: f32) -> &mut Self {
        self.eyes().size = [width, height];
        self
    }

    /// Does something with a hand to what is called so: `by_hand("Ace", Click.ctrl())`. What is
    /// drawn in a drawing is called by its name or its key.
    ///
    /// # Panics
    /// When nothing of that name answers it.
    pub fn by_hand(&mut self, name: &str, trigger: impl Trigger) -> &mut Self {
        self.by_hand_at(name, trigger, HandAt::default())
    }

    /// [`Shown::by_hand`] with what the handler gets: where, how far, which part of a drag.
    ///
    /// # Panics
    /// When nothing of that name answers it.
    pub fn by_hand_at(&mut self, name: &str, trigger: impl Trigger, mut at: HandAt) -> &mut Self {
        let (what, held) = trigger.into_gesture();
        let [ctrl, shift, alt] = [held.ctrl, held.shift, held.alt].map(|own| own == Need::Yes);
        at.keys = Keys { ctrl, shift, alt };
        let met = meets(self.tree(), name, (&what, at.keys));
        let (action, does) =
            met.unwrap_or_else(|| panic!("nothing called `{name}` answers {what:?}"));
        self.eyes().does(&does);
        match action {
            Some(action) => self.act(action, Value::Hand(at)),
            None => self,
        }
    }

    /// Turns what is called so to a number: a `range(..)`.
    ///
    /// # Panics
    /// When there is none of that name.
    pub fn turns(&mut self, name: &str, to: f64) -> &mut Self {
        let found = super::shown::find_node(self.tree(), &|own| {
            is_called(own, name) && matches!(own.look.does.as_deref(), Some(Behaviour::Range(_)))
        });
        let node = found.unwrap_or_else(|| panic!("nothing called `{name}` can be turned"));
        let Some(Behaviour::Range(own)) = node.look.does.as_deref() else { return self };
        let (live, action) = (own.live.clone(), node.action(On::Change));
        self.eyes().does(&[Effect::Set(live, to)]);
        match action {
            Some(action) => self.act(action, Value::Number(to)),
            None => self,
        }
    }
}
