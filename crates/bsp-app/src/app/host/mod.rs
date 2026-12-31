//! The add-ons in the app: the one [`Places`] every page asks, the line to the add-on host, and
//! the app's own surfaces around them.
//!
//! No add-on code runs here, and nothing here waits: a page asks a place in the frame it draws
//! ([`ui_view::places`]) and gets what the add-on showed last.
//!
//! - `line`: the way to `Backspin Host.exe`, started when the first message goes to it, and what
//!   pages showed last.
//! - [`manage`]: the Add-ons page.
//! - [`pages`]: an add-on's page in the navigation and in the settings. [`games`]: its part of a
//!   game's page, and the games add-ons bring.
//! - [`pictures`]: the pictures add-ons show; [`parts`]: the app's own clips inside their views, and
//!   [`players`] those that play there.
//! - [`asks`]: what an add-on asks the user or the app for: a question, a secret, a page to open.
//!   `sheets`: what it opens over the app, a dialog of its own or a stage.
//! - [`jobs`]: the work of add-ons the user can watch, in the corner where exports are.
//! - [`commands`]: the command search (Ctrl+K). [`keys`]: the add-ons' keys.
//! - [`first`]: what add-ons ask at the first start.

pub mod asks;
pub mod commands;
#[cfg(test)]
pub mod fake;
pub mod first;
pub mod games;
pub mod jobs;
pub mod keys;
pub mod line;
pub mod manage;
pub mod pages;
pub mod parts;
pub mod pictures;
pub mod players;
pub mod saved;
pub mod sheets;
mod storages;

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use backspin_contract::link::{About, ToHost};
use backspin_contract::package::SettingValue;
use backspin_contract::place::Place;
use bsp_i18n::language;
use bsp_model::ids::ClipId;
use bsp_store::packages::arriving::is_unfinished;
use bsp_store::{AppPaths, packages};
use egui::Context;
use ui_theme::theme::{icons, look};
use ui_view::{Added, Around, For, Kept, Looks, Places};

use self::games::brought::{self, Brought};
use self::line::{Line, State, kept, pipe};
use self::manage::list::Asked;
use self::manage::values::{self, Changed, Whose};
use self::manage::{arrivals, others, uninstall};
use super::App;
use super::nav::{Move, Page};
use super::retention;
use crate::platform;

/// What the app needs from outside for its add-ons (`super::parts`).
pub struct HostParts {
    /// Makes the way to the host; it gets what wakes the window.
    pub line: Box<dyn FnOnce(Wake) -> Box<dyn Line>>,
    pub kept: Box<dyn Kept>,
    /// Whether an add-on is on, so the host is needed from the first frame.
    pub starts: bool,
    /// The folder of the programs, whose packages bring games; none where the games are a test's.
    pub programs: Option<PathBuf>,
    /// Opens the setup that installed Backspin, which adds and removes our add-ons; none where no
    /// setup did, as in the portable folder.
    pub setup: Option<OpensSetup>,
}

pub type OpensSetup = Box<dyn Fn() -> io::Result<()>>;

/// Asks for a frame, from any thread.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

impl HostParts {
    /// The host beside the app.
    pub fn beside_app(paths: &AppPaths) -> Self {
        let exe = std::env::current_exe().unwrap_or_default();
        Self::in_folder(paths, exe.parent().unwrap_or(Path::new("")).to_path_buf())
    }

    /// The host in the folder `programs`, over the user's pipe, needed at once when an add-on is
    /// on, or on its way since before the PC went down: only the host brings it back. What the views
    /// showed last lies in the cache under `paths`.
    pub fn in_folder(paths: &AppPaths, programs: PathBuf) -> Self {
        let starts = is_unfinished(paths)
            || packages::switched_on(paths, &programs).iter().any(|own| own.package.has_code);
        let views = paths.addon_views_dir();
        let folder = programs.clone();
        let line: Box<dyn FnOnce(Wake) -> Box<dyn Line>> = match bsp_ipc::host_pipe_name() {
            Ok(name) => Box::new(move |wake| {
                let host = programs.join(bsp_model::exe::HOST);
                let start = Box::new(move || platform::start_recorder(&host));
                Box::new(pipe::Pipe::new(name, start, wake))
            }),
            Err(_) => Box::new(|_| Box::new(line::NoLine)),
        };
        let setup = Some(folder.join(bsp_model::exe::SETUP)).filter(|exe| exe.is_file());
        let setup = setup.map(|exe| Box::new(move || platform::open_setup(&exe)) as OpensSetup);
        let kept = Box::new(kept::Folder::open(views));
        Self { line, kept, starts, programs: Some(folder), setup }
    }

    /// No host and no add-on.
    pub fn none() -> Self {
        Self {
            line: Box::new(|_| Box::new(line::NoLine)),
            kept: Box::new(kept::Nothing),
            starts: false,
            programs: None,
            setup: None,
        }
    }
}

/// A piece of an add-on that has a page, by its place in [`Host::name_of`]: a [`Page`] of the
/// history stays a plain number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Slot(u16);

#[cfg(test)]
impl Slot {
    /// The slot of the `at`th piece, for a test without a host.
    pub const fn nth(at: u16) -> Self {
        Self(at)
    }
}

/// The add-ons as the shell holds them.
pub struct Host {
    pub places: Places,
    line: line::Shared,
    /// Add-on and contribution of every page that was opened. None is taken out, so there are at
    /// most as many as the installed add-ons have pages.
    names: Vec<(String, String)>,
    pub asks: asks::Asks,
    pub switches: others::Switches,
    pub uninstalls: uninstall::Uninstalls,
    pub arrivals: arrivals::Arrivals,
    /// [`HostParts::setup`].
    pub setup: Option<OpensSetup>,
    pub commands: commands::Commands,
    pub first: first::First,
    pub drafts: ui_view::form::Drafts,
    /// The looks they bring, and the one the app wears.
    pub looks: Looks,
    /// The games they bring.
    pub brought: Brought,
    /// Whether the line stood in the last pass.
    was_up: bool,
    /// The language the host was told.
    told: Option<&'static str>,
    /// The day of the last pass.
    day: Option<ui_library::logic::words::Day>,
    keys: keys::Keys,
}

impl Host {
    pub fn new(parts: HostParts, ctx: &Context, is_first_start: bool) -> Self {
        // For a request at once egui draws two frames, and an answer needs one: `follow` asks for the next
        // where something has to settle.
        const ONE_FRAME: Duration = Duration::from_nanos(1);
        let ctx = ctx.clone();
        let wake = Arc::new(move || ctx.request_repaint_after(ONE_FRAME));
        let line = line::Shared::new((parts.line)(wake));
        if parts.starts {
            line.start();
        }
        Self {
            places: Places::new(Box::new(line.clone()), parts.kept),
            line,
            names: Vec::new(),
            asks: asks::Asks::default(),
            switches: others::Switches::default(),
            uninstalls: uninstall::Uninstalls::default(),
            arrivals: arrivals::Arrivals::default(),
            setup: parts.setup,
            commands: commands::Commands::default(),
            first: first::First::new(is_first_start),
            drafts: ui_view::form::Drafts::default(),
            looks: Looks::default(),
            brought: Brought::new(parts.programs),
            was_up: false,
            told: None,
            day: None,
            keys: keys::Keys::default(),
        }
    }

    /// Whether a question or a dialog of an add-on stands over the page.
    pub fn is_asking(&self) -> bool {
        self.asks.is_open()
            || self.switches.is_asking()
            || self.uninstalls.is_asking()
            || self.arrivals.is_asking()
    }

    /// How the line to the host stands.
    pub fn state(&self) -> State {
        self.line.state()
    }

    /// Makes sure the host runs, for a page that needs the whole list.
    pub fn start(&self) {
        self.line.start();
    }

    /// The slot of an add-on's piece; an empty `contribution` is the add-on itself.
    pub fn slot(&mut self, addon: &str, contribution: &str) -> Slot {
        let is_it = |name: &(String, String)| name.0 == addon && name.1 == contribution;
        let at = self.names.iter().position(is_it).unwrap_or_else(|| {
            self.names.push((addon.to_owned(), contribution.to_owned()));
            self.names.len() - 1
        });
        Slot(u16::try_from(at).unwrap_or(u16::MAX))
    }

    /// How many pieces have a slot.
    #[cfg(test)]
    pub fn slots(&self) -> usize {
        self.names.len()
    }

    /// The add-on and the contribution of a slot.
    pub fn name_of(&self, slot: Slot) -> (&str, &str) {
        self.names
            .get(usize::from(slot.0))
            .map_or(("", ""), |(addon, contribution)| (addon.as_str(), contribution.as_str()))
    }

    /// Tells the host which clips the app changed itself.
    pub fn clips_changed(&self, clips: &[ClipId]) {
        if self.places.is_known() {
            let clips = clips.iter().map(|clip| contract_id(*clip)).collect();
            self.places.send(ToHost::ClipsChanged(clips));
        }
    }
}

/// A clip's id as the contract writes it.
pub fn contract_id(clip: ClipId) -> backspin_contract::clip::ClipId {
    clip.to_string().parse().unwrap_or_default()
}

/// The library's id of a clip an add-on named.
pub fn library_id(clip: backspin_contract::clip::ClipId) -> Option<ClipId> {
    clip.to_string().parse().ok()
}

/// Whether the settings of the add-on of `slot` have no page any more: it is off, or gone.
fn is_without_form(host: &Host, slot: Slot) -> bool {
    let (id, _) = host.name_of(slot);
    let addons = host.places.addons();
    host.places.is_known()
        && !addons.iter().any(|addon| addon.package.id == id && values::has_form(addon))
}

/// Every pass, also while the window is minimized: what the host sent, and what follows from it.
pub fn follow(app: &mut App, ctx: &Context) {
    let is_new = app.host.places.begin_frame();
    if is_new {
        ctx.request_repaint();
    }
    for (addon, name) in app.host.places.take_changed_pictures() {
        app.pictures.kept(&addon, &name);
    }
    pictures::follow(app, ctx, is_new);
    brought::follow(app, ctx, is_new);
    storages::follow(app);
    if app.host.looks.follow(&app.host.places) {
        dress(app, ctx);
    }
    rest(app);
    let state = app.host.state();
    let line = match state {
        State::Up(line) => Some(line),
        _ => None,
    };
    let is_up = line.is_some();
    let around = Around {
        game_runs: retention::game_may_run(&app.link),
        is_host_gone: matches!(state, State::Starting | State::Down(_)),
    };
    if app.host.places.stand_in(around) {
        ctx.request_repaint();
    }
    if std::mem::replace(&mut app.host.was_up, is_up) && !is_up {
        app.host.places.forget_host();
    }
    app.players.end_runs(&app.host.places);
    if app.host.places.take_host_gone() {
        app.host.asks.forget();
        app.host.uninstalls.forget();
        app.host.arrivals.forget();
        app.exports.forget_host();
    }
    brought::tell_of_host(app, line);
    let tag = language().tag;
    if !is_up {
        // The next host is told again.
        app.host.told = None;
    } else if app.host.places.is_known() && app.host.told != Some(tag) {
        app.host.told = Some(tag);
        app.host.places.send(ToHost::Language(tag.to_owned()));
    }
    let today = app.library.today();
    if app.host.day.replace(today).is_some_and(|before| before != today) {
        app.host.places.send(ToHost::Day);
    }
    if let Some(clips) = app.host.places.take_changed_clips() {
        app.pictures.clips_changed(&clips);
        let clips: Option<Vec<ClipId>> = clips.into_iter().map(library_id).collect();
        app.library.read_again(&clips.unwrap_or_default(), &app.background);
    }
    keys::follow(app, is_new);
    asks::follow(app, ctx);
    let now = ctx.input(|input| input.time);
    uninstall::follow(app, now);
    arrivals::follow(app, now);
    jobs::follow(app);
    first::follow(app);
    // The page of an add-on that was switched off is gone.
    let home = match app.history.current() {
        Page::Own(slot) if pages::is_gone(&app.host, slot) => Page::Library,
        Page::OneAddon(slot) if is_without_form(&app.host, slot) => Page::Addons,
        _ => return,
    };
    super::actions::navigate(app, ctx, Move::Open(home));
}

/// Lets go of the host while no add-on is on and no page or first start asks for one: a Backspin
/// that only records runs no program but the recorder and itself.
fn rest(app: &App) {
    let places = &app.host.places;
    let is_asked = match app.history.current() {
        Page::Addons | Page::OneAddon(_) | Page::OwnSettings(_) => true,
        _ => app.host.first.is_open(),
    };
    let is_needed = is_asked
        || !places.is_known()
        || places.is_switching()
        || places.addons().iter().any(|addon| addon.is_on);
    if !is_needed && matches!(app.host.state(), State::Up(_)) {
        app.host.line.rest();
    }
}

/// Puts the look the user picked on, tells the settings which there are, and keeps the choice.
pub fn dress(app: &mut App, ctx: &Context) {
    let looks = &app.host.looks;
    look::wear(ctx, looks.worn());
    app.ui_state.look = looks.choice().cloned();
    let names = looks.offered().iter().map(|offered| offered.name.clone()).collect();
    app.settings.added().set_looks(ui_settings::Looks { names, worn: looks.worn_at() });
    ctx.request_repaint();
}

/// What stands over every page: an add-on's dialogs and questions, and the command search. The
/// first start has none of them: they wait until it is through.
pub fn show_over(app: &mut App, ctx: &Context) {
    if !app.host.first.is_open() {
        asks::show(app, ctx);
        others::show(app, ctx);
        uninstall::show(app, ctx);
        arrivals::show(app, ctx);
        commands::show(app, ctx);
    }
}

/// The icon a piece names, when the app has it.
pub fn own_icon(added: &Added) -> Option<icons::Icon> {
    added.contribution.icon.as_ref().and_then(|icon| icons::Icon::named(&icon.0))
}

/// The page the settings of the add-on `id` have: the one it brings, or the app's form of what it
/// names ([`values::has_form`]). None while it is off.
pub fn page_of(host: &mut Host, id: &str) -> Option<Page> {
    let own = host.places.at(&Place::Settings, None).into_iter().find(|added| added.addon == id);
    if let Some(added) = own.filter(|added| host.places.stands(added, &About::None)) {
        return Some(Page::OwnSettings(host.slot(id, &added.contribution.id)));
    }
    let addons = host.places.addons();
    let has_form = addons.iter().any(|own| own.package.id == id && values::has_form(own));
    has_form.then(|| Page::OneAddon(host.slot(id, "")))
}

/// Saves `value` for the setting `whose` names; none lets the value under it hold again.
fn save(host: &Host, whose: Whose, value: Option<SettingValue>) {
    let whom = whose.game.as_deref().map_or(For::All, For::Game);
    host.places.save_settings(&whose.addon, whom, &[(whose.key, value)].into());
}

/// Carries out what the user asked on the Add-ons page or an add-on's.
pub fn run(app: &mut App, ctx: &Context, asked: Asked) {
    match asked {
        Asked::Open(page) => super::actions::navigate(app, ctx, Move::Open(page)),
        Asked::Switch(id, is_on) => others::switch(app, ctx, &id, is_on),
        Asked::Restart(addon) => {
            // A storage's engine is reached by a line of its own.
            if let Some(own) = app.addons.storages().iter().find(|own| own.addon == addon) {
                app.addons.restart(own.id.as_str());
            }
            app.host.places.send(ToHost::Reload { addon });
        }
        Asked::StartHost => app.host.start(),
        Asked::Uninstall(addon) => uninstall::ask(app, &addon),
        Asked::InstallFile => arrivals::pick(app, ctx),
        Asked::AddOrRemove => arrivals::open_setup(app, ctx),
        Asked::Values(Changed::Value(whose, value)) => save(&app.host, whose, value),
        Asked::Values(Changed::Secret(addon, name, value)) => {
            app.host.places.keep_secrets(&addon, vec![(name, value)]);
        }
        Asked::Values(Changed::Folder(whose)) => asks::pick_for(app, ctx, whose),
    }
    ctx.request_repaint();
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use egui::{RawInput, ViewportId};

    use super::*;

    /// Regression: each answer had two passes drawn, and the stretches of the layers over a clip that plays
    /// bring some eight a second.
    #[test]
    fn a_word_of_the_add_on_host_has_the_page_drawn_once() {
        let (ctx, wakes) = (Context::default(), Rc::new(RefCell::new(None::<Wake>)));
        let parts = fake::FakeHost::default().parts();
        let (line, keeps) = (parts.line, Rc::clone(&wakes));
        let line = Box::new(move |wake: Wake| {
            *keeps.borrow_mut() = Some(Arc::clone(&wake));
            line(wake)
        });
        let _host = Host::new(HostParts { line, ..parts }, &ctx, false);
        let is_drawn_again = || {
            let mut output = ctx.run_ui(RawInput::default(), |_| {});
            output.textures_delta.clear();
            output.viewport_output[&ViewportId::ROOT].repaint_delay < Duration::MAX
        };
        while is_drawn_again() {}
        (wakes.borrow().as_ref().expect("the line has it"))();
        assert!(ctx.has_requested_repaint());
        assert!(!is_drawn_again(), "one pass takes what it said");
    }
}
