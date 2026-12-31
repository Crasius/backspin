//! A view that is open: reading it, and hands to click with.

use std::borrow::Cow;
use std::sync::LazyLock;

use backspin_contract::clip::ClipId;
use backspin_contract::encode;
use backspin_contract::message::{ToAddon, ViewId};
use backspin_contract::op::{Op, SheetKind};
use backspin_contract::place::{Content, Contribution};
use backspin_contract::view::{
    self, BoardPart, Button, Gesture, Kind, MenuEntry, Node, On, PickRow, Spot, Takes, Value,
};

use super::seen::hands::can_be_clicked;
use super::seen::names::{OrSay, all_that_answer, choice, choices, clicked, not_there};
use super::seen::usable::{cannot, usable};
use super::seen::{Eyes, words};
use super::{Around, Place, SHOTS, TestApp};
use crate::Addon;
use crate::action::Carried;
use backspin_contract::message::Changed;

/// What an empty place shows.
pub(super) static NOTHING: LazyLock<Node> = LazyLock::new(Node::default);

/// A view that is open.
pub struct Shown<'a, T> {
    pub(super) app: Around<'a, T>,
    pub(super) view: ViewId,
}

#[expect(
    clippy::multiple_inherent_impl,
    reason = "what a hand does to it stands in a file of its own"
)]
impl<T: Addon> Shown<'_, T> {
    /// The tree as the app has it now.
    ///
    /// # Panics
    /// When the place shows no view.
    #[track_caller]
    pub fn tree(&self) -> &Node {
        match self.app.shown.get(&self.view) {
            Some((_, Content::View(node))) => node,
            Some((_, Content::Nothing)) => &NOTHING,
            other => panic!("no view is shown here: {other:?}"),
        }
    }

    /// The tree as a hand meets it: what is disabled answers nothing.
    #[track_caller]
    pub(super) fn usable(&self) -> Node {
        usable(self.tree())
    }

    /// The words the user sees from top to bottom, one text to a line: none of what is folded or
    /// shows only under the pointer.
    pub fn text(&self) -> String {
        self.seen().join("\n")
    }

    fn seen(&self) -> Vec<Cow<'_, str>> {
        let all = self.app.library.guests.borrow();
        let guests = |region: &str| all.get(region).cloned().unwrap_or_default();
        match self.app.eyes.get(&self.view) {
            Some(eyes) => words((self.tree(), &guests), eyes),
            None => words((self.tree(), &guests), &Eyes::default()),
        }
    }

    /// Whether the add-on shows nothing here.
    pub fn is_empty(&self) -> bool {
        matches!(self.app.shown.get(&self.view), Some((_, Content::Nothing)))
    }

    /// Hands the view over to `backspin shot`, which makes a picture of it, and to `backspin
    /// preview`; in any other test run this does nothing. It is drawn as it stands in the test: as
    /// large as it was [`sized`](Shown::sized), with the pointer and the keyboard where they are
    /// and every clock where it is.
    ///
    /// ```ignore
    /// app.page("week").shot("a full week");
    /// ```
    ///
    /// # Panics
    /// When the picture's place cannot be written.
    #[track_caller]
    pub fn shot(&self, name: &str) -> &Self {
        if let Some(folder) = std::env::var_os(SHOTS) {
            let folder = std::path::PathBuf::from(folder);
            let (own, tree) = (self.stands_as(), self.tree().clone());
            let shot = match self.app.eyes.get(&self.view) {
                Some(eyes) => eyes.hands_over(own, tree),
                None => Eyes::default().hands_over(own, tree),
            };
            let written = std::fs::create_dir_all(&folder)
                .and_then(|()| std::fs::write(folder.join(format!("{name}.view")), encode(&shot)));
            written.unwrap_or_else(|error| panic!("{}: {error}", folder.display()));
        }
        self
    }

    /// What the view is in `setup`, or which sheet, and how that stands over the app.
    pub(super) fn stands_as(&self) -> (Contribution, Option<SheetKind>) {
        let id = self.app.subjects.get(&self.view).map_or("", |(own, _)| own.as_str());
        if let Some(own) = self.app.setup.contributions.iter().find(|own| own.id == id) {
            return (own.clone(), None);
        }
        let sheet = self.app.open.iter().find_map(|(_, op)| match op {
            Op::Sheet { id: own, title, kind, .. } if own == id => {
                Some((Contribution::new(id, Place::Sheet, title.clone()), Some(*kind)))
            }
            _ => None,
        });
        sheet.unwrap_or_else(|| (Contribution::new("", Place::Page, ""), None))
    }

    /// The app the view is open in, to look at what the add-on did while it is:
    /// `assert_eq!(dialog.app().jobs(), ["Make the film"])`.
    pub fn app(&self) -> &TestApp<T> {
        &self.app
    }

    /// Something happens elsewhere while the view stays open.
    pub fn outside(&mut self, happens: impl FnOnce(&mut TestApp<T>)) -> &mut Self {
        happens(&mut self.app);
        self
    }

    /// Whether the user sees these words in it.
    pub fn sees(&self, words: &str) -> bool {
        self.seen().iter().any(|own| own.contains(words))
    }

    /// What the user would lose if the sheet closed now
    /// ([`Sheet::unsaved`](crate::sheet::Sheet::unsaved)).
    pub fn unsaved(&self) -> Option<&str> {
        let Kind::Sheet(own) = &self.tree().kind else { return None };
        Some(own.unsaved.as_str()).filter(|words| !words.is_empty())
    }

    /// What is called so: a line, a button, a text; its hint and its name for a screen reader
    /// count too.
    ///
    /// # Panics
    /// When nothing is.
    #[track_caller]
    pub fn node(&self, name: &str) -> &Node {
        named(self.tree(), name).or_say(|| {
            let mut own = Vec::new();
            self.tree().each(&mut |node| own.push(own_name(node).to_owned()));
            not_there(&format!("nothing is called `{name}`"), own)
        })
    }

    /// The clip that what is called so is to the app (`.clip(..)`). As with a hand, a word on a row
    /// stands for the row.
    pub fn clip_of(&self, name: &str) -> Option<ClipId> {
        around(self.tree(), name, &|own: &Node| own.look.clip.is_some())?.look.clip
    }

    /// Clicks what is called so: a button, a line, an entry, a switch, one of the choices of `segments`,
    /// `tabs` or a `select`. A button that [`keeps`](crate::view::View::keeps) secrets keeps what was typed
    /// into their fields.
    ///
    /// # Panics
    /// When nothing of that name can be clicked.
    #[track_caller]
    pub fn click(&mut self, name: &str) -> &mut Self {
        // What the user clicked is what was there before the button kept anything.
        let (tree, revision) = (self.usable(), self.revision());
        let has_kept = self.keeps_typed(&tree, name);
        if let Some(action) = find(&tree, name, On::Click) {
            return self.act_on(revision, action, Value::None);
        }
        let control = clicked(&tree, name);
        match control.and_then(|(own, value)| Some((own.action(On::Change)?, value))) {
            Some((action, value)) => self.act_on(revision, action, value),
            None if has_kept && !can_be_clicked(&tree, name) => self,
            None => {
                let at = self.hand_over(name);
                let click = Gesture::Click(Button::Left);
                self.by_hand_on((&tree, revision), name, (&click, at))
            }
        }
    }

    /// The button called `name` keeps the secrets it says, all of them or, while the app takes one of them
    /// for none, not any. Whether there is such a button.
    fn keeps_typed(&mut self, tree: &Node, name: &str) -> bool {
        let is_it = |own: &Node| {
            let is_called = is_called(own, name) || own.words().first() == Some(&name);
            is_called && !own.look.keeps.is_empty()
        };
        let Some(button) = find_node(tree, &is_it) else { return false };
        // The fields are empty then, whatever comes of it.
        let secrets = button.look.keeps.iter();
        let typed: Vec<_> =
            secrets.map(|own| (own, self.eyes().typed.remove(own).unwrap_or_default())).collect();
        if typed.iter().any(|(_, words)| words.is_empty() || words.contains(['\n', '\r'])) {
            return true;
        }
        for (name, words) in typed {
            self.app.library.give_secret(name, Some(&words));
        }
        self.app.tell(ToAddon::Changed(Changed::Settings));
        true
    }

    /// Clicks an entry or a button that belongs to what is called `name`: `Delete` of a line.
    ///
    /// # Panics
    /// When it has none.
    #[track_caller]
    pub fn click_in(&mut self, name: &str, what: &str) -> &mut Self {
        self.node(name);
        let tree = self.usable();
        let own = named(&tree, name);
        let action = own.and_then(|own| find(own, what, On::Click));
        let action = action.or_say(|| match own.map(|own| cannot(own, what, "", [])) {
            Some(why) if why.starts_with(&format!("`{what}`")) => why,
            _ => format!("`{name}` has no `{what}` to click"),
        });
        self.act(action, Value::None)
    }

    /// Does anything a user can do to what is called so.
    ///
    /// # Panics
    /// When it cannot be done to it.
    #[track_caller]
    pub fn does(&mut self, name: &str, on: On, value: Value) -> &mut Self {
        let tree = self.usable();
        let action = find(&tree, name, on)
            .or_say(|| cannot(&tree, name, &format!("answers {on:?}"), all_that_answer(&tree, on)));
        self.act(action, value)
    }

    /// Drops clips on what is called so.
    ///
    /// # Panics
    /// When it takes none.
    #[track_caller]
    pub fn drop_clips(&mut self, name: &str, clips: impl IntoIterator<Item = ClipId>) -> &mut Self {
        let takes = |own: &Node| own.look.takes.as_ref().is_some_and(|own| !own.clips.is_empty());
        let tree = self.usable();
        let target = around(&tree, name, &takes).and_then(|own| own.action(On::Drop));
        let action = target.or_say(|| format!("`{name}` takes no clips"));
        let dropped = view::Drop { clips: clips.into_iter().collect(), ..view::Drop::default() };
        self.act(action, Value::Drop(dropped))
    }

    /// Drags what is called `item`, and what is picked with it, onto, before or after what is
    /// called `name`. As with a hand, a word on a card stands for the card. When the target refuses
    /// it, why comes back; the handler hears of the drop all the same.
    ///
    /// # Panics
    /// When the one cannot be dragged or the other takes nothing there.
    #[track_caller]
    pub fn drag(&mut self, item: &str, spot: Spot, name: &str) -> Result<(), String> {
        let tree = self.usable();
        let carried = carries(&tree, item).and_then(|own| own.look.carries());
        let (item, others) = carried.or_say(|| format!("`{item}` cannot be dragged"));
        let (item, others) = (item.to_owned(), others.into_iter().map(str::to_owned).collect());
        let all = Carried { item, others, spot };
        let target = takes_there(&tree, name, spot);
        let target = target.or_say(|| format!("`{name}` takes nothing there"));
        let action = target.action(On::Drop).expect("what takes something says what happens then");
        let takes = target.look.takes.clone().unwrap_or_default();
        let refused = all.all().find_map(|own| takes.refusal(own, spot)).map(str::to_owned);
        let Carried { item, others, .. } = all;
        let dropped = view::Drop { item: Some(item), others, spot, ..view::Drop::default() };
        self.eyes().held = None;
        self.act(action, Value::Drop(dropped));
        refused.map_or(Ok(()), Err)
    }

    /// Types another name over what is called so.
    #[track_caller]
    pub fn renames(&mut self, name: &str, to: &str) -> &mut Self {
        self.does(name, On::Rename, Value::Text(to.to_owned()))
    }

    /// Switches a row of a picker by what it is called.
    ///
    /// # Panics
    /// When there is none.
    #[track_caller]
    pub fn picks(&mut self, row: &str, is_on: bool) -> &mut Self {
        let row = rows(self.tree()).into_iter().find(|own| own.label == row);
        let key = row.expect("there is no such row to pick").key.clone();
        self.change(On::Pick, Value::Picked { key, is_on })
    }

    /// Changes the number of a picker's row, or the choice in one, by what the row is called.
    ///
    /// # Panics
    /// When there is none.
    #[track_caller]
    pub fn sets(&mut self, row: &str, value: u32) -> &mut Self {
        let row = rows(self.tree()).into_iter().find(|own| own.label == row);
        let key = row.expect("there is no such row to set").key.clone();
        self.change(On::Set, Value::Set { key, value })
    }

    /// Moves or sizes a part of a board, by what it is called, to `at` and `size`.
    ///
    /// # Panics
    /// When there is none.
    #[track_caller]
    pub fn places(&mut self, part: &str, at: [f32; 2], size: [f32; 2]) -> &mut Self {
        let own = parts(self.tree()).into_iter().find(|own| own.label == part);
        let key = own.or_say(|| format!("no part of a board is called `{part}`")).key.clone();
        let action = board(self.tree()).and_then(|own| own.action(On::Change));
        let action = action.expect("the board answers when a part was placed");
        self.act(action, Value::Placed { key, at, size })
    }

    /// The parts of the board.
    pub fn parts(&self) -> Vec<&BoardPart> {
        parts(self.tree())
    }

    /// The rows there are to pick from.
    pub fn rows(&self) -> Vec<&PickRow> {
        rows(self.tree())
    }

    /// Changes the first control of this kind: `change(On::Change, Value::Bool(true))`.
    ///
    /// # Panics
    /// When there is none.
    #[track_caller]
    pub fn change(&mut self, on: On, value: Value) -> &mut Self {
        let action = first(&self.usable(), on);
        let action = action.or_say(|| format!("nothing here answers {on:?}"));
        self.act(action, value)
    }

    /// Changes the control with this tooltip or name, or that of the setting called so:
    /// `.set("Included", false)`, `.set("At least", 15.0)`, and by its words what the user chooses from a list,
    /// `.set("The week starts on", "Sunday")`.
    ///
    /// # Panics
    /// When nothing of that name can be changed, or it has no such choice.
    #[track_caller]
    pub fn set(&mut self, name: &str, value: impl Into<Value>) -> &mut Self {
        let tree = self.usable();
        let own = changes(&tree, name)
            .or_say(|| cannot(&tree, name, "can be changed", all_that_answer(&tree, On::Change)));
        let value = match value.into() {
            Value::Text(words) if !choices(own).is_empty() => choice(own, &words).or_say(|| {
                let all = choices(own).into_iter().map(str::to_owned);
                not_there(&format!("`{name}` has no choice `{words}`"), all)
            }),
            value => value,
        };
        let action = own.action(On::Change).expect("it was found by that");
        self.act(action, value)
    }

    /// Types into the first field.
    ///
    /// # Panics
    /// When there is none.
    #[track_caller]
    pub fn types(&mut self, text: &str) -> &mut Self {
        let is_open = |own: &Node| is_field(own) && own.look.disabled_because.is_none();
        let tree = self.usable();
        let into = into(find_node(&tree, &is_open).expect("there is no field to type into"));
        self.writes(into, text)
    }

    /// Types into a secret's field or one that says what is typed.
    #[track_caller]
    fn writes(&mut self, (secret, action): (Option<String>, Option<u32>), text: &str) -> &mut Self {
        let Some(secret) = secret else {
            let action = action.expect("nothing hears what is typed there: it has no `on_change`");
            return self.act(action, Value::Text(text.to_owned()));
        };
        self.eyes().typed.insert(secret, text.to_owned());
        match action {
            Some(action) => self.act(action, Value::Bool(!text.is_empty())),
            None => self,
        }
    }

    /// Types into the field that is called so: by its name, its hint, the setting it stands in or what
    /// stands in it while it is empty. What is typed into a [`secret_field`](crate::view::secret_field) goes
    /// to no add-on; the button that [`keeps`](crate::view::View::keeps) it does something with it.
    ///
    /// # Panics
    /// When there is none.
    #[track_caller]
    pub fn types_in(&mut self, name: &str, text: &str) -> &mut Self {
        let tree = self.usable();
        let field = field(&tree, name).or_say(|| {
            let mut all = Vec::new();
            each_field(&tree, "", &mut |_, own| all.push(own.to_owned()));
            not_there(&format!("no field is called `{name}`"), all)
        });
        if let Some(because) = &field.look.disabled_because {
            panic!("`{name}` is disabled: {because}");
        }
        let into = into(field);
        self.writes(into, text)
    }

    /// Does what the tree has this number for, as the app does: for a program that shows the view
    /// itself.
    pub fn act(&mut self, action: u32, value: Value) -> &mut Self {
        self.act_on(self.revision(), action, value)
    }

    /// Which of the add-on's answers this is, for [`Self::act_on`].
    pub fn revision(&self) -> u64 {
        self.app.shown.get(&self.view).map_or(0, |(revision, _)| *revision)
    }

    /// The user does something to what the add-on showed as `revision`; it may show something else by
    /// now.
    pub fn act_on(&mut self, revision: u64, action: u32, value: Value) -> &mut Self {
        self.app.tell(ToAddon::Act { view: self.view, revision, action, value });
        self
    }
}

fn find(node: &Node, name: &str, on: On) -> Option<u32> {
    let is_named =
        node.look.hint == name || node.look.name == name || node.words().first() == Some(&name);
    if let (true, Some(action)) = (is_named, node.action(on)) {
        return Some(action);
    }
    let in_menu = (on == On::Click).then(|| {
        entry(&node.look.menu, name).or_else(|| match &node.kind {
            Kind::Menu { entries, .. } => entry(entries, name),
            Kind::Sheet(own) => entry(&own.keys, name),
            _ => None,
        })
    });
    // As in the app the control of a setting is called by the setting's label.
    let is_label = matches!(&node.kind, Kind::Setting { label } if label == name);
    let labelled = (is_label && on != On::Click).then(|| first(node, on)).flatten();
    let in_menu = in_menu.flatten().or(labelled);
    let above = node.look.above.as_deref().map(|own| &own.node);
    let mut inside = node.children.iter().chain(&node.tools).chain(above);
    in_menu.or_else(|| inside.find_map(|child| find(child, name, on)))
}

/// The secret a field is for, and what hears that something is typed into it.
fn into(field: &Node) -> (Option<String>, Option<u32>) {
    let secret =
        if let Kind::Secret { name, .. } = &field.kind { Some(name.clone()) } else { None };
    (secret, field.action(On::Change))
}

/// The control that is called so, itself or by the setting it stands in.
fn changes<'a>(node: &'a Node, name: &str) -> Option<&'a Node> {
    let is_it = |own: &Node| {
        let is_named =
            own.look.hint == name || own.look.name == name || own.words().first() == Some(&name);
        is_named && own.action(On::Change).is_some()
    };
    let in_setting = |own: &'a Node| {
        let is_label = matches!(&own.kind, Kind::Setting { label } if label == name);
        let changes = |own: &Node| own.action(On::Change).is_some();
        is_label.then(|| find_node(own, &changes)).flatten()
    };
    if is_it(node) {
        return Some(node);
    }
    let above = node.look.above.as_deref().map(|own| &own.node);
    let mut inside = node.children.iter().chain(&node.tools).chain(above);
    in_setting(node).or_else(|| inside.find_map(|child| changes(child, name)))
}

/// Every field with what a user can call it: its own names and the setting it stands in.
fn each_field<'a>(node: &'a Node, setting: &'a str, look: &mut dyn FnMut(&'a Node, &'a str)) {
    let setting = if let Kind::Setting { label } = &node.kind { label } else { setting };
    if is_field(node) {
        let empty = match &node.kind {
            Kind::Field { placeholder, .. }
            | Kind::Finder { placeholder, .. }
            | Kind::Secret { placeholder, .. } => placeholder,
            _ => "",
        };
        let names = [node.look.name.as_str(), setting, &node.look.hint, empty];
        names.into_iter().filter(|own| !own.is_empty()).for_each(|own| look(node, own));
    }
    let above = node.look.above.as_deref().map(|own| &own.node);
    let inside = node.children.iter().chain(&node.tools).chain(above);
    inside.for_each(|child| each_field(child, setting, look));
}

/// The field that is called so.
fn field<'a>(tree: &'a Node, name: &str) -> Option<&'a Node> {
    let mut found = None;
    each_field(tree, "", &mut |node, own| {
        if own == name {
            found.get_or_insert(node);
        }
    });
    found
}

/// The first node, from the top, that has this name itself and not by something in it.
fn named<'a>(node: &'a Node, name: &str) -> Option<&'a Node> {
    find_node(node, &|own| is_called(own, name))
}

/// What is dragged with what is called so.
#[doc(hidden)]
pub fn carries<'a>(tree: &'a Node, name: &str) -> Option<&'a Node> {
    around(tree, name, &|own| own.look.carries().is_some())
}

/// What takes something else there with what is called so.
#[doc(hidden)]
pub fn takes_there<'a>(tree: &'a Node, name: &str, spot: Spot) -> Option<&'a Node> {
    let says = |own: &Takes| !if spot == Spot::On { &own.items } else { &own.beside }.is_empty();
    around(tree, name, &|own| own.look.takes.as_ref().is_some_and(says))
}

/// Whether something is typed into it.
pub(super) const fn is_field(own: &Node) -> bool {
    matches!(own.kind, Kind::Field { .. } | Kind::Finder { .. } | Kind::Secret { .. })
}

/// The innermost one for which this is so, of what is called `name` and all it lies in.
fn around<'a>(node: &'a Node, name: &str, is_it: &impl Fn(&Node) -> bool) -> Option<&'a Node> {
    let above = node.look.above.as_deref().map(|own| &own.node);
    let mut inside = node.children.iter().chain(&node.tools).chain(above);
    let within = inside.find(|own| named(own, name).is_some() && !is_called(node, name));
    let deeper = within.and_then(|own| around(own, name, is_it));
    let is_on_the_way = within.is_some() || is_called(node, name);
    deeper.or_else(|| (is_on_the_way && is_it(node)).then_some(node))
}

/// Whether it has this name itself and not by something in it.
fn is_called(own: &Node, name: &str) -> bool {
    own_name(own) == name || own.look.hint == name || own.look.name == name
}

/// The first node, from the top, for which this is so.
pub(super) fn find_node<'a>(node: &'a Node, is_it: &impl Fn(&Node) -> bool) -> Option<&'a Node> {
    if is_it(node) {
        return Some(node);
    }
    let above = node.look.above.as_deref().map(|own| &own.node);
    let mut inside = node.children.iter().chain(&node.tools).chain(above);
    inside.find_map(|child| find_node(child, is_it))
}

/// What a node is called by its own words.
pub(super) fn own_name(node: &Node) -> &str {
    match &node.kind {
        Kind::Item { label, .. }
        | Kind::Setting { label }
        | Kind::Button { label, .. }
        | Kind::Link { label }
        | Kind::Toggle { label, .. }
        | Kind::Check { label, .. }
        | Kind::Tick { label, .. }
        | Kind::Opener { label, .. }
        | Kind::Menu { label, .. } => label,
        Kind::Text { text, .. } | Kind::Chip { text, .. } => text,
        Kind::Section { title } | Kind::Empty { title, .. } => title,
        Kind::Shelf { one, .. } => one,
        _ => "",
    }
}

fn parts(node: &Node) -> Vec<&BoardPart> {
    match &node.kind {
        Kind::Board { parts, .. } => parts.iter().collect(),
        _ => node.children.iter().flat_map(parts).collect(),
    }
}

/// The first board: other things that change may stand above it.
fn board(node: &Node) -> Option<&Node> {
    let is_it = matches!(node.kind, Kind::Board { .. });
    if is_it { Some(node) } else { node.children.iter().find_map(board) }
}

fn rows(node: &Node) -> Vec<&PickRow> {
    let own = match &node.kind {
        Kind::Picker { rows, .. } => rows.as_slice(),
        _ => &[],
    };
    own.iter().chain(node.children.iter().flat_map(rows)).collect()
}

/// What the add-on hears of the entry that is called so, where nothing happens in the app before: that
/// is a hand's ([`Shown::by_hand`]).
pub(super) fn entry(entries: &[MenuEntry], name: &str) -> Option<u32> {
    let of = |own: &MenuEntry| {
        let is_it = own.label == name || own.alone == name;
        if is_it { own.action.filter(|_| own.does.is_empty()) } else { entry(&own.entries, name) }
    };
    entries.iter().find_map(of)
}

pub(super) fn first(node: &Node, on: On) -> Option<u32> {
    node.action(on).or_else(|| node.children.iter().find_map(|child| first(child, on)))
}
