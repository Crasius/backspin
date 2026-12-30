//! The copies elsewhere of the clips a delete asks about (`super`, Clips with a copy elsewhere): one
//! [`Place`] for each place that keeps some, with how many its add-on lets go, how many stay and
//! why, and how many clips are only there.

use std::collections::BTreeMap;
use std::sync::Arc;

use bsp_i18n::t;
use bsp_store::library::ClipEntry;
use egui::Ui;
use ui_theme::theme::{self, tokens};
use ui_widgets::controls::toggles::checkbox;
use ui_widgets::layout::dialog;

use crate::logic::place;
use crate::ui::card::{Copies, DELETE_REMOTE, Offer};
use crate::ui::{AddonAsk, Page, View};

/// The user's ticks: whether the copies on a place, by its add-on, go too.
pub type Ticks = BTreeMap<String, bool>;

/// What one place keeps of the clips the delete asks about.
pub struct Place<'e> {
    addon: String,
    name: String,
    /// The clips whose copies its add-on deletes when asked.
    can_go: Vec<(&'e Arc<ClipEntry>, Offer)>,
    /// The copies it does not, and the first reason.
    stays: usize,
    why: Option<String>,
    /// The clips whose video is only there.
    only: usize,
    /// Whether every clip the delete asks about is only there: its box starts ticked.
    is_all: bool,
}

/// The places that keep a copy of `entries`, in the order the clips name them.
pub fn places<'e>(
    page: &Page<'_>,
    view: &View<'_>,
    entries: &[&'e Arc<ClipEntry>],
) -> Vec<Place<'e>> {
    let mut places: Vec<Place<'_>> = Vec::new();
    for entry in entries {
        let is_here = page.model.is_here(entry.id);
        let offers = view.copies.map(|copies| copies.offers(entry.id)).unwrap_or_default();
        let mut seen: Vec<&str> = Vec::new();
        for copy in &entry.sidecar.copies {
            let addon = copy.addon.as_str();
            if seen.contains(&addon) {
                continue;
            }
            seen.push(addon);
            let at = places.iter().position(|place| place.addon == addon).unwrap_or_else(|| {
                places.push(Place::new(addon, place::short(&copy.label)));
                places.len() - 1
            });
            let place = &mut places[at];
            let offer =
                offers.iter().find(|offer| offer.addon == addon && offer.action == DELETE_REMOTE);
            place.add(entry, offer, view.copies);
            place.only += usize::from(!is_here && copy.stands_for_video);
        }
    }
    for place in &mut places {
        place.is_all = place.only == entries.len();
    }
    places
}

impl<'e> Place<'e> {
    fn new(addon: &str, name: &str) -> Self {
        Self {
            addon: addon.to_owned(),
            name: name.to_owned(),
            can_go: Vec::new(),
            stays: 0,
            why: None,
            only: 0,
            is_all: false,
        }
    }

    /// Counts the copy of `clip`, whose delete is the add-on's `offer`.
    fn add(
        &mut self,
        clip: &'e Arc<ClipEntry>,
        offer: Option<&Offer>,
        copies: Option<&dyn Copies>,
    ) {
        match offer {
            Some(offer) if offer.disabled.is_none() => self.can_go.push((clip, offer.clone())),
            Some(offer) => self.keep(offer.disabled.clone()),
            None => {
                let has_answered =
                    copies.is_some_and(|copies| copies.answered(&self.addon, clip.id));
                self.keep((!has_answered).then(|| t!("delete.copy.no_answer").to_owned()));
            }
        }
    }

    fn keep(&mut self, why: Option<String>) {
        self.stays += 1;
        self.why = self.why.take().or(why);
    }

    /// The box of the copies that can go, what happens to them, and the copies that stay.
    pub fn show(&self, ui: &mut Ui, ticks: &mut Ticks) {
        let (place, count) = (&self.name, self.can_go.len());
        if count > 0 {
            let is_on = ticks.entry(self.addon.clone()).or_insert(self.is_all);
            ui.add_space(tokens::SPACE_M);
            checkbox(ui, is_on, &t!("delete.copy.also", count, place));
            if *is_on {
                let warning = theme::palette(ui.ctx()).warning;
                dialog::text_in(ui, &t!("delete.copy.gone", count, place), warning);
            } else if self.only > 0 && !self.is_all {
                dialog::text(ui, &t!("delete.copy.stays_only", count, place, only = self.only));
            } else {
                dialog::text(ui, &t!("delete.copy.stays", count, place));
            }
        }
        if self.stays > 0 {
            let words = match &self.why {
                Some(why) => t!("delete.copy.stays_why", count = self.stays, place, why),
                None => t!("delete.copy.stays", count = self.stays, place),
            };
            dialog::text(ui, &words);
        }
    }

    /// Whether every clip the delete asks about has its video only here.
    pub fn is_all(&self) -> bool {
        self.is_all
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// The deletes the user ticked: each copy first, then the clip here.
    pub fn asks(&self, ticks: &Ticks) -> Vec<AddonAsk> {
        if ticks.get(&self.addon) != Some(&true) {
            return Vec::new();
        }
        let ask = |(clip, offer): &(&Arc<ClipEntry>, Offer)| AddonAsk {
            then_delete: Some(Arc::clone(clip)),
            ..AddonAsk::of(clip.id, offer)
        };
        self.can_go.iter().map(ask).collect()
    }
}
