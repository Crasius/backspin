//! What a user sees of a view and does to it with a hand: the app's side of looks, for a test.
//!
//! It knows what the pointer is over, how much room the view has and the values that live in the
//! app, and asks the same rules the app draws by ([`Look::now`]). It measures nothing: a width is
//! the view's, or what a view around it says of itself.
//!
//! [`Look::now`]: backspin_contract::view::Look::now

mod eyes;
pub(in crate::test) mod hands;
pub(in crate::test) mod names;
pub(in crate::test) mod usable;

use std::borrow::Cow;

use backspin_contract::drawing::{Part, Shape};
use backspin_contract::view::{
    Around, Arrange, Behaviour, Button, Cond, Effect, Gesture, Guest, Hand, Keys, Kind, Look,
    MenuEntry, Node, On, Point, Range, Reaction, Run, Says, Spot, State, Takes, answering,
};

use super::InHand;
use super::shown::{own_name, takes_there};
pub(in crate::test) use eyes::Eyes;

/// What a look belongs to.
#[derive(Clone, Copy)]
pub(in crate::test) enum What<'a> {
    Node(&'a Node),
    /// An area of a drawing.
    Part(&'a Part),
}

impl<'a> What<'a> {
    #[track_caller]
    pub fn look(self) -> &'a Look {
        match self {
            Self::Node(own) => &own.look,
            Self::Part(own) => &own.look,
        }
    }

    fn is_by_itself(self, state: State) -> Option<bool> {
        match self {
            Self::Node(own) => own.is_by_itself(state),
            Self::Part(own) => own.is_by_itself(state),
        }
    }

    pub fn is_called(self, name: &str) -> bool {
        match self {
            Self::Node(own) => is_called(own, name),
            Self::Part(own) => own.key == name || own.look.said() == name,
        }
    }

    /// Hands all that lies in it to `look`, down to where that is `true`; returns whether it was.
    pub fn any(self, look: &mut impl FnMut(Self) -> bool) -> bool {
        match self {
            Self::Node(own) => {
                let above = own.look.above.as_deref().map(|own| &own.node);
                let mut nodes = own.children.iter().chain(&own.tools).chain(above);
                let shapes = if let Kind::Drawing(own) = &own.kind { &own.shapes[..] } else { &[] };
                any_part(shapes, look) || nodes.any(|own| look(Self::Node(own)))
            }
            Self::Part(own) => any_part(&own.shapes, look),
        }
    }

    /// Whether it is called so, or something in it.
    fn holds(self, name: &str) -> bool {
        self.is_called(name) || self.any(&mut |own| own.holds(name))
    }
}

fn any_part<'a>(all: &'a [Shape], look: &mut impl FnMut(What<'a>) -> bool) -> bool {
    all.iter().any(|own| match own {
        Shape::Cut { shapes, .. } => any_part(shapes, look),
        Shape::Part(own) => look(What::Part(own)),
        _ => false,
    })
}

/// Something that has a look, where it stands.
struct Stand<'a> {
    what: What<'a>,
    around: Option<&'a Self>,
    eyes: &'a Eyes,
    width: f32,
}

/// What a test calls it, if it can.
fn called(node: &Node) -> &str {
    let own = [node.look.name.as_str(), own_name(node), &node.look.hint];
    own.into_iter().find(|own| !own.is_empty()).unwrap_or_default()
}

/// Whether a test means `node` by `name`.
#[doc(hidden)]
pub fn is_called(node: &Node, name: &str) -> bool {
    own_name(node) == name || node.look.hint == name || node.look.name == name
}

impl Stand<'_> {
    /// What it is for what the hand holds.
    fn is_for_the_hand(&self, state: State) -> bool {
        let Some((InHand { spot, over, .. }, keys)) = &self.eyes.held else { return false };
        let What::Node(node) = self.what else { return false };
        let look = &node.look;
        let refuses = |spot: Spot| {
            let takes = look.takes.as_ref();
            keys.iter().any(|own| takes.is_some_and(|takes| takes.refusal(own, spot).is_some()))
        };
        let is_over = || {
            let target = takes_there(node, over, *spot);
            target.is_some_and(|own| std::ptr::eq(own, node))
        };
        match state {
            State::Dragged => look.drags.as_ref().is_some_and(|own| keys.contains(own)),
            State::CanDrop => {
                let takes = |own: &&Takes| !own.items.is_empty() || !own.beside.is_empty();
                look.takes.as_ref().is_some_and(|own| takes(&own)) && !refuses(Spot::On)
            }
            State::DropOver => is_over() && !refuses(*spot),
            State::DropRefused => is_over() && refuses(*spot),
            _ => false,
        }
    }

    /// Whether `cond` holds for one that says `.group(name)`, of this one and all in it; `None`
    /// when none does.
    fn any_of(&self, name: &str, cond: &Cond) -> Option<bool> {
        let mut found = (self.what.look().group == name).then(|| cond.holds(self) == Some(true));
        self.what.any(&mut |what| {
            let own = Stand { what, around: Some(self), eyes: self.eyes, width: self.width };
            found = own.any_of(name, cond).map_or(found, |own| Some(own || found == Some(true)));
            false
        });
        found
    }
}

impl Around for Stand<'_> {
    fn is(&self, state: State) -> bool {
        if let Some(is_so) = self.what.is_by_itself(state) {
            return is_so;
        }
        let (hovered, focused) = (self.eyes.hovered.as_ref(), self.eyes.keyboard());
        match state {
            State::Hover => {
                self.what.look().disabled_because.is_none()
                    && hovered.is_some_and(|own| self.what.holds(&own.name))
            }
            State::Focus | State::FocusSeen => {
                focused.is_some_and(|name| self.what.is_called(name))
            }
            State::FocusWithin => focused.is_some_and(|name| self.what.holds(name)),
            State::Dark => true,
            State::LessMotion => self.eyes.is_still,
            _ => self.is_for_the_hand(state),
        }
    }

    #[expect(clippy::cast_possible_truncation, reason = "a look is drawn with these")]
    fn live(&self, key: &str) -> Option<[f32; 2]> {
        if !key.is_empty() {
            return self.eyes.lives.get(key, self.eyes.now);
        }
        match self.what.look().does.as_deref() {
            Some(Behaviour::Range(own)) if own.live.is_empty() => Some([own.at as f32, 0.0]),
            Some(Behaviour::Point(own)) if own.live.is_empty() => {
                Some(own.at.map(|own| own as f32))
            }
            Some(Behaviour::Range(Range { live, .. }) | Behaviour::Point(Point { live, .. })) => {
                self.live(live)
            }
            _ => self.around?.live(key),
        }
    }

    fn room(&self) -> [f32; 2] {
        [self.width, self.eyes.size()[1]]
    }

    fn within(&self, name: &str, cond: &Cond) -> Option<bool> {
        let around = self.around?;
        let is_it = around.what.look().group == name;
        if is_it { cond.holds(around) } else { around.within(name, cond) }
    }

    fn anywhere(&self, name: &str, cond: &Cond) -> Option<bool> {
        let mut root = self;
        while let Some(around) = root.around {
            root = around;
        }
        root.any_of(name, cond)
    }
}

/// Hands every node that is seen to `look`, from the top.
fn walk<'a>(own: &Stand<'_>, node: &'a Node, look: &mut impl FnMut(&Stand<'_>, &'a Node)) {
    let (paint, room) = node.look.now(own, true);
    let is_hidden = paint.is_hidden == Some(true)
        && !(node.look.can_be_revealed() && own.is(State::FocusWithin));
    if room.is_gone == Some(true) || is_hidden {
        return;
    }
    look(own, node);
    let given = room.width.filter(|own| !own.is_share).map(|own| own.to.at);
    let width = given.or(node.look.width).unwrap_or(own.width);
    let above = node.look.above.as_deref().filter(|above| {
        let is_open = own.live(&above.flag).is_some_and(|[now, _]| now > 0.0);
        if above.flag.is_empty() { own.is(State::Hover) || own.is(State::Focus) } else { is_open }
    });
    // The tools of a line show under the pointer.
    let tools = if own.is(State::Hover) { node.tools.as_slice() } else { &[] };
    let inside = node.children.iter().chain(tools).chain(above.map(|own| &own.node));
    for child in inside {
        let what = What::Node(child);
        walk(&Stand { what, around: Some(own), eyes: own.eyes, width }, child, look);
    }
}

/// The others in the region of this name.
type GuestsOf<'a> = &'a dyn Fn(&str) -> Vec<Guest>;

/// What the user reads of `tree`, where `guests` are the others in a region.
pub(in crate::test) fn words<'a>(
    (tree, guests): (&'a Node, GuestsOf<'_>),
    eyes: &Eyes,
) -> Vec<Cow<'a, str>> {
    let mut words = Vec::new();
    let root = Stand { what: What::Node(tree), around: None, eyes, width: eyes.size()[0] };
    walk(&root, tree, &mut |own, node| {
        if let Kind::Text { text, runs, .. } = &node.kind {
            words.push(Cow::Borrowed(text.as_str()));
            words.extend(runs.iter().map(|run| said(own, run)));
            return;
        }
        let mut its_own = Vec::new();
        node.own_words(&mut its_own);
        if let Kind::Drawing(own) = &node.kind {
            drawn_words(&own.shapes, &mut its_own);
        }
        words.extend(its_own.into_iter().map(Cow::Borrowed));
        if let Kind::Region { name, .. } = &node.kind
            && node.children.iter().any(says_titles)
        {
            // The app says who is there: on a tab, on the line it folds behind, over it.
            let all = guests(name);
            let has_tabs = node.children.iter().any(|own| {
                matches!(&own.kind, Kind::Arranged(own) if own.how == Arrange::Tabs && !own.is_titled)
            });
            // One alone needs no tab.
            let all = if has_tabs && all.len() < 2 { Vec::new() } else { all };
            words.extend(
                all.into_iter().map(|own| {
                    Cow::Owned(if own.title.is_empty() { own.addon } else { own.title })
                }),
            );
        }
    });
    words
}

/// Whether the app itself says the titles of the others this arranges.
fn says_titles(own: &Node) -> bool {
    let Kind::Arranged(own) = &own.kind else { return false };
    own.is_titled || matches!(own.how, Arrange::Tabs | Arrange::Fold)
}

/// The words that are drawn, beside the names of the areas.
fn drawn_words<'a>(all: &'a [Shape], words: &mut Vec<&'a str>) {
    for own in all {
        match own {
            Shape::Text { text, .. } | Shape::Word { text, .. } => words.push(text),
            Shape::Cut { shapes, .. } => drawn_words(shapes, words),
            Shape::Part(own) => drawn_words(&own.shapes, words),
            _ => {}
        }
    }
}

/// The words of a piece, with the number it says as it is now.
fn said<'a>(own: &Stand<'_>, run: &'a Run) -> Cow<'a, str> {
    let Some(Says { number, form }) = &run.says else { return Cow::Borrowed(&run.text) };
    let write = |number, digits: u8| crate::words::decimal(number, digits.into());
    Cow::Owned(run.text.replacen("{}", &form.of(number.now(own), crate::words::point(), write), 1))
}

/// What a hand meets: a node or a part of a drawing.
struct Met<'a> {
    look: &'a Look,
    on: &'a [Reaction],
}

/// What happens then: the number of the action, and what it does in the app.
type Answer = (Option<u32>, Vec<Effect>);

/// What came of a hand on something that is called by a name.
enum Found {
    Nothing,
    /// It is there, and neither it nor what it lies in answers so far.
    Silent,
    Answers(Answer),
}

impl Found {
    /// What does not answer goes on to what it lies in, whose answer is `own`.
    fn or_around(self, own: impl FnOnce() -> Option<Answer>) -> Self {
        if let Self::Silent = self { own().map_or(Self::Silent, Self::Answers) } else { self }
    }

    /// The first of `all` that answers.
    fn first(all: impl Iterator<Item = Self>) -> Self {
        let mut found = Self::Nothing;
        for own in all {
            match own {
                Self::Answers(_) => return own,
                Self::Silent => found = own,
                Self::Nothing => {}
            }
        }
        found
    }
}

/// Whether it answers this hand itself.
pub(in crate::test) fn hears(own: What<'_>, hand: (&Gesture, Keys)) -> bool {
    let on = if let What::Node(own) = own { own.on.as_slice() } else { &[] };
    let on = if let What::Part(own) = own { own.on.as_slice() } else { on };
    answer(&Met { look: own.look(), on }, hand).is_some()
}

/// What is called so and answers this hand, from the top; as in the app what it does not answer goes
/// to what it lies in.
fn meets(node: &Node, name: &str, hand: (&Gesture, Keys)) -> Found {
    let own = || answer(&Met { look: &node.look, on: &node.on }, hand);
    let is_it = is_called(node, name) || node.words().first() == Some(&name);
    if is_it && let Some(own) = own() {
        return Found::Answers(own);
    }
    let of_kind = match &node.kind {
        Kind::Menu { entries, .. } => entries.as_slice(),
        Kind::Sheet(own) => own.keys.as_slice(),
        _ => &[],
    };
    let drawn = match &node.kind {
        Kind::Drawing(drawn) => part(&drawn.shapes, name, hand),
        Kind::Text { runs, .. } => {
            let link = runs.iter().find(|own| own.text == name && own.is_link());
            link.map_or(Found::Nothing, |own| Found::Answers((own.action, own.does.clone())))
        }
        _ => Found::Nothing,
    };
    let in_menu = entry(node.look.menu.iter().chain(of_kind), name);
    let in_menu = in_menu.map_or(Found::Nothing, Found::Answers);
    let above = node.look.above.as_deref().map(|own| &own.node);
    let children = node.children.iter().chain(&node.tools).chain(above);
    let children = children.map(|child| meets(child, name, hand));
    let itself = if is_it { Found::Silent } else { Found::Nothing };
    Found::first([itself, drawn, in_menu].into_iter().chain(children)).or_around(own)
}

/// The entry of a menu that is called so.
fn entry<'a>(mut all: impl Iterator<Item = &'a MenuEntry>, name: &str) -> Option<Answer> {
    all.find_map(|own| {
        let is_it = (own.label == name || own.alone == name)
            && (own.action.is_some() || !own.does.is_empty());
        if is_it { Some((own.action, own.does.clone())) } else { entry(own.entries.iter(), name) }
    })
}

fn part(all: &[Shape], name: &str, hand: (&Gesture, Keys)) -> Found {
    Found::first(all.iter().map(|shape| match shape {
        Shape::Cut { shapes, .. } => part(shapes, name, hand),
        Shape::Part(own) => {
            let is_it = What::Part(own).is_called(name);
            let itself = if is_it { Found::Silent } else { Found::Nothing };
            let inside = part(&own.shapes, name, hand);
            Found::first([inside, itself].into_iter())
                .or_around(|| answer(&Met { look: &own.look, on: &own.on }, hand))
        }
        _ => Found::Nothing,
    }))
}

fn answer(met: &Met<'_>, (what, keys): (&Gesture, Keys)) -> Option<Answer> {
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
