//! The looks add-ons bring (`package::Theme`), as the theme's own ([`ui_theme::theme::look`]).
//!
//! - The user picks one for the whole app. What they picked is kept with its colours ([`Chosen`]), so
//!   the first frame of the next start has them before the host has said anything; an add-on that is
//!   switched off takes its look along, and the choice stands for the day it is on again.
//! - The pages of an add-on wear its own look whatever the app wears.
//!
//! ```ignore
//! looks.follow(&places);
//! look::wear(ctx, looks.worn());
//! // A page:
//! match looks.of(&added.addon) {
//!     Some(own) => look::scoped(ui, own, |ui| painter.page(ui, &added, &about)),
//!     None => painter.page(ui, &added, &about),
//! }
//! ```

use std::rc::Rc;
use std::sync::Arc;

use backspin_contract::link::AddonState;
use backspin_contract::package::Theme;
use serde::{Deserialize, Serialize};
use ui_theme::theme::look::Look;

use crate::Places;

/// The look the user picked for the app: whose it is, and its colours as they were last.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chosen {
    pub addon: String,
    pub theme: Theme,
}

/// One look there is.
#[derive(Clone, Debug)]
pub struct Offered {
    pub addon: String,
    /// What the user picks it by.
    pub name: String,
    pub theme: Theme,
    pub look: Arc<Look>,
}

/// The looks of the add-ons that are on, in the order of their names.
#[derive(Default)]
pub struct Looks {
    seen: Option<Rc<Vec<AddonState>>>,
    all: Vec<Offered>,
    chosen: Option<Chosen>,
    worn: Option<Arc<Look>>,
}

/// What a theme says as a look; what of it does not read goes to the log.
fn look_of(addon: &str, theme: &Theme) -> Arc<Look> {
    let (look, wrong) = Look::read(&theme.dark, &theme.light, theme.radius);
    for line in wrong {
        tracing::warn!(addon, "a theme: {line}");
    }
    Arc::new(look)
}

impl Looks {
    /// With what the user picked in an earlier run.
    pub fn new(chosen: Option<Chosen>) -> Self {
        let worn = chosen.as_ref().map(|chosen| look_of(&chosen.addon, &chosen.theme));
        Self { chosen, worn, ..Self::default() }
    }

    /// Takes the add-ons as they are now; costs nothing while they are the same. Whether they
    /// changed.
    pub fn follow(&mut self, places: &Places) -> bool {
        let addons = places.addons();
        if self.seen.as_ref().is_some_and(|seen| Rc::ptr_eq(seen, &addons)) {
            return false;
        }
        // Before the host has said anything there is nothing to follow.
        if self.seen.is_none() && addons.is_empty() {
            return false;
        }
        let before = std::mem::take(&mut self.all);
        for state in addons.iter().filter(|state| state.is_on) {
            let package = &state.package;
            let Some(theme) = &package.setup.theme else { continue };
            // A state of an add-on changes often, its theme with a new version only.
            let kept = before.iter().find(|old| old.addon == package.id && old.theme == *theme);
            let look =
                kept.map_or_else(|| look_of(&package.id, theme), |old| Arc::clone(&old.look));
            let name = if theme.name.is_empty() { &package.name } else { &theme.name };
            let (addon, name) = (package.id.clone(), name.clone());
            self.all.push(Offered { addon, name, theme: theme.clone(), look });
        }
        self.all.sort_by(|a, b| a.name.cmp(&b.name));
        self.seen = Some(addons);
        self.dress();
        true
    }

    fn dress(&mut self) {
        let Some(chosen) = &mut self.chosen else {
            self.worn = None;
            return;
        };
        let offered = self.all.iter().find(|offered| offered.addon == chosen.addon);
        if let Some(offered) = offered {
            chosen.theme.clone_from(&offered.theme);
        }
        self.worn = offered.map(|offered| Arc::clone(&offered.look));
    }

    /// Those the user can pick from.
    pub fn offered(&self) -> &[Offered] {
        &self.all
    }

    /// Picks the look at this place of [`Self::offered`] for the app; `None` is Backspin's own.
    pub fn choose(&mut self, at: Option<usize>) {
        let offered = at.and_then(|at| self.all.get(at));
        self.chosen = offered
            .map(|offered| Chosen { addon: offered.addon.clone(), theme: offered.theme.clone() });
        self.dress();
    }

    /// The user's choice, for the app to keep.
    pub fn choice(&self) -> Option<&Chosen> {
        self.chosen.as_ref()
    }

    /// The place of the look the app wears in [`Self::offered`].
    pub fn worn_at(&self) -> Option<usize> {
        let chosen = self.chosen.as_ref()?;
        self.all.iter().position(|offered| offered.addon == chosen.addon)
    }

    /// The look the app wears; `None` is Backspin's own.
    pub fn worn(&self) -> Option<&Arc<Look>> {
        self.worn.as_ref()
    }

    /// The look of an add-on's own pages.
    pub fn of(&self, addon: &str) -> Option<&Arc<Look>> {
        self.all.iter().find(|offered| offered.addon == addon).map(|offered| &offered.look)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use backspin_contract::link::{FromHost, ToHost};
    use backspin_contract::package::Package;

    use super::*;
    use crate::{Kept, Link};

    /// The themes that come with Backspin.
    const OURS: [&str; 2] = [
        include_str!("../../../addons/theme-blueprint/addon.json"),
        include_str!("../../../addons/theme-hearth/addon.json"),
    ];

    /// A host that says which add-ons are on.
    #[derive(Clone, Default)]
    struct Says(Rc<RefCell<Vec<FromHost>>>);

    impl Link for Says {
        fn send(&self, _: ToHost) {}
        fn receive(&self) -> Option<FromHost> {
            self.0.borrow_mut().pop()
        }
    }

    struct Nothing;
    impl Kept for Nothing {
        fn load(&self, _: &str) -> Option<Vec<u8>> {
            None
        }
        fn keep(&self, _: &str, _: &[u8]) {}
    }

    fn state(json: &str, is_on: bool) -> AddonState {
        AddonState { package: serde_json::from_str(json).unwrap(), is_on, ..AddonState::default() }
    }

    #[test]
    fn our_themes_read_whole() {
        for json in OURS {
            let package: Package = serde_json::from_str(json).unwrap();
            let theme = package.setup.theme.expect("a theme");
            let (look, wrong) = Look::read(&theme.dark, &theme.light, theme.radius);
            assert_eq!(wrong, Vec::<String>::new(), "{}", package.id);
            assert!(look.dark != ui_theme::theme::DARK && look.light != ui_theme::theme::LIGHT);
        }
    }

    #[test]
    fn a_choice_is_worn_from_the_first_frame_and_goes_with_its_add_on() {
        let host = Says::default();
        let places = Places::new(Box::new(host.clone()), Box::new(Nothing));
        let say = |looks: &mut Looks, is_on| {
            let addons = OURS.map(|json| state(json, is_on)).to_vec();
            host.0.borrow_mut().push(FromHost::Addons(addons));
            places.begin_frame();
            looks.follow(&places);
        };
        let mut looks = Looks::default();
        say(&mut looks, true);
        let names: Vec<&str> = looks.offered().iter().map(|own| own.name.as_str()).collect();
        assert_eq!(names, ["Blueprint", "Hearth"]);
        assert!(looks.worn().is_none(), "ours until the user picks one");
        looks.choose(Some(1));
        let hearth = Arc::clone(looks.worn().unwrap());

        // The next start, before the host said anything.
        let mut looks = Looks::new(looks.choice().cloned());
        assert_eq!(looks.worn(), Some(&hearth));
        say(&mut looks, false);
        assert!(looks.worn().is_none(), "off: its look is gone");
        say(&mut looks, true);
        assert_eq!(looks.worn(), Some(&hearth), "on again: the choice stood");
        looks.choose(None);
        assert!(looks.worn().is_none() && looks.choice().is_none());
    }
}
