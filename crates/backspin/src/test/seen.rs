//! What a user sees of a view and does to it with a hand: the app's side of looks, for a test.
//!
//! It knows what the pointer is over, how much room the view has and the values that live in the
//! app, and asks the same rules the app draws by ([`Look::now`]). It measures nothing: a width is
//! the view's, or what a view around it says of itself.
//!
//! [`Look::now`]: backspin_contract::view::Look::now

use std::borrow::Cow;

use backspin_contract::clip::Span;
use backspin_contract::drawing::{Part, Shape};
use backspin_contract::op::SheetKind;
use backspin_contract::place::{Content, Contribution};
use backspin_contract::view::{
    Around, Behaviour, Button, Cond, Effect, Gesture, Hand, HandAt, Heard, Keys, Kind, Live,
    LiveValue, Lives, Look, MenuEntry, Need, Node, On, Point, Range, Reaction, Run, Says, Spot,
    State, Takes, Value, answering,
};

use super::shown::{carries, takes_there};
use super::{InHand, OnIt, Shot, Shown};
use crate::Addon;
use crate::view::Trigger;

/// What a test has the user do with a view, besides the clicks.
#[derive(Default)]
pub(super) struct Eyes {
    lives: Lives,
    /// In seconds since the test began.
    now: f64,
    /// The name of what the pointer is over, and of what has the keyboard.
    pub(super) hovered: Option<OnIt>,
    focused: Option<String>,
    /// Where the test says so; [`SIZE`] otherwise.
    size: Option<[f32; 2]>,
    /// What the hand holds and has not let go, and the keys of all that goes with it.
    pub held: Option<(InHand, Vec<String>)>,
    /// What the hand does in a picture alone, and how long that lasts when it is a film.
    hand: Option<(String, Gesture)>,
    film: Option<Span>,
    is_still: bool,
}

/// A page of the window the app opens with.
const SIZE: [f32; 2] = [1100.0, 760.0];

/// In seconds; no clock comes around to the same place in it.
const MOMENT: f64 = 1e-4;

impl Eyes {
    /// The add-on showed the view anew. Nothing is on its way in a test: what eases is there.
    pub fn look_at(&mut self, lives: &[Live]) {
        self.lives.follow(lives, self.now);
    }

    pub(super) fn does(&mut self, effects: &[Effect]) -> Vec<Heard> {
        self.does_by(effects, true)
    }

    /// The same for a hand that presses something, or does not.
    pub(super) fn does_by(&mut self, effects: &[Effect], is_press: bool) -> Vec<Heard> {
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
    fn player(&self) -> (String, f64) {
        let key = self.lives.players().next().map(|(key, _)| key.to_owned());
        let key = key.unwrap_or_else(|| panic!("the view has no player"));
        let time = self.lives.number(&key, self.now).unwrap_or_default();
        (key, time)
    }

    fn turned(&mut self, key: &str, to: [f64; 2]) -> Option<Heard> {
        self.lives.turned(key, to, self.now)
    }

    /// The pointer is on the view or the area that says `.group(name)`, at these shares of it.
    pub(super) fn points(&mut self, group: &str, at: [f32; 2]) {
        self.lives.point(group, at);
    }

    fn size(&self) -> [f32; 2] {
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

/// What a look belongs to.
#[derive(Clone, Copy)]
pub(super) enum What<'a> {
    Node(&'a Node),
    /// An area of a drawing.
    Part(&'a Part),
}

impl<'a> What<'a> {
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

/// Whether a test means `node` by `name`.
#[doc(hidden)]
pub fn is_called(node: &Node, name: &str) -> bool {
    super::shown::own_name(node) == name || node.look.hint == name || node.look.name == name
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
        let (hovered, focused) = (self.eyes.hovered.as_ref(), self.eyes.focused.as_ref());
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

pub(super) fn words<'a>(tree: &'a Node, eyes: &Eyes) -> Vec<Cow<'a, str>> {
    let mut words = Vec::new();
    let root = Stand { what: What::Node(tree), around: None, eyes, width: eyes.size()[0] };
    walk(&root, tree, &mut |own, node| {
        if let Kind::Text { text, runs, .. } = &node.kind {
            words.push(Cow::Borrowed(text.as_str()));
            words.extend(runs.iter().map(|run| said(own, run)));
        } else {
            let mut its_own = Vec::new();
            node.own_words(&mut its_own);
            words.extend(its_own.into_iter().map(Cow::Borrowed));
        }
    });
    words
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

impl<T: Addon> Shown<'_, T> {
    pub(super) fn eyes(&mut self) -> &mut Eyes {
        self.app.eyes.entry(self.view).or_default()
    }

    /// The keyboard is on what is called so.
    pub fn focuses(&mut self, name: &str) -> &mut Self {
        self.eyes().focused = Some(name.to_owned());
        self
    }

    /// The view has so much room, in points. It is 1100 by 760 in a new test.
    pub fn sized(&mut self, width: f32, height: f32) -> &mut Self {
        self.eyes().size = Some([width, height]);
        self
    }

    /// The hand holds what is called `item`, and what is picked with it, over what is called `name`,
    /// and has not let go: the looks of a drag, and in a picture what is in the hand and the place
    /// that opens. [`Shown::drag`] is the whole of it.
    ///
    /// # Panics
    /// When the one cannot be dragged or the other takes nothing there.
    pub fn drags_over(&mut self, item: &str, spot: Spot, name: &str) -> &mut Self {
        let own = carries(self.tree(), item).and_then(|own| own.look.carries());
        let (first, others) = own.unwrap_or_else(|| panic!("`{item}` cannot be dragged"));
        let keys = std::iter::once(first).chain(others).map(str::to_owned).collect();
        assert!(takes_there(self.tree(), name, spot).is_some(), "`{name}` takes nothing there");
        self.eyes().held = Some((InHand { item: item.into(), spot, over: name.into() }, keys));
        self
    }

    /// The user asked Windows for less motion.
    pub fn less_motion(&mut self) -> &mut Self {
        self.eyes().is_still = true;
        self
    }

    /// In a picture ([`Shown::shot`]) the hand does this too: what the app opens by itself is open
    /// there, `page.in_picture("Quality", Click).shot("qualities")`. The add-on hears nothing of it.
    pub fn in_picture(&mut self, name: &str, trigger: impl Trigger) -> &mut Self {
        self.eyes().hand = Some((name.to_owned(), trigger.into_gesture().0));
        self
    }

    /// Its picture is a film this long, in which everything moves as it does in the app. What the
    /// hand does [`in_picture`](Shown::in_picture) it does a moment after the start.
    pub fn films(&mut self, length: Span) -> &mut Self {
        self.eyes().film = Some(length);
        self
    }

    /// So much time goes by for what moves in the view, `page.passes(secs(2))`: a clock runs, and
    /// the add-on hears of its end. The test itself waits for nothing.
    pub fn passes(&mut self, time: Span) -> &mut Self {
        let eyes = self.eyes();
        eyes.lives.stands_still(eyes.is_still);
        eyes.now += time.secs();
        let heard = eyes.lives.tick(eyes.now).heard;
        self.hears(heard);
        self
    }

    /// The user goes to this time in the view's player, the first where there are several:
    /// `page.player_at(secs(12)).click("Set start")`.
    ///
    /// # Panics
    /// When there is none.
    pub fn player_at(&mut self, time: Span) -> &mut Self {
        let (key, _) = self.eyes().player();
        self.steers(&Effect::Set(key, time.secs()))
    }

    /// The user plays it for so long and pauses it. The test itself waits for nothing. To see how
    /// the view looks meanwhile, click your button that plays it and let time go by
    /// ([`passes`](Shown::passes)).
    ///
    /// # Panics
    /// When there is none.
    pub fn plays(&mut self, time: Span) -> &mut Self {
        let (key, _) = self.eyes().player();
        self.steers(&Effect::Play(key.clone(), true)).passes(time).steers(&Effect::Play(key, false))
    }

    /// Where it is.
    ///
    /// # Panics
    /// When there is none.
    pub fn player_time(&mut self) -> Span {
        let (_, time) = self.eyes().player();
        #[expect(clippy::cast_possible_truncation, reason = "a clip is far shorter than that")]
        let millis = (time * 1000.0).round() as i64;
        Span(millis)
    }

    fn steers(&mut self, to: &Effect) -> &mut Self {
        let heard = self.eyes().does(std::slice::from_ref(to));
        self.hears(heard);
        self
    }

    pub(super) fn hears(&mut self, heard: Vec<Heard>) {
        for (action, value) in heard {
            self.act(action, value);
        }
    }

    /// Does something with a hand to what is called so: `by_hand("Ace", Click.ctrl())`. What is
    /// drawn in a drawing is called by its name or its key. After [`Shown::hovers_at`] the hand is
    /// there.
    ///
    /// # Panics
    /// When nothing of that name answers it.
    pub fn by_hand(&mut self, name: &str, trigger: impl Trigger) -> &mut Self {
        let hovered = self.eyes().hovered.as_ref().filter(|own| own.name == name);
        let part = hovered.and_then(|own| own.at).unwrap_or_default();
        self.by_hand_at(name, trigger, HandAt { part, ..HandAt::default() })
    }

    /// [`Shown::by_hand`] with what the handler gets: where, how far, which part of a drag.
    ///
    /// # Panics
    /// When nothing of that name answers it.
    pub fn by_hand_at(&mut self, name: &str, trigger: impl Trigger, mut at: HandAt) -> &mut Self {
        let (what, held) = trigger.into_gesture();
        let [ctrl, shift, alt] = [held.ctrl, held.shift, held.alt].map(|own| own == Need::Yes);
        at.keys = Keys { ctrl, shift, alt };
        let Found::Answers((action, does)) = meets(self.tree(), name, (&what, at.keys)) else {
            panic!("nothing called `{name}` answers {what:?}")
        };
        let eyes = self.eyes();
        let said = eyes.lives.says(&does, eyes.now);
        let heard = eyes.does_by(&does, what.is_press());
        self.hears(heard);
        let value = if what == Gesture::Hover { Value::Bool(true) } else { Value::Hand(at) };
        let value = said.unwrap_or(value);
        match action {
            Some(action) => self.act(action, value),
            None => self,
        }
    }

    /// Moves what is called so to a place: a `point(..)`.
    ///
    /// # Panics
    /// When there is none of that name.
    pub fn points(&mut self, name: &str, to: [f64; 2]) -> &mut Self {
        let found = super::shown::find_node(self.tree(), &|own| {
            is_called(own, name) && matches!(own.look.does.as_deref(), Some(Behaviour::Point(_)))
        });
        let node = found.unwrap_or_else(|| panic!("nothing called `{name}` can be moved"));
        let Some(Behaviour::Point(own)) = node.look.does.as_deref() else { return self };
        let (live, action) = (own.live.clone(), node.action(On::Change));
        let heard = self.eyes().turned(&live, to);
        self.hears(heard.into_iter().collect());
        match action {
            Some(action) => self.act(action, Value::Point(to)),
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
        let heard = self.eyes().does(&[Effect::Set(live, to)]);
        self.hears(heard);
        match action {
            Some(action) => self.act(action, Value::Number(to)),
            None => self,
        }
    }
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
        eyes.look_at(&tree.look.lives);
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
