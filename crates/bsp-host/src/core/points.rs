//! What add-ons give to each other's points, done as [`crate::points`] says: who gives is asked as
//! any view is, and who reads hears of it on the way of its operation.

use std::collections::VecDeque;
use std::sync::PoisonError;

use backspin_contract::link::{About, FromHost, Who};
use backspin_contract::message::{Level, ViewId};
use backspin_contract::package::Package;
use backspin_contract::place::{Content, Place};
use backspin_contract::{Blob, answer, decode};
use bsp_store::packages::in_order;

use super::clients::{Open, show};
use super::operations::Doing;
use super::{Core, Own};
use crate::points::{Asked, Step};
use crate::runner::mail::Letter;
use crate::work::Key;

type Steps = Vec<Step<Key>>;

#[expect(clippy::multiple_inherent_impl, reason = "the core's part for points")]
impl Core {
    /// Those that are on and `fits`, in the user's language and order, without what the user hid.
    pub(super) fn packages_on(&self, fits: impl Fn(&Own) -> bool) -> Vec<Package> {
        let shared = &self.parts.shared;
        let language = shared.language.read().unwrap_or_else(PoisonError::into_inner).clone();
        let is_there = |own: &&Own| own.choice.is_on(&own.found) && own.found.problem.is_none();
        let on = self.addons.values().filter(is_there).filter(|own| fits(own));
        let mut on: Vec<Package> = on
            .map(|own| {
                let mut package = own.package.in_language(&language);
                let hidden = &own.choice.hidden;
                package.setup.contributions.retain(|own| !hidden.contains(&own.id));
                package
            })
            .collect();
        in_order(&mut on, &self.order, |own| &own.id);
        on
    }

    /// Those that give something to any point.
    fn givers(&self) -> Vec<Package> {
        self.packages_on(|own| {
            let mut all = own.package.setup.contributions.iter();
            all.any(|own| matches!(own.place, Place::Point(_)))
        })
    }

    pub(super) fn read_point(&mut self, key: &Key, asked: Asked) {
        let on = self.givers();
        let steps = self.points.reads((key.clone(), &key.addon), asked, &on);
        match steps {
            Ok(steps) => {
                self.doing(key, Doing::Point);
                self.go(steps);
            }
            Err(refused) => self.answer(key, Err(refused)),
        }
    }

    pub(super) fn leave_point(&mut self, key: &Key) {
        let steps = self.points.leaves(key);
        self.go(steps);
        if self.points.is_short() {
            self.tell_points();
        }
    }

    /// Other add-ons are on, or are called something else.
    pub(super) fn tell_points(&mut self) {
        if self.points.is_idle() {
            return;
        }
        let on = self.givers();
        let steps = self.points.there_are(&on);
        self.go(steps);
    }

    /// An add-on answered for a point.
    pub(super) fn gave(&mut self, view: ViewId, content: &Blob) {
        let value = match decode::<Content>(&content.0) {
            Ok(Content::Value(value)) => Some(value),
            _ => None,
        };
        let steps = self.points.gave(view, value);
        self.go(steps);
    }

    /// What `addon` gave is gone with it; it is asked again when it `is_back`.
    pub(super) fn gives_no_more(&mut self, addon: &str, is_back: bool) {
        let steps = self.points.ended(addon, is_back);
        self.go(steps);
    }

    fn go(&mut self, steps: Steps) {
        let mut steps = VecDeque::from(steps);
        while let Some(step) = steps.pop_front() {
            match step {
                Step::Ask { addon, contribution, view, about } => {
                    let about = About::Own(about);
                    let open = Open { client: None, addon: addon.clone(), contribution, about };
                    let letter = show(view, &open, false);
                    self.views.insert(view, open);
                    match self.start(&addon) {
                        Some(mail) => _ = mail.send(letter),
                        None => steps.extend(self.points.ended(&addon, false)),
                    }
                }
                Step::Close { addon, view } => {
                    self.views.remove(&view);
                    self.hidden(view, &addon);
                }
                Step::Tell { readers, gifts } => {
                    let gifts = answer::GIFTS.write(&gifts);
                    for reader in readers {
                        let (ticket, gifts) = (reader.ticket, gifts.clone());
                        self.post(&reader, Letter::Gifts { ticket, gifts });
                    }
                }
                Step::Say { addon, text } => {
                    tracing::warn!("{addon}: {text}");
                    self.tools_hear(&addon, Level::Warning, text);
                }
            }
        }
    }

    /// For whoever develops it.
    pub(super) fn tools_hear(&self, addon: &str, level: Level, text: String) {
        let line = FromHost::Log { addon: addon.to_owned(), level, text };
        let tools = self.clients.iter().filter(|(_, own)| own.who == Who::Tool);
        for (&client, _) in tools {
            self.send(client, &line);
        }
    }
}
