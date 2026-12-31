//! A hand on a painter's screen, with the add-on behind it.

use backspin::test::{Shown, TestApp};
use backspin_contract::view::{Button, Keys, Node};
use bsp_view::{Event, Pos, Rect};

use crate::board::{Board, Page};
use crate::{Hand, Said, Screen};

pub(crate) const NONE: Keys = Keys { ctrl: false, shift: false, alt: false };
pub(crate) const CTRL: Keys = Keys { ctrl: true, ..NONE };
pub(crate) const LEFT: Button = Button::Left;

/// One frame of a screen that draws sixty in a second.
const FRAME: f64 = 1.0 / 60.0;

/// The add-on with this on its page.
pub(crate) fn board(page: Page) -> TestApp<Board> {
    let mut app = TestApp::<Board>::new();
    app.addon(|own| {
        own.page.set(page);
        own.order.set(vec![1, 2, 3]);
        own.gain.set(40.0);
    });
    app
}

pub(crate) struct Walk<'a, S> {
    screen: S,
    page: Shown<'a, Board>,
    /// What the painter has, and which of the add-on's answers that is.
    shown: Option<(u64, Node)>,
    /// The add-on answers what it hears.
    pub answers: bool,
    /// It has heard something and not said so yet.
    has_heard: bool,
}

impl<'a, S: Screen> Walk<'a, S> {
    pub fn on(app: &'a mut TestApp<Board>) -> Self {
        let page = app.page("board");
        let (shown, has_heard) = (None, false);
        let mut own = Self { screen: S::new(), page, shown, answers: true, has_heard };
        own.passes(1.0);
        own
    }

    fn frame(&mut self, hands: &[Hand], seconds: f64) {
        let now = (self.page.revision(), self.page.tree().clone());
        let is_new = self.shown.as_ref() != Some(&now);
        let is_here = is_new && (self.answers || self.shown.is_none());
        let is_done = self.answers && std::mem::take(&mut self.has_heard);
        let answer = match (is_here, is_done) {
            (true, _) => Said::Shows(&now.1),
            (false, true) => Said::Done,
            (false, false) => Said::Nothing,
        };
        let said = self.screen.frame(answer, hands, seconds);
        if is_here {
            self.shown = Some(now);
        }
        self.has_heard |= !said.is_empty();
        // What the hand did is meant for what it saw, whatever the add-on shows by then.
        let seen = self.shown.as_ref().map_or(0, |(revision, _)| *revision);
        for (action, value) in said {
            self.page.act_on(seen, action, value);
        }
    }

    /// The pointer does this, and a frame is drawn.
    pub fn does(&mut self, event: Event) -> &mut Self {
        self.frame(&[Hand::Pointer(event)], FRAME);
        self
    }

    /// A few frames in which nobody does anything: the add-on answers, and the view takes it.
    pub fn rests(&mut self) -> &mut Self {
        self.passes(3.0 * FRAME)
    }

    /// So much time goes by, in frames.
    pub fn passes(&mut self, seconds: f64) -> &mut Self {
        let mut left = seconds;
        while left > 0.0 {
            self.frame(&[], FRAME.min(left));
            left -= FRAME;
        }
        self
    }

    pub fn find(&self, words: &str) -> Rect {
        self.screen.find(words).unwrap_or_else(|| panic!("nobody can read {words:?}"))
    }

    pub fn at(&self, words: &str) -> Pos {
        self.find(words).center()
    }

    pub fn sees(&self, words: &str) -> bool {
        self.screen.find(words).is_some()
    }

    /// How often the add-on has shown something new.
    pub fn answered(&self) -> u64 {
        self.page.revision()
    }

    pub fn is_moving(&self) -> bool {
        self.screen.is_moving()
    }

    pub fn points(&mut self, at: Pos) -> &mut Self {
        self.does(Event::Moved(at))
    }

    pub fn presses(&mut self, at: Pos) -> &mut Self {
        self.points(at).does(Event::Pressed(LEFT, at, NONE))
    }

    pub fn lets_go(&mut self, at: Pos) -> &mut Self {
        self.does(Event::Released(LEFT, at, NONE))
    }

    pub fn clicks(&mut self, at: Pos) -> &mut Self {
        self.clicks_with(at, LEFT, NONE)
    }

    pub fn clicks_with(&mut self, at: Pos, button: Button, keys: Keys) -> &mut Self {
        self.points(at);
        self.does(Event::Pressed(button, at, keys)).does(Event::Released(button, at, keys))
    }

    /// Presses here, goes there, and lets go.
    pub fn drags(&mut self, from: Pos, all: &[Pos]) -> &mut Self {
        self.presses(from);
        for at in all {
            self.points(*at);
        }
        self.lets_go(*all.last().unwrap())
    }

    pub fn key(&mut self, key: &'static str) -> &mut Self {
        self.frame(&[Hand::Key(key, NONE)], FRAME);
        self.rests()
    }

    /// What the add-on heard since the last time.
    pub fn heard(&mut self) -> Vec<String> {
        let mut all = Vec::new();
        self.addon(|own| all = own.heard.take());
        all
    }

    pub fn addon(&mut self, does: impl FnOnce(&Board)) {
        self.page.outside(|app| app.addon(does));
    }
}

pub(crate) fn beside(at: Pos, x: f32, y: f32) -> Pos {
    Pos::new(at.x + x, at.y + y)
}
