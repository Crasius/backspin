//! What there is to name in a view: for the hand of a test, and for the sentence that ends one which named
//! something else.

use backspin_contract::view::{Behaviour, Button, Gesture, Keys, Kind, Node, On, Value};

use super::{What, hears};
use crate::test::shown::{first, own_name};

/// What a test asked for, or the sentence that ends it, at the line of the test.
pub(in crate::test) trait OrSay<V> {
    #[track_caller]
    fn or_say(self, what_is_wrong: impl FnOnce() -> String) -> V;
}

impl<V> OrSay<V> for Option<V> {
    #[track_caller]
    fn or_say(self, what_is_wrong: impl FnOnce() -> String) -> V {
        match self {
            Some(own) => own,
            None => panic!("{}", what_is_wrong()),
        }
    }
}

/// How many names a sentence says at most.
const MOST: usize = 12;

/// That nothing is called so, and what `all` there is: "nothing called `Ace` can be dragged; there is `Clutch`".
pub(in crate::test) fn not_there(called: &str, all: impl IntoIterator<Item = String>) -> String {
    let mut names: Vec<String> = Vec::new();
    for name in all {
        if !name.is_empty() && !names.contains(&name) {
            names.push(name);
        }
    }
    let more = names.len().saturating_sub(MOST);
    let mut said: Vec<String> = names.iter().take(MOST).map(|own| format!("`{own}`")).collect();
    if more > 0 {
        said.push(format!("{more} more"));
    }
    match said.split_last() {
        None => format!("{called}, and nothing else here is it either"),
        Some((last, [])) => format!("{called}; there is {last}"),
        Some((last, others)) => format!("{called}; there is {} and {last}", others.join(", ")),
    }
}

/// What a hand would do to something, as the end of a sentence: `can be dragged`.
pub(in crate::test) fn can(what: &Gesture) -> String {
    let button = |own: &Button| match own {
        Button::Left => "",
        Button::Right => " with the right button",
        Button::Middle => " with the middle button",
        _ => " with that button",
    };
    match what {
        Gesture::Click(own) | Gesture::Single(own) => format!("can be clicked{}", button(own)),
        Gesture::Double(own) => format!("can be double-clicked{}", button(own)),
        Gesture::Hold { button: own, .. } => format!("can be held down{}", button(own)),
        Gesture::Press(_) => "hears a press".to_owned(),
        Gesture::Release(_) => "hears the button come up".to_owned(),
        Gesture::Drag { button: own, .. } => format!("can be dragged{}", button(own)),
        Gesture::Wheel => "hears the wheel".to_owned(),
        Gesture::Hover => "hears the pointer come".to_owned(),
        Gesture::Key(key) => format!("hears the key {key}"),
        Gesture::Newer => "hears that".to_owned(),
    }
}

/// What a test can call it.
fn name_of(own: What<'_>) -> String {
    match own {
        What::Node(node) => {
            let words = node.words();
            let own = [node.look.name.as_str(), own_name(node), &node.look.hint];
            let mut all = own.into_iter().chain(words.first().copied());
            all.find(|own| !own.is_empty()).unwrap_or_default().to_owned()
        }
        What::Part(part) => {
            let said = part.look.said();
            if said.is_empty() { part.key.clone() } else { said.to_owned() }
        }
    }
}

fn each<'a>(own: What<'a>, look: &mut dyn FnMut(What<'a>)) {
    look(own);
    own.any(&mut |inside| {
        each(inside, look);
        false
    });
}

/// The names of all that this hand does something to, from the top; for a click also what a click switches.
pub(in crate::test) fn all_for(tree: &Node, hand: (&Gesture, Keys)) -> Vec<String> {
    let is_click = *hand.0 == Gesture::Click(Button::Left);
    let mut names = Vec::new();
    each(What::Node(tree), &mut |own| {
        if hears(own, hand) {
            names.push(name_of(own));
        }
        let What::Node(node) = own else { return };
        if !is_click {
            return;
        }
        if let Kind::Text { runs, .. } = &node.kind {
            names.extend(runs.iter().filter(|own| own.is_link()).map(|own| own.text.clone()));
        }
        names.extend(choices(node).into_iter().map(str::to_owned));
        if switched(node).is_some() {
            names.push(name_of(own));
        }
        let entries = match &node.kind {
            Kind::Menu { entries, .. } => entries.as_slice(),
            Kind::Sheet(own) => own.keys.as_slice(),
            _ => &[],
        };
        names.extend(entries.iter().chain(&node.look.menu).map(|own| own.label.clone()));
    });
    names
}

/// The names of all that answers `on`, from the top; a control in a setting has the setting's.
pub(in crate::test) fn all_that_answer(tree: &Node, on: On) -> Vec<String> {
    let mut names = Vec::new();
    each(What::Node(tree), &mut |own| {
        let What::Node(node) = own else { return };
        if node.action(on).is_some() {
            names.push(name_of(own));
        }
        if let Kind::Setting { label } = &node.kind
            && first(node, on).is_some()
        {
            names.push(label.clone());
        }
    });
    names
}

/// The names of all that behave so, from the top.
pub(in crate::test) fn all_that_do(tree: &Node, does: &dyn Fn(&Behaviour) -> bool) -> Vec<String> {
    let mut names = Vec::new();
    each(What::Node(tree), &mut |own| {
        if own.look().does.as_deref().is_some_and(does) {
            names.push(name_of(own));
        }
    });
    names
}

/// The words of what a control lets the user choose from, where they all stand there or in its list.
pub(in crate::test) fn choices(node: &Node) -> Vec<&str> {
    match &node.kind {
        Kind::Select { choices, .. }
        | Kind::Segments { choices, .. }
        | Kind::Tabs { choices, .. } => choices.iter().map(|own| own.label.as_str()).collect(),
        _ => Vec::new(),
    }
}

/// The value of the choice of `node` that is called so.
pub(in crate::test) fn choice(node: &Node, name: &str) -> Option<Value> {
    let at = choices(node).into_iter().position(|own| own == name)?;
    u32::try_from(at).ok().map(Value::Index)
}

/// What a click makes of a switch.
fn switched(node: &Node) -> Option<Value> {
    match &node.kind {
        Kind::Toggle { is_on, .. } | Kind::Check { is_on, .. } | Kind::Tick { is_on, .. } => {
            Some(Value::Bool(!is_on))
        }
        _ => None,
    }
}

/// What a click on the switch called `name`, or on the choice called so, changes in the control it is of.
pub(in crate::test) fn clicked<'a>(node: &'a Node, name: &str) -> Option<(&'a Node, Value)> {
    let is_open = node.look.disabled_because.is_none();
    let own = || {
        let is_it = super::is_called(node, name);
        choice(node, name).or_else(|| is_it.then(|| switched(node)).flatten())
    };
    if is_open && let Some(value) = own() {
        return Some((node, value));
    }
    let above = node.look.above.as_deref().map(|own| &own.node);
    let mut inside = node.children.iter().chain(&node.tools).chain(above);
    inside.find_map(|child| clicked(child, name))
}
