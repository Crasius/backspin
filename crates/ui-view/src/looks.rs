//! The looks add-ons bring (`package::Theme`), as the theme's own ([`ui_theme::theme::look`]).
//!
//! - The user picks one for the whole app. What they picked is kept with its colours ([`Chosen`]), so
//!   the first frame of the next start has them before the host has said anything; an add-on that is
//!   switched off takes its look along, and the choice stands for the day it is on again.
//! - An add-on can have colours for what is its alone (`package::Setup::look`): its pages, its
//!   sheets and its panels beside the player wear them, whatever the app wears. The corners stay
//!   the app's. What another add-on shows in a region there follows the page it stands in. The
//!   user can switch it off ([`OWN`]).
//!
//! ```ignore
//! looks.follow(&places);
//! look::wear(ctx, looks.worn());
//! // A page:
//! looks::dressed(&places, ui, &added.addon, |ui| painter.page(ui, &added, &about));
//! ```

use std::rc::Rc;
use std::sync::Arc;

use backspin_contract::link::AddonState;
use backspin_contract::package::Theme;
use egui::{Context, Ui};
use serde::{Deserialize, Serialize};
use ui_theme::theme::look::{self, Look};

use crate::Places;

/// The piece of an add-on that is its own look, among those the user hid
/// ([`Places::hide`]). No contribution can have this id.
pub const OWN: &str = ":look";

/// The look of an add-on's own surfaces, by the add-on's id, as [`Places`] holds it.
pub(crate) struct Own {
    pub addon: String,
    theme: Theme,
    pub look: Arc<Look>,
}

/// Those of the add-ons that are on. A look that is in `before` is read no second time.
pub(crate) fn own(addons: &[AddonState], before: &[Own]) -> Vec<Own> {
    let on = addons.iter().filter(|state| state.is_on);
    on.filter_map(|state| {
        let (addon, theme) = (&state.package.id, state.package.setup.look.as_ref()?);
        let kept = before.iter().find(|old| old.addon == *addon && old.theme == *theme);
        let look = kept.map_or_else(|| look_of(addon, theme), |old| Arc::clone(&old.look));
        Some(Own { addon: addon.clone(), theme: theme.clone(), look })
    })
    .collect()
}

/// Draws a surface that is `addon`'s alone, in its own look when it has one.
pub fn dressed<R>(places: &Places, ui: &mut Ui, addon: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    match places.look_of(addon) {
        Some(own) => look::scoped(ui, &own, add),
        None => add(ui),
    }
}

/// [`dressed`] for a dialog or a popup of the add-on, with its ground.
pub fn dressed_over<R>(places: &Places, ctx: &Context, addon: &str, add: impl FnOnce() -> R) -> R {
    match places.look_of(addon) {
        Some(own) => look::scoped_over(ctx, &own, add),
        None => add(),
    }
}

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
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use backspin_contract::link::{FromHost, ToHost};
    use backspin_contract::package::Package;

    use super::*;
    use crate::{Kept, Link};

    /// The example themes.
    const OURS: [&str; 2] = [
        include_str!("../../../addons/examples/theme-blueprint/addon.json"),
        include_str!("../../../addons/examples/theme-hearth/addon.json"),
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
    fn one_page_wears_its_own_colours_and_the_next_does_not() {
        let host = Says::default();
        let places = Places::new(Box::new(host.clone()), Box::new(Nothing));
        let mut league = AddonState { is_on: true, ..AddonState::default() };
        league.package.id = "league".to_owned();
        let mut plain = league.clone();
        plain.package.id = "plain".to_owned();
        league.package.setup.look = Some(Theme::dark([("frame", "#0a1420")]));
        host.0.borrow_mut().push(FromHost::Addons(vec![league, plain]));
        places.begin_frame();

        let ctx = Context::default();
        ui_theme::theme::install(&ctx, bsp_model::settings::Theme::Dark, true);
        let grounds = |ctx: &Context| {
            let mut seen = Vec::new();
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                let ground = |ui: &mut Ui| ui_theme::theme::palette(ui.ctx()).frame;
                seen = vec![
                    dressed(&places, ui, "league", ground),
                    dressed(&places, ui, "plain", ground),
                    dressed_over(&places, ui.ctx(), "league", || {
                        ui.ctx().style_of(egui::Theme::Dark).visuals.panel_fill
                    }),
                    ui.ctx().style_of(egui::Theme::Dark).visuals.panel_fill,
                ];
            });
            output.textures_delta.clear();
            seen
        };
        let (own, ours) = (egui::Color32::from_rgb(0x0a, 0x14, 0x20), ui_theme::theme::DARK.frame);
        assert_eq!(grounds(&ctx), [own, ours, own, ours]);
        let mut addons = places.addons().to_vec();
        for own in addons.iter_mut().filter(|own| own.package.id == "league") {
            own.hidden = vec![OWN.to_owned()];
        }
        host.0.borrow_mut().push(FromHost::Addons(addons));
        places.begin_frame();
        assert_eq!(grounds(&ctx), [ours; 4], "the user switched it off");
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
