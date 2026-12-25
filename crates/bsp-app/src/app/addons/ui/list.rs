//! The settings' Add-ons page: every package discovery found, under the app's page head, in the
//! settings pages' frame (`ui_widgets::layout::page`): a group per add-on over one card, two to a
//! line across the page's width once each gets `CARD_MIN`, one under the other below that.
//!
//! A card says, top to bottom: the switch with the version and the author under the name, or
//! why the add-on cannot run here (a wrong contract, a manifest refused) beside a disabled
//! switch; where it connects; while it is on, "Start again" when it stopped and "Open", with
//! the icon its manifest names for it, for the page it brings into the settings; and under the
//! rows what it does now in words. Nothing here starts or stops a program itself: the switch is
//! a setting, and the host follows the settings.

use bsp_addon::manifest::{Hosts, Manifest};
use bsp_addon::message::status::{Activity, Status};
use bsp_i18n::{Text, language, t, text};
use bsp_model::addon::AddonId;
use bsp_store::addons::Discovered;
use egui::{Ui, vec2};
use ui_settings::SettingsPage;
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::chips::Tone;
use ui_widgets::controls::toggles::{switch, switch_disabled};
use ui_widgets::layout::page::{self as frame, CARD_MIN, LINE_GAP};
use ui_widgets::layout::panel::{self, card, group_title};

use super::super::Addons;
use super::super::link::LinkState;
use super::{page_icon, settings_pages, standing};

/// The page's title, which the app's page head shows.
pub const TITLE: Text = text!("addons.title");
const NONE: Text = text!("addons.none");

/// What the user asked of the page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Asked {
    /// Open the add-on page at this place of the host's list.
    Open(usize),
    /// Start the add-on again.
    Restart(String),
}

/// Draws the page into `ui` (module doc); the switches change `settings` at `now`.
pub fn show(ui: &mut Ui, addons: &Addons, settings: &mut SettingsPage, now: f64) -> Option<Asked> {
    let pages = settings_pages(addons);
    // The switches write the settings, and a group's buttons answer what the user asked.
    let mut state: Answer<'_> = (settings, None);
    let drawn = |at: usize, found| group(addons, &pages, now, (at, found));
    frame::area("addons page").show(ui, |ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        if addons.listed().is_empty() {
            line(ui, NONE.get(), false);
        }
        // Two add-ons to a line, as the settings pages pair their groups, the line gap between.
        let mut listed = addons.listed().iter().enumerate();
        while let Some((at, left)) = listed.next() {
            if at > 0 {
                ui.add_space(LINE_GAP);
            }
            let right = listed.next().map(|(at, right)| drawn(at, right));
            frame::columns(ui, &mut state, CARD_MIN, drawn(at, left), right);
        }
    });
    state.1
}

/// What the groups of the page change: the settings and what the user asked.
type Answer<'a> = (&'a mut SettingsPage, Option<Asked>);

/// The drawing of the group of the add-on `found` at `at` in the host's list, for a column.
fn group<'a>(
    addons: &'a Addons,
    pages: &'a [(usize, String, String)],
    now: f64,
    (at, found): (usize, &'a Discovered),
) -> impl FnOnce(&mut Ui, &mut Answer<'_>) + 'a {
    let page = pages.iter().find(|(place, ..)| *place == at).map(|(_, _, title)| title);
    move |ui, (settings, asked)| {
        if let Some(picked) = addon(ui, (addons, settings, now), found, (at, page)) {
            *asked = Some(picked);
        }
    }
}

/// One add-on's group (module doc).
fn addon(
    ui: &mut Ui,
    (addons, settings, now): (&Addons, &mut SettingsPage, f64),
    found: &Discovered,
    (at, page): (usize, Option<&String>),
) -> Option<Asked> {
    let folder = found.folder.file_name().map(|name| name.to_string_lossy().into_owned());
    let manifest = found.manifest.as_ref();
    let name = manifest.map_or_else(
        |_| folder.clone().unwrap_or_default(),
        |m| m.name_in(language().tag).to_owned(),
    );
    let mut asked = None;
    group_title(ui, &name);
    card(ui, None, |ui, rows| {
        let Ok(manifest) = manifest else {
            let why = found.manifest.as_ref().err().map(standing::refused).unwrap_or_default();
            rows.setting(ui, (t!("addons.cannot_run"), Some(&why)), |ui| {
                switch_disabled(ui, false, &name)
            });
            return;
        };
        let about = match manifest.author.trim() {
            "" => t!("addons.version", version = &manifest.version),
            author => t!("addons.version_by", version = &manifest.version, author = author),
        };
        let standing = standing::sentence(manifest.standing());
        let is_on = settings.settings().addons.enabled(&manifest.id);
        rows.setting(ui, (t!("addons.on"), Some(standing.unwrap_or(&about))), |ui| {
            if standing.is_some() {
                switch_disabled(ui, false, &name);
            } else {
                let mut on = is_on;
                if switch(ui, &mut on, &name).changed()
                    && let Some(id) = AddonId::new(&manifest.id)
                {
                    settings.set_addon(id, on, now);
                }
            }
        });
        rows.setting(ui, (t!("addons.connects"), Some(reach(manifest))), |_| {});
        if !is_on || standing.is_some() {
            return;
        }
        let (words, stopped) = doing(addons, &manifest.id);
        if stopped {
            rows.setting(ui, ("", None), |ui| {
                if Button::secondary(t!("start_again")).show(ui).clicked() {
                    asked = Some(Asked::Restart(manifest.id.clone()));
                }
            });
        }
        if let Some(page) = page {
            rows.setting(ui, (t!("addons.settings"), Some(page)), |ui| {
                let open = Button::secondary(t!("addons.open"));
                let open = match page_icon(addons, at) {
                    Some(icon) => open.with_icon(icon),
                    None => open,
                };
                if open.show(ui).clicked() {
                    asked = Some(Asked::Open(at));
                }
            });
        }
        // Under the card's rows, as the settings pages put a card's note, never between them.
        line(ui, &words, stopped);
    });
    asked
}

/// Where the add-on connects, in words.
fn reach(manifest: &Manifest) -> &'static str {
    match manifest.hosts {
        Hosts::Nowhere => t!("addons.nowhere"),
        Hosts::Loopback => t!("addons.this_pc"),
        Hosts::Configured => {
            t!("addons.configured")
        }
        Hosts::List { .. } => t!("addons.hosts"),
    }
}

/// What the add-on `id` does now, and whether it stopped (module doc).
fn doing(addons: &Addons, id: &str) -> (String, bool) {
    let Some(link) = addons.link(id) else {
        return (t!("addons.idle").to_owned(), true);
    };
    match link.state() {
        LinkState::Connecting => (t!("starting").to_owned(), false),
        LinkState::Refused(why) => (t!("addons.refused", why = &why), true),
        LinkState::Gone(why) => (t!("addons.stopped_why", why = &why), true),
        LinkState::Ready => (
            addons.status(id).map_or_else(|| t!("addons.running").to_owned(), |s| status(&s)),
            false,
        ),
    }
}

/// A running add-on's status in a sentence.
fn status(status: &Status) -> String {
    match status.activity {
        Activity::Working => t!("addons.working").to_owned(),
        Activity::Waiting => match &status.waits_for {
            Some(why) => t!("addons.waiting", why = why),
            None => t!("addons.nothing_to_do").to_owned(),
        },
        Activity::Paused => t!("addons.paused").to_owned(),
        Activity::Stopped => status.last_problem.as_ref().map_or_else(
            || t!("addons.stopped").to_owned(),
            |problem| t!("addons.stopped_problem", problem = &problem.message),
        ),
        Activity::Off => t!("addons.not_set_up").to_owned(),
    }
}

/// A line of words under a card's rows: the app's one message line (`panel::message`), a warning
/// when `is_warning`.
fn line(ui: &mut Ui, words: &str, is_warning: bool) {
    let tone = if is_warning { Tone::Warning } else { Tone::Neutral };
    panel::message(ui, words, tone, None);
}
