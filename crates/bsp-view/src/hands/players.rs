//! The players of a view: what a hand does to one goes to whoever shows it ([`Stage::steers`]), and where
//! that one is goes into the view's live values ([`Stage::player`]) before anything is drawn, so all of a
//! frame sees one player.
//!
//! **A clip that plays draws nothing by itself.** While a view is drawn it is noted how long each thing in
//! it that was made of a player's time looks the same ([`View::looks_the_same`]); whoever shows the player
//! hears of the ends of that ([`Stage::watches`]) and has the view drawn again there and not before. A view
//! that asks for the time only when somebody clicks waits for nothing.

use backspin_contract::clip::Span;
use backspin_contract::view::{Played, PlayerNow, Steer};

use crate::stage::Stage;
use crate::view::View;

#[expect(
    clippy::multiple_inherent_impl,
    reason = "what the hands do to a view stands in files of its own"
)]
impl<'d, S: Stage<'d>> View<'d, S> {
    /// What the view says of the player called `key`, and how that is in this frame.
    pub fn player(&self, key: &str) -> Option<(Played, PlayerNow)> {
        let kept = self.alive.kept();
        let (own, now) = kept.lives.player(key, self.alive.world.now)?;
        Some((own.clone(), now))
    }

    /// A hand on the app's own controls has the player called `key` do it.
    pub fn steer(&mut self, key: &str, to: Steer) {
        self.alive.is_moving = true;
        self.alive.kept().lives.steer(key, to, self.alive.world.now);
        self.steers();
    }

    /// The players do what they were told.
    pub(crate) fn steers(&mut self) {
        let orders = {
            let mut kept = self.alive.kept();
            let orders = kept.lives.orders().into_iter();
            let of = |key: &str| Some(kept.lives.player(key, 0.0)?.0.clone());
            orders.filter_map(|(key, to)| Some((of(&key)?, key, to))).collect::<Vec<_>>()
        };
        for (own, key, to) in orders {
            self.stage.steers(&key, &own, to);
        }
    }

    /// Where the players are in this frame.
    pub(crate) fn finds_players(&mut self) {
        let all: Vec<_> = {
            let kept = self.alive.kept();
            kept.lives.players().map(|(key, own)| (key.to_owned(), own.clone())).collect()
        };
        for (key, own) in all {
            if let Some(now) = self.stage.player(&key, &own) {
                self.alive.kept().lives.stands(&key, now);
            }
        }
    }

    /// What the painter drew of the player called `key` looks the same while its time lies between these
    /// two, in seconds.
    pub fn looks_the_same(&self, key: &str, between: [f64; 2]) {
        self.alive.notes(key, between);
    }

    /// All is drawn: whoever shows the players hears at which times of theirs something changes.
    pub(crate) fn watches(&mut self) {
        let looks = self.alive.looks.take();
        let all: Vec<_> = {
            let kept = self.alive.kept();
            let all = kept.lives.players().map(|(key, own)| (key.to_owned(), own.clone()));
            all.collect()
        };
        for (key, own) in all {
            let ends = looks.iter().filter(|(name, _)| *name == key).flat_map(|(_, ends)| *ends);
            let ends = ends.filter(|own| own.is_finite());
            // The add-on hears that playing came there from a view that is drawn.
            let at = ends.chain(own.reaches.iter().copied().map(Span::secs)).collect();
            self.stage.watches(&key, &own, at);
        }
    }
}
