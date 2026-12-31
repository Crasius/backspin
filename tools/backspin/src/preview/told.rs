//! What a hand sends to the add-on, in a line its author reads: what was done, to what, and what
//! goes with it.

use backspin_contract::drawing::{Drawing, Shape};
use backspin_contract::view::{
    Button, Gesture, Hand, HandAt, Keys, Kind, Look, MenuEntry, Node, Phase, Reaction, Value,
};

/// `Double click on "Ahri": at 12, 30 with Ctrl (src/lib.rs:42)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Told {
    pub words: String,
    /// Where the node was made.
    pub source: String,
}

/// What the action `action` of the tree under `root` is, with `value`.
pub(super) fn told(root: &Node, action: u32, value: &Value) -> Told {
    let mut found = None;
    root.each(&mut |node| {
        if found.is_none() {
            found = what(node, action).map(|what| (what, node));
        }
    });
    let Some((what, node)) = found else {
        // The view is another one by now.
        return Told { words: with(&format!("Action {action}"), value), source: String::new() };
    };
    let said = node.look.said();
    let words = node.words();
    let name = if said.is_empty() { words.first().copied().unwrap_or_default() } else { said };
    let whom = if name.is_empty() { String::new() } else { format!(" on \"{name}\"") };
    Told { words: with(&format!("{what}{whom}"), value), source: node.source.clone() }
}

/// What the user did there, when `action` is one of the node's own.
fn what(node: &Node, action: u32) -> Option<String> {
    of_hands(&node.on, &node.look, action).or_else(|| match &node.kind {
        Kind::Menu { entries, .. } => entry(entries, action),
        Kind::Text { runs, .. } => {
            let own = runs.iter().find(|own| own.action == Some(action))?;
            Some(format!("Click on the link \"{}\"", own.text))
        }
        Kind::Drawing(Drawing { shapes, .. }) => of_parts(shapes, action),
        _ => None,
    })
}

fn of_hands(on: &[Reaction], look: &Look, action: u32) -> Option<String> {
    if let Some(own) = on.iter().find(|own| own.action == action) {
        return Some(match own.on {
            backspin_contract::view::On::Open => "Double click".to_owned(),
            other => format!("{other:?}"),
        });
    }
    let hand = look.hands.iter().find(|own| own.action == Some(action));
    hand.map(gesture).or_else(|| entry(&look.menu, action))
}

fn of_parts(shapes: &[Shape], action: u32) -> Option<String> {
    shapes.iter().find_map(|own| match own {
        Shape::Cut { shapes, .. } => of_parts(shapes, action),
        Shape::Part(own) => {
            let did = of_hands(&own.on, &own.look, action);
            let name = if own.key.is_empty() { "a part" } else { &own.key };
            did.map(|did| format!("{did} on {name}")).or_else(|| of_parts(&own.shapes, action))
        }
        _ => None,
    })
}

fn entry(entries: &[MenuEntry], action: u32) -> Option<String> {
    entries.iter().find_map(|own| {
        let is_it = own.action == Some(action);
        if is_it { Some(format!("Menu \"{}\"", own.label)) } else { entry(&own.entries, action) }
    })
}

fn gesture(own: &Hand) -> String {
    let of = |button: Button, what: &str| match button {
        Button::Left => {
            let mut letters = what.chars();
            let first = letters.next().map(|own| own.to_uppercase().to_string());
            first.unwrap_or_default() + letters.as_str()
        }
        other => format!("{other:?} {what}"),
    };
    match &own.what {
        Gesture::Click(button) => of(*button, "click"),
        Gesture::Single(button) => of(*button, "click alone"),
        Gesture::Double(button) => of(*button, "double click"),
        Gesture::Hold { button, ms } => format!("{} for {ms} ms", of(*button, "hold")),
        Gesture::Press(button) => of(*button, "press"),
        Gesture::Release(button) => of(*button, "release"),
        Gesture::Drag { button, .. } => of(*button, "drag"),
        Gesture::Key(key) => format!("Key {key}"),
        Gesture::Wheel => "Wheel".to_owned(),
        Gesture::Hover => "Hover".to_owned(),
        Gesture::Newer => "Something newer".to_owned(),
    }
}

fn with(what: &str, value: &Value) -> String {
    let value = words(value);
    if value.is_empty() { what.to_owned() } else { format!("{what}: {value}") }
}

fn words(value: &Value) -> String {
    match value {
        Value::None => String::new(),
        Value::Bool(own) => own.to_string(),
        Value::Text(own) => format!("{own:?}"),
        Value::Number(own) => own.to_string(),
        Value::Index(own) => format!("choice {own}"),
        Value::Point([x, y]) => format!("{x:.2}, {y:.2}"),
        Value::Hand(own) => hand(own),
        Value::Set { key, value } => format!("{key} to {value}"),
        Value::Picked { key, is_on } => format!("{key} {}", if *is_on { "on" } else { "off" }),
        Value::Range { first, count } => format!("{count} rows from {first}"),
        Value::Placed { key, at: [x, y], .. } => format!("{key} at {x:.0}, {y:.0}"),
        Value::Clips(all) => format!("{} clips", all.len()),
        other @ (Value::Drop(_) | Value::Newer) => format!("{other:?}"),
    }
}

fn hand(own: &HandAt) -> String {
    let phase = match own.phase {
        Phase::Whole => String::new(),
        other => format!("{} ", format!("{other:?}").to_lowercase()),
    };
    let [x, y] = own.at;
    let Keys { ctrl, shift, alt } = own.keys;
    let held = [(ctrl, "Ctrl"), (shift, "Shift"), (alt, "Alt")];
    let held: Vec<&str> = held.into_iter().filter(|own| own.0).map(|own| own.1).collect();
    let held = if held.is_empty() { String::new() } else { format!(" with {}", held.join("+")) };
    let is_moved = own.phase != Phase::Start && own.by.iter().any(|own| own.abs() >= 0.5);
    let by =
        if is_moved { format!(", by {:.0}, {:.0}", own.by[0], own.by[1]) } else { String::new() };
    format!("{phase}at {x:.0}, {y:.0}{by}{held}")
}

#[cfg(test)]
mod tests {
    use backspin_contract::view::{On, TextStyle};

    use super::*;

    #[test]
    fn an_author_reads_what_was_done_to_what_and_what_came_with_it() {
        let mut row = Node::from(Kind::Row);
        row.children = vec![Kind::text("Ahri", TextStyle::Label).into()];
        row.source = "src/lib.rs:42".to_owned();
        row.on = vec![Reaction { on: On::Open, action: 1 }];
        let hand = |what, action| Hand { what, action: Some(action), ..Hand::default() };
        row.look.hands = vec![
            hand(Gesture::Click(Button::Right), 2),
            hand(Gesture::Drag { button: Button::Left, has_path: false }, 3),
            hand(Gesture::Key("Delete".into()), 4),
        ];
        let inner = MenuEntry { label: "Copy".into(), action: Some(5), ..MenuEntry::default() };
        let outer = MenuEntry { label: "More".into(), entries: vec![inner], ..Default::default() };
        row.look.menu = vec![outer];
        let page = Node { children: vec![row], ..Kind::Column.into() };
        let keys = Keys { ctrl: true, ..Keys::default() };
        let at = |phase, by| {
            Value::Hand(HandAt { at: [12.4, 30.0], by, phase, keys, ..HandAt::default() })
        };
        let cases = [
            (1, Value::None, "Double click on \"Ahri\""),
            (2, at(Phase::Whole, [0.0; 2]), "Right click on \"Ahri\": at 12, 30 with Ctrl"),
            (3, at(Phase::End, [5.0, -2.0]), "Drag on \"Ahri\": end at 12, 30, by 5, -2 with Ctrl"),
            (4, Value::Text("a".into()), "Key Delete on \"Ahri\": \"a\""),
            (5, Value::None, "Menu \"Copy\" on \"Ahri\""),
        ];
        for (action, value, expected) in cases {
            let own = told(&page, action, &value);
            assert_eq!((own.words.as_str(), own.source.as_str()), (expected, "src/lib.rs:42"));
        }
        let gone = told(&page, 9, &Value::Bool(true));
        assert_eq!((gone.words.as_str(), gone.source.as_str()), ("Action 9: true", ""));
    }
}
