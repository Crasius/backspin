//! What the user does to a view with the pointer, a key, or by waiting.

use backspin_contract::clip::Span;
use backspin_contract::place::Place;
use backspin_contract::view::{
    Behaviour, Button, Effect, Gesture, HandAt, Heard, Keys, Kind, MenuEntry, Need, Node, On, Spot,
    Value,
};

use super::eyes::Eyes;
use super::names::{OrSay, all_for, all_that_do, can};
use super::usable::cannot;
use super::{Answer, Found, Met, What, answer, hears, is_called, meets};
use crate::Addon;
use crate::test::shown::{carries, find_node, is_field, takes_there};
use crate::test::{InHand, Shown};
use crate::view::Trigger;

const CLICK: Gesture = Gesture::Click(Button::Left);

/// Whether a click on what is called so does something.
pub(in crate::test) fn can_be_clicked(tree: &Node, name: &str) -> bool {
    matches!(meets(tree, name, (&CLICK, Keys::default())), Found::Answers(_))
}

/// What a key does in a test.
enum Pressed {
    /// It presses what has the keyboard.
    Click,
    Entry(Answer),
}

/// The first of `own` and all in it that is called so.
fn named<'a>(own: What<'a>, name: &str) -> Option<What<'a>> {
    if own.is_called(name) {
        return Some(own);
    }
    let mut found = None;
    own.any(&mut |inside| {
        found = named(inside, name);
        found.is_some()
    });
    found
}

/// The entry that has this key.
fn entry_of(all: &[MenuEntry], key: &str, held: Keys) -> Option<Answer> {
    let asked = [(held.ctrl, "Ctrl+"), (held.alt, "Alt+"), (held.shift, "Shift+")];
    let asked = asked.into_iter().filter(|own| own.0).map(|own| own.1).chain([key]);
    let asked = asked.collect::<String>();
    let whole = |own: &str| {
        let (held, key) = own.rsplit_once('+').map_or(("", own), |(held, key)| (held, key));
        let key = match key.trim() {
            "Del" => "Delete",
            "Esc" => "Escape",
            "Return" => "Enter",
            "Ins" => "Insert",
            key => key,
        };
        let own = if held.is_empty() { key.to_owned() } else { format!("{held}+{key}") };
        backspin_contract::keys::normal(&own)
    };
    all.iter().find_map(|own| {
        let is_it = own.disabled_because.is_none() && whole(&own.key).as_deref() == Some(&asked);
        let inside = || entry_of(&own.entries, key, held);
        if is_it { Some((own.action, own.does.clone())) } else { inside() }
    })
}

/// Whether a field takes this key itself while the user types in it.
fn is_typed(key: &str, held: Keys) -> bool {
    const EDITS: [&str; 11] =
        ["A", "C", "V", "X", "Y", "Z", "Home", "End", "ArrowLeft", "ArrowRight", "Backspace"];
    let is_named = key.len() > 1 && key.starts_with('F') && key[1..].parse::<u8>().is_ok();
    !is_named && (!(held.ctrl || held.alt) || EDITS.contains(&key) || key == "Delete")
}

impl<T: Addon> Shown<'_, T> {
    pub(in crate::test) fn eyes(&mut self) -> &mut Eyes {
        self.app.eyes.entry(self.view).or_default()
    }

    /// The keyboard goes to what is called so. Until then a field that is
    /// [`focused`](crate::view::View::focused) has it as it appears, and nothing without one.
    ///
    /// # Panics
    /// When nothing is called so, or it is disabled.
    #[track_caller]
    pub fn focuses(&mut self, name: &str) -> &mut Self {
        let tree = self.usable();
        let own = named(What::Node(&tree), name);
        let is_there = own.is_some_and(|own| own.look().disabled_because.is_none());
        is_there.then_some(()).or_say(|| {
            let all = all_for(&tree, (&CLICK, Keys::default()));
            cannot(&tree, name, "is there for the keyboard", all)
        });
        let eyes = self.eyes();
        (eyes.focused, eyes.types_in) = (Some(name.to_owned()), None);
        self
    }

    /// The user presses a key, `page.presses(Key::N)`. As in the app what has the keyboard hears it, then what
    /// that lies in; while nothing has it, the outermost view of a page or of a page of settings does, and the
    /// [`keys`](crate::sheet::Sheet::keys) of a sheet. What is typed into a field is heard by nobody else.
    ///
    /// # Panics
    /// When nothing hears it.
    #[track_caller]
    pub fn presses(&mut self, key: impl Trigger) -> &mut Self {
        let (what, held) = key.into_gesture();
        let Gesture::Key(key) = &what else {
            panic!(
                "`presses` takes a key, `page.presses(Key::N)`; what the pointer does is `by_hand`"
            )
        };
        let [ctrl, shift, alt] = [held.ctrl, held.shift, held.alt].map(|own| own == Need::Yes);
        let keys = Keys { ctrl, shift, alt };
        let has_it = self.eyes().keyboard().map(str::to_owned);
        let is_unnamed = has_it.is_none() && self.eyes().types_in.is_some();
        let is_page = matches!(self.stands_as().0.place, Place::Page | Place::Settings);
        let tree = &self.usable();
        let node = has_it.as_deref().and_then(|name| named(What::Node(tree), name));
        let is_typing = is_unnamed || matches!(node, Some(What::Node(own)) if is_field(own));
        if is_typing && is_typed(key, keys) {
            return self;
        }
        let hand = (&what, keys);
        let own = match node {
            Some(own) if hears(own, hand) => None,
            Some(What::Node(own)) => entry_of(&own.look.menu, key, keys).map(Pressed::Entry),
            _ => None,
        };
        let is_click = node.is_some_and(|own| {
            let click = (&CLICK, Keys::default());
            let is_pressed = hears(own, click) || !own.look().keeps.is_empty();
            matches!(key.as_str(), "Enter" | "Space") && !hears(own, hand) && is_pressed
        });
        let own = own.or_else(|| {
            if is_click {
                return Some(Pressed::Click);
            }
            let around = has_it.as_deref().map(|name| meets(tree, name, hand));
            if let Some(Found::Answers(own)) = around {
                return Some(Pressed::Entry(own));
            }
            if is_page && hears(What::Node(tree), hand) {
                return answer(&Met { look: &tree.look, on: &tree.on }, hand).map(Pressed::Entry);
            }
            let Kind::Sheet(own) = &tree.kind else { return None };
            entry_of(&own.keys, key, keys).map(Pressed::Entry)
        });
        let own = own.or_say(|| match &has_it {
            Some(name) => format!("nothing hears the key {key}: `{name}` has the keyboard"),
            None if is_page => format!(
                "nothing hears the key {key}: nothing has the keyboard, and the outermost view does not hear \
                 it. `.focuses(\"..\")` gives the keyboard to something"
            ),
            None => format!(
                "nothing hears the key {key}: nothing has the keyboard, and only a page hears keys then. \
                 `.focuses(\"..\")` gives the keyboard to something"
            ),
        });
        match own {
            Pressed::Click => self.click(&has_it.unwrap_or_default()),
            Pressed::Entry((action, does)) => {
                let eyes = self.eyes();
                let said = eyes.lives.says(&does, eyes.now);
                let heard = eyes.does(&does);
                self.hears(heard);
                let value = said.unwrap_or(Value::Hand(HandAt { keys, ..HandAt::default() }));
                match action {
                    Some(action) => self.act(action, value),
                    None => self,
                }
            }
        }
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
    #[track_caller]
    pub fn drags_over(&mut self, item: &str, spot: Spot, name: &str) -> &mut Self {
        let tree = self.usable();
        let own = carries(&tree, item).and_then(|own| own.look.carries());
        let (first, others) = own.or_say(|| format!("`{item}` cannot be dragged"));
        let keys = std::iter::once(first).chain(others).map(str::to_owned).collect();
        assert!(takes_there(&tree, name, spot).is_some(), "`{name}` takes nothing there");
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

    pub(in crate::test) fn hears(&mut self, heard: Vec<Heard>) {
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
    #[track_caller]
    pub fn by_hand(&mut self, name: &str, trigger: impl Trigger) -> &mut Self {
        let at = self.hand_over(name);
        self.by_hand_at(name, trigger, at)
    }

    /// The hand where the pointer is over what is called so.
    pub(in crate::test) fn hand_over(&mut self, name: &str) -> HandAt {
        let hovered = self.eyes().hovered.as_ref().filter(|own| own.name == name);
        let part = hovered.and_then(|own| own.at).unwrap_or_default();
        HandAt { part, ..HandAt::default() }
    }

    /// [`Shown::by_hand`] with what the handler gets: where, how far, which part of a drag.
    ///
    /// # Panics
    /// When nothing of that name answers it.
    #[track_caller]
    pub fn by_hand_at(&mut self, name: &str, trigger: impl Trigger, mut at: HandAt) -> &mut Self {
        let (what, held) = trigger.into_gesture();
        let [ctrl, shift, alt] = [held.ctrl, held.shift, held.alt].map(|own| own == Need::Yes);
        at.keys = Keys { ctrl, shift, alt };
        let before = (&self.usable(), self.revision());
        self.by_hand_on(before, name, (&what, at))
    }

    /// The same to what is called so in the usable `tree` of an answer that may be older than the last.
    #[track_caller]
    pub(in crate::test) fn by_hand_on(
        &mut self,
        (tree, revision): (&Node, u64),
        name: &str,
        (what, at): (&Gesture, HandAt),
    ) -> &mut Self {
        let Found::Answers((action, does)) = meets(tree, name, (what, at.keys)) else {
            panic!("{}", cannot(tree, name, &can(what), all_for(tree, (what, at.keys))))
        };
        let eyes = self.eyes();
        let said = eyes.lives.says(&does, eyes.now);
        let heard = eyes.does_by(&does, what.is_press());
        self.hears(heard);
        let value = if *what == Gesture::Hover { Value::Bool(true) } else { Value::Hand(at) };
        let value = said.unwrap_or(value);
        match action {
            Some(action) => self.act_on(revision, action, value),
            None => self,
        }
    }

    /// What is called so and behaves so, or the sentence that nothing does.
    #[track_caller]
    fn that_does(&self, name: &str, is_it: fn(&Behaviour) -> bool, what: &str) -> Node {
        let tree = self.usable();
        let does = |own: &Node| own.look.does.as_deref().is_some_and(is_it);
        let found = find_node(&tree, &|own| is_called(own, name) && does(own));
        found.or_say(|| cannot(&tree, name, what, all_that_do(&tree, &is_it))).clone()
    }

    /// Moves what is called so to a place: a `point(..)`.
    ///
    /// # Panics
    /// When there is none of that name.
    #[track_caller]
    pub fn points(&mut self, name: &str, to: [f64; 2]) -> &mut Self {
        let is_point = |own: &Behaviour| matches!(own, Behaviour::Point(_));
        let node = self.that_does(name, is_point, "can be moved");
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
    #[track_caller]
    pub fn turns(&mut self, name: &str, to: f64) -> &mut Self {
        let is_range = |own: &Behaviour| matches!(own, Behaviour::Range(_));
        let node = self.that_does(name, is_range, "can be turned");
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
