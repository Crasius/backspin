//! The places off this PC that keep copies of the clips, for Storage's "Where clips go"
//! (`ui_settings::Place`): every installed add-on with the `target` capability, by its name in
//! the order of the names, so no id is written here. The user reads of places, never of add-ons.
//!
//! - **The line of a place** ([`state`]) comes from its add-on's link first and from the status it
//!   pushed only while that link is ready: the link keeps the last status of an add-on that ended,
//!   and it says nothing about now. A place that is switched on but not installed any more is known
//!   by the label its copies carry.
//! - **A pick** ([`run`]) switches the place on and opens its page. A place that was on goes off
//!   only when every clip still plays without it ([`only_there`]); until the library read the
//!   clips, nothing goes off. A place that stays on also goes on taking clips, and the toast says
//!   so. Its uploads cannot rest instead: an add-on forgets its pause when it ends
//!   (`bsp_addon::message::ToAddon::Pause`), and the recorder starts it again, so a lasting rest
//!   would be a setting the user never sees. A place that is missing here goes off by the same
//!   rule, without a toast: one that stays keeps its line.
//! - The places are built while a settings page shows, in the app's logic, so the page and the
//!   sidebar's search draw what holds in that frame.

use bsp_addon::message::status::{Activity, Space, Status};
use bsp_i18n::{Text, language, t, text};
use bsp_model::addon::AddonId;
use bsp_model::units::ByteSize;
use bsp_store::library::ClipEntry;
use egui::Context;
use ui_settings::{Place, PlaceAsked, PlaceFix, PlaceState, PlaceTone, Standing};

use super::super::link::LinkState;
use super::settings_pages;
use crate::app::App;
use crate::app::actions::navigate;
use crate::app::nav::{Move, Page};

const NEW_STAY: Text = text!("places.new_stay");

/// Hands the settings their places while one of their pages shows (module doc).
pub fn follow(app: &mut App, ctx: &Context) {
    if app.history.current() != Page::Library {
        // The library takes its scans as it shows; here its clips are counted without it.
        let now = ctx.input(|input| input.time);
        app.library.take_news((&app.background, &mut app.toasts), now);
        let places = places(app);
        app.settings.set_places(places);
    }
}

pub fn places(app: &App) -> Vec<Place> {
    let switches = &app.settings.settings().addons;
    let mut places: Vec<Place> = Vec::new();
    for found in app.addons.listed() {
        let Ok(manifest) = &found.manifest else { continue };
        let Some(id) = AddonId::new(&manifest.id) else { continue };
        if manifest.targets().next().is_none() {
            continue;
        }
        let name = manifest.name_in(language().tag).to_owned();
        let standing = match (switches.enabled(&manifest.id), found.runs_here()) {
            (false, true) => Standing::Off,
            (false, false) => continue,
            (true, false) => Standing::Missing(cannot_run(&name)),
            (true, true) => {
                let link = app.addons.link(&manifest.id).map(|link| link.state());
                Standing::On(state(link.as_ref(), app.addons.status(&manifest.id).as_ref()))
            }
        };
        places.push(Place { id, name, standing });
    }
    places.sort_by(|a, b| a.name.cmp(&b.name));
    for id in switches.switched_on() {
        if places.iter().any(|place| place.id == *id) {
            continue;
        }
        let stored = app.addons_kept.storage.lines().iter().find(|stored| stored.addon == *id);
        let Some(name) = stored.map(|stored| stored.label.clone()) else { continue };
        let is_folder = |found: &bsp_store::addons::Discovered| {
            found.folder.file_name().is_some_and(|name| name == id.as_str())
        };
        let words = if app.addons.listed().iter().any(is_folder) {
            cannot_run(&name)
        } else {
            t!("places.not_installed", name = &name)
        };
        places.push(Place { id: id.clone(), name, standing: Standing::Missing(words) });
    }
    places
}

fn cannot_run(name: &str) -> String {
    t!("places.cannot_run", name = name)
}

/// What a place that is on does now, from its link and, while that is ready, its last status
/// (module doc).
fn state(link: Option<&LinkState>, status: Option<&Status>) -> PlaceState {
    let open = |tone, words| PlaceState { words, tone, fix: PlaceFix::Open };
    let ended = |words: &str| PlaceState {
        words: format!("{words} {NEW_STAY}"),
        tone: PlaceTone::Warning,
        fix: PlaceFix::StartAgain,
    };
    let starting = || open(PlaceTone::Quiet, t!("starting").to_owned());
    let status = match link {
        Some(LinkState::Ready) => match status {
            Some(status) => status,
            None => return starting(),
        },
        Some(LinkState::Connecting) => return starting(),
        Some(LinkState::Refused(_)) => return ended(t!("places.no_start")),
        Some(LinkState::Gone(_)) | None => return ended(t!("places.stopped")),
    };
    let with_used = |words: &str| match &status.space {
        Some(space) => t!("places.with_used", words = words, used = used_of(space)),
        None => words.to_owned(),
    };
    match status.activity {
        Activity::Stopped => {
            let why = status.last_problem.as_ref().map_or("", |problem| problem.message.as_str());
            let why = if why.is_empty() { t!("places.broken") } else { why };
            open(PlaceTone::Warning, format!("{} {NEW_STAY}", sentence(why)))
        }
        _ if status.space.is_some_and(|space| space.full) => {
            open(PlaceTone::Warning, format!("{} {NEW_STAY}", t!("places.full")))
        }
        Activity::Off => {
            let why = status.waits_for.as_deref().unwrap_or(t!("places.not_set_up"));
            open(PlaceTone::Quiet, format!("{} {NEW_STAY}", sentence(why)))
        }
        Activity::Paused => open(PlaceTone::Quiet, format!("{} {NEW_STAY}", t!("places.paused"))),
        Activity::Working => open(PlaceTone::Quiet, with_used(t!("places.copying"))),
        Activity::Waiting => match (&status.waits_for, status.failed.len(), status.waiting) {
            (Some(why), ..) => open(PlaceTone::Quiet, with_used(&sentence(why))),
            (None, 0, 0) => open(PlaceTone::Good, with_used(t!("places.up_to_date"))),
            (None, 0, waiting) => {
                open(PlaceTone::Quiet, with_used(&t!("places.waiting", count = waiting)))
            }
            (None, failed, _) => {
                open(PlaceTone::Warning, with_used(&t!("places.failed", count = failed)))
            }
        },
    }
}

/// An add-on's words as a sentence more words can follow.
fn sentence(words: &str) -> String {
    let words = words.trim();
    if words.ends_with(['.', '!', '?']) { words.to_owned() } else { format!("{words}.") }
}

/// "120 GB of 250 GB".
pub fn used_of(space: &Space) -> String {
    t!("places.used_of", used = size(space.used), limit = size(space.limit))
}

/// A size as the app says it, without a decimal that is zero, and from 1,000 GB in TB as the
/// plans of a storage are named: "120 GB", "120.4 GB", "1 TB".
pub fn size(bytes: u64) -> String {
    const TB: u64 = 1_000_000_000_000;
    let (shown, is_tb) = if bytes >= TB { (bytes / 1000, true) } else { (bytes, false) };
    let whole = format!("{}0\u{a0}", language().decimal);
    let words = ByteSize::from_bytes(shown).to_string().replacen(&whole, "\u{a0}", 1);
    if is_tb { words.replace("GB", "TB") } else { words }
}

/// Carries out what the user asked of the places (module doc).
pub fn run(app: &mut App, ctx: &Context, asked: PlaceAsked) {
    match asked {
        PlaceAsked::Pick(place) => pick(app, ctx, place),
        PlaceAsked::Open(id) => {
            open(app, ctx, id.as_str());
        }
        PlaceAsked::StartAgain(id) => app.addons.restart(id.as_str()),
    }
}

/// Opens the page the add-on `id` brings into the settings; whether it brings one.
pub fn open(app: &mut App, ctx: &Context, id: &str) -> bool {
    let at = app.addons.listed().iter().position(|found| found.id() == Some(id));
    let pages = settings_pages(&app.addons);
    let Some(at) = at.filter(|at| pages.iter().any(|(place, ..)| place == at)) else {
        return false;
    };
    app.settings_query.clear();
    navigate(app, ctx, Move::Open(Page::Addon(at)));
    true
}

/// The page with "Move clips" while the settings' search finds it.
pub fn found_move(app: &App) -> Option<Page> {
    app.settings.finds_move(&app.settings_query).then(|| page_with_clips(app))
}

/// The page with "Move clips": that of the add-on that holds the most clips, else the Add-ons
/// page.
pub fn page_with_clips(app: &App) -> Page {
    let id = app.addons_kept.storage.fullest();
    let is_its = |at: &usize| {
        app.addons.listed().get(*at).and_then(|found| found.id()) == id.map(AddonId::as_str)
    };
    let pages = settings_pages(&app.addons);
    let at = pages.into_iter().map(|(at, ..)| at).find(|at| id.is_some() && is_its(at));
    at.map_or(Page::Addons, Page::Addon)
}

fn pick(app: &mut App, ctx: &Context, picked: Option<AddonId>) {
    let now = ctx.input(|input| input.time);
    let places = places(app);
    let is_on = |place: &&Place| matches!(place.standing, Standing::On(_));
    let on: Vec<&Place> = places.iter().filter(is_on).collect();
    let mut stay: Vec<AddonId> = on.iter().map(|place| place.id.clone()).collect();
    for place in on.iter().filter(|place| Some(&place.id) != picked.as_ref()) {
        let why = if app.library.is_loading() {
            Some(t!("places.still_reading").to_owned())
        } else {
            let others: Vec<&AddonId> = stay.iter().filter(|id| **id != place.id).collect();
            let is_here = |entry: &ClipEntry| app.library.is_here(entry.id);
            match only_there(app.library.entries(), is_here, (&place.id, &others)) {
                0 => None,
                clips => Some(t!("places.only_there", count = clips)),
            }
        };
        if let Some(why) = why {
            let name = &place.name;
            app.toasts.info(now, t!("places.stays_on", name = name, why = why));
        } else {
            stay.retain(|id| *id != place.id);
            app.settings.set_addon(place.id.clone(), false, now);
        }
    }
    let is_missing = |place: &&Place| matches!(place.standing, Standing::Missing(_));
    for place in places.iter().filter(is_missing) {
        let others: Vec<&AddonId> = stay.iter().collect();
        let is_here = |entry: &ClipEntry| app.library.is_here(entry.id);
        let alone = only_there(app.library.entries(), is_here, (&place.id, &others));
        if alone == 0 && !app.library.is_loading() {
            app.settings.set_addon(place.id.clone(), false, now);
        }
    }
    if let Some(id) = &picked {
        app.settings.set_addon(id.clone(), true, now);
    }
    // Its page needs its link, so the host follows the switches in this frame.
    app.follow_addons();
    if let Some(id) = picked {
        open(app, ctx, id.as_str());
    }
}

/// How many of `entries` would not play any more without the add-on `id`: their video is not on
/// this PC, `id` holds a copy, and none of `others` holds one that stands for the clip and plays.
fn only_there(
    entries: &[ClipEntry],
    is_here: impl Fn(&ClipEntry) -> bool,
    (id, others): (&AddonId, &[&AddonId]),
) -> usize {
    let needs = |entry: &&ClipEntry| {
        let copies = &entry.sidecar.copies;
        let held = copies.iter().any(|c| c.addon == *id && (c.stands_for_video || c.plays));
        let elsewhere =
            copies.iter().any(|c| c.stands_for_video && c.plays && others.contains(&&c.addon));
        !is_here(entry) && held && !elsewhere
    };
    entries.iter().filter(needs).count()
}

#[cfg(test)]
mod tests {
    use bsp_addon::message::status::{FailedClip, Problem};

    use super::*;

    const GB: u64 = 1_000_000_000;

    fn words(link: &LinkState, status: Option<&Status>) -> (String, PlaceTone, PlaceFix) {
        let state = state(Some(link), status);
        (state.words.replace('\u{a0}', " "), state.tone, state.fix)
    }

    #[test]
    fn a_places_line_says_what_its_status_means_for_the_clips() {
        let space = |full| Some(Space { used: 120 * GB, limit: 250 * GB, full });
        let waiting = |waits_for: Option<&str>, space| Status {
            activity: Activity::Waiting,
            waits_for: waits_for.map(str::to_owned),
            space,
            ..Status::default()
        };
        let failed = FailedClip { clip: "1".to_owned(), reason: String::new(), retry_after: 0 };
        let problem = Problem { at: 0, message: "The bucket refused the key".to_owned() };
        let (good, quiet, warning) = (PlaceTone::Good, PlaceTone::Quiet, PlaceTone::Warning);
        let cases = [
            (waiting(None, space(false)), "Up to date. 120 GB of 250 GB used.", good),
            (waiting(None, None), "Up to date.", good),
            (waiting(Some("A game is running."), None), "A game is running.", quiet),
            (
                waiting(None, space(true)),
                "Your storage is full. New clips stay on this PC.",
                warning,
            ),
            (Status { waiting: 3, ..waiting(None, None) }, "3 clips wait.", quiet),
            (
                Status { failed: vec![failed], ..waiting(None, None) },
                "1 clip was not copied.",
                warning,
            ),
            (
                Status { activity: Activity::Paused, ..Status::default() },
                "Paused. New clips stay on this PC.",
                quiet,
            ),
            (Status::default(), "Nothing is set up yet. New clips stay on this PC.", quiet),
            (
                Status {
                    activity: Activity::Stopped,
                    last_problem: Some(problem),
                    ..Status::default()
                },
                "The bucket refused the key. New clips stay on this PC.",
                warning,
            ),
        ];
        for (status, said, tone) in cases {
            let expected = (said.to_owned(), tone, PlaceFix::Open);
            assert_eq!(words(&LinkState::Ready, Some(&status)), expected);
        }
    }

    /// The link keeps the last status of an add-on that ended: the line never repeats it.
    #[test]
    fn a_place_that_ended_never_shows_its_last_status() {
        let last = Status { activity: Activity::Waiting, ..Status::default() };
        for (link, said) in [
            (LinkState::Gone("killed".into()), "It stopped. New clips stay on this PC."),
            (LinkState::Refused("no".into()), "It did not start. New clips stay on this PC."),
        ] {
            let expected = (said.to_owned(), PlaceTone::Warning, PlaceFix::StartAgain);
            assert_eq!(words(&link, Some(&last)), expected);
        }
        let (starting, ..) = words(&LinkState::Connecting, Some(&last));
        assert_eq!(starting, "Starting\u{2026}");
    }

    #[test]
    fn a_size_drops_a_zero_decimal_and_reads_in_tb_from_a_thousand_gb() {
        let sizes = [0, 120 * GB, 120_400_000_000, 999 * GB, 1_000 * GB, 1_500 * GB];
        let said = sizes.map(|bytes| size(bytes).replace('\u{a0}', " "));
        assert_eq!(said, ["0 B", "120 GB", "120.4 GB", "999 GB", "1 TB", "1.5 TB"]);
    }
}
