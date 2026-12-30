//! The other add-ons in the app of a test, for one that needs them or goes well with them.

use backspin_contract::message::{Changed, ToAddon};
use backspin_contract::package::{Fit, Other, Setup};

use super::TestApp;
use super::library::Library;
use crate::Addon;

#[expect(clippy::multiple_inherent_impl, reason = "the app's part for the other add-ons in it")]
impl<T: Addon> TestApp<T> {
    /// Another add-on works in the app from now on, in this version. What `setup` needs is there by
    /// itself, and so is a [`neighbour`](Self::neighbour); what it goes well with is not.
    ///
    /// ```ignore
    /// assert!(!app.page("notes").has("Collect"));
    /// app.has_addon("organise", "1.0");
    /// assert!(app.page("notes").has("Collect"));
    /// ```
    ///
    /// # Panics
    /// When `setup` says nothing of it: then the add-on never hears of it.
    pub fn has_addon(&mut self, addon: &str, version: &str) {
        self.other_is(addon, Some(version.to_owned()));
    }

    /// The other add-on is off or uninstalled from now on. That the add-on itself rests when it needs
    /// that one is up to Backspin: here it goes on.
    ///
    /// # Panics
    /// When `setup` says nothing of it.
    pub fn loses_addon(&mut self, addon: &str) {
        self.other_is(addon, None);
    }

    fn other_is(&mut self, addon: &str, version: Option<String>) {
        assert!(
            self.setup.other(addon).is_some(),
            "`setup` does not name `{addon}`: write app.goes_with(\"{addon}\", \"1.0\", \"to ..\")"
        );
        self.library.versions.borrow_mut().insert(addon.to_owned(), version);
        self.tell(ToAddon::Changed(Changed::Addons));
    }

    /// Hears that `other` is in the app, when it says anything of that one.
    pub(super) fn meets(&mut self, other: &str) {
        if self.setup.other(other).is_some() {
            self.tell(ToAddon::Changed(Changed::Addons));
        }
    }
}

impl Library {
    /// The add-on `id` is in the app, and what its `setup` needs with it.
    pub(super) fn takes_in(&self, id: &str, setup: &Setup) {
        self.world.addons.borrow_mut().insert(id.to_owned());
        let mut versions = self.versions.borrow_mut();
        for own in &setup.needs_addons {
            versions.entry(own.addon.clone()).or_insert_with(|| Some(own.from.clone()));
        }
        self.others.replace(setup.others().cloned().collect());
    }

    /// Whether the add-on `id` works in the app, in a version this one was made for.
    pub(super) fn has(&self, id: &str) -> bool {
        let others = self.others.borrow();
        let Some(other) = others.iter().find(|own: &&Other| own.addon == id) else { return false };
        match self.versions.borrow().get(id) {
            Some(version) => version.as_ref().is_some_and(|own| other.fits(own) == Fit::Yes),
            None => self.world.addons.borrow().contains(id),
        }
    }
}
