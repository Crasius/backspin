//! `backspin dev`: every save builds the add-on, and the running Backspin has it a moment later.
//!
//! A change is an event of the file system, never a look every so often. What is saved while a
//! build runs starts the next one. When Backspin does not run, the package waits in the user's
//! add-ons, and the next save finds a Backspin that was started since.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use backspin_contract::CONTRACT;
use backspin_contract::link::{AddonState, Condition, FromHost, ToHost, Who};
use backspin_contract::message::Level;
use backspin_contract::package::COMPILED_FILE;
use backspin_contract::package::Setup;
use bsp_ipc::PipeEvent;
use bsp_ipc::host::{HostClient, host_pipe_name};
use bsp_store::AppPaths;
use bsp_wasm::Engine;
use notify::{Event, EventKind, RecursiveMode, Watcher};

use crate::build::{self, Speed};
use crate::pack::{self, Made};
use crate::project::{self, Project};
use crate::{Result, complain, say};

/// An editor saves in several steps; what comes this soon after the first belongs to it.
const ONE_SAVE: Duration = Duration::from_millis(60);
/// How long the host may take to say who it is.
const HELLO: Duration = Duration::from_secs(5);

pub(crate) fn dev(names: &[String]) -> Result {
    let projects = project::find(names, false)?;
    let [own] = &projects[..] else {
        return Err("`dev` works on one add-on at a time".to_owned());
    };
    let (told, saves) = channel();
    let _watcher = watch(own, told)?;
    let engine = Engine::new().map_err(|error| error.to_string())?;
    let mut backspin = Backspin::new(&own.package.id)?;
    let mut last = Vec::new();
    say(format!("{} is built on every save. Ctrl+C ends it.", own.package.name));
    loop {
        match round(&engine, names, &mut last, &mut backspin) {
            Ok(()) => {}
            Err(error) => complain(error),
        }
        if !next_save(&saves) {
            return Ok(());
        }
    }
}

/// Builds it, and hands it over when something came of it.
fn round(engine: &Engine, names: &[String], last: &mut Vec<u8>, to: &mut Backspin) -> Result {
    // The manifest may be what was saved.
    let projects = project::find(names, false)?;
    let own = projects.first().ok_or("the add-on is gone")?.sound()?;
    build::modules(&[own], Speed::Soon)?;
    let made = pack::make(engine, own, build::module_of(own, Speed::Soon)?.as_deref())?;
    let print = made.print();
    if *last == print && to.is_there() {
        return Ok(());
    }
    to.takes(&made)?;
    *last = print;
    Ok(())
}

/// Tells about every save in the add-on's workspace: what several add-ons share counts too.
fn watch(own: &Project, told: Sender<()>) -> Result<impl Watcher> {
    let (root, target) = match &own.code {
        Some(code) => (code.root.clone(), code.target.clone()),
        None => (own.folder.clone(), own.folder.join("target")),
    };
    let is_source = move |path: &PathBuf| !path.starts_with(&target);
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<Event>| {
        let Ok(event) = event else { return };
        if !matches!(event.kind, EventKind::Access(_)) && event.paths.iter().any(&is_source) {
            // The loop has ended when nobody listens.
            let _ended = told.send(());
        }
    })
    .map_err(|error| error.to_string())?;
    watcher.watch(&root, RecursiveMode::Recursive).map_err(|error| error.to_string())?;
    Ok(watcher)
}

/// Waits for the next save, and takes all that belongs to it.
fn next_save(saves: &Receiver<()>) -> bool {
    if saves.recv().is_err() {
        return false;
    }
    while saves.recv_timeout(ONE_SAVE).is_ok() {}
    true
}

/// The Backspin that runs, or the one that will.
struct Backspin {
    id: String,
    pipe: String,
    paths: AppPaths,
    host: Option<HostClient>,
    known: Arc<Mutex<HashMap<String, AddonState>>>,
}

impl Backspin {
    fn new(id: &str) -> Result<Self> {
        let pipe = host_pipe_name().map_err(|error| error.to_string())?;
        let paths = AppPaths::for_user().map_err(|error| error.to_string())?;
        Ok(Self { id: id.to_owned(), pipe, paths, host: None, known: Arc::default() })
    }

    fn is_there(&self) -> bool {
        self.host.as_ref().is_some_and(HostClient::is_connected)
    }

    /// The running Backspin has the package from now on.
    fn takes(&mut self, made: &Made) -> Result {
        self.meet();
        let Some(host) = self.host.as_ref().filter(|host| host.is_connected()) else {
            let folder = self.paths.user_packages_dir().join(&self.id);
            tell_gone(pack::read(&folder).as_ref(), made);
            made.write_whole(&folder, None)?;
            say("Built. Backspin does not run; start it, and switch the add-on on under Add-ons.");
            return Ok(());
        };
        let known =
            self.known.lock().unwrap_or_else(PoisonError::into_inner).get(&self.id).cloned();
        tell_gone(known.as_ref().map(|own| &own.package.setup), made);
        let send = |message: &ToHost| host.send(message).map_err(|error| error.to_string());
        let addon = self.id.clone();
        match &known {
            // Ours lies beside the programs, and only there.
            Some(own) if own.is_ours => {
                let folder = Path::new(&own.folder);
                put_aside(&folder.join(COMPILED_FILE));
                made.write_into(folder).map_err(|error| format!("{}: {error}", own.folder))?;
                send(&ToHost::Reload { addon: addon.clone() })?;
            }
            _ => {
                let staged = std::env::temp_dir().join("backspin-dev").join(&addon);
                made.write_whole(&staged, None)?;
                send(&ToHost::Install { path: staged.display().to_string() })?;
            }
        }
        if !known.is_some_and(|own| own.is_on) {
            send(&ToHost::Switch { addon, is_on: true })?;
        }
        say("Built, and in Backspin.");
        Ok(())
    }

    /// Connects when nobody is there; that no Backspin runs is no error.
    fn meet(&mut self) {
        if self.is_there() {
            return;
        }
        let (told, welcome) = channel();
        let (known, id) = (Arc::clone(&self.known), self.id.clone());
        let hears = move |event| match event {
            PipeEvent::Notice(notice) => hear(notice, &id, &known, &told),
            PipeEvent::Disconnected(_) => say("Backspin has ended."),
        };
        self.host = HostClient::connect(&self.pipe, hears).ok();
        let Some(host) = &self.host else { return };
        let hello = ToHost::Hello { who: Who::Tool, contract: CONTRACT };
        if host.send(&hello).is_err() || welcome.recv_timeout(HELLO).is_err() {
            self.host = None;
        }
    }
}

/// Says what the package before had and this one has no more.
fn tell_gone(before: Option<&Setup>, made: &Made) {
    before.iter().flat_map(|before| pack::gone(before, &made.package.setup)).for_each(say);
}

/// What the author sees of what the host says.
fn hear(
    notice: FromHost,
    id: &str,
    known: &Mutex<HashMap<String, AddonState>>,
    welcomed: &Sender<()>,
) {
    let (is_welcome, addons) = match notice {
        FromHost::Welcome { addons, .. } => (true, addons),
        FromHost::Addons(addons) => (false, addons),
        FromHost::Log { addon, level, text } if addon == id => {
            return say(format!("  {}{text}", mark(level)));
        }
        FromHost::Failed { addon, what, text, detail } if addon == id || addon.is_empty() => {
            // The whole of it begins with the words the user read.
            let all = if detail.is_empty() { text } else { detail };
            return complain(format!("{what}: {all}"));
        }
        _ => return,
    };
    let addons: HashMap<_, _> =
        addons.into_iter().map(|own| (own.package.id.clone(), own)).collect();
    let mut known = known.lock().unwrap_or_else(PoisonError::into_inner);
    let before = known.get(id).map(|own| own.condition.clone());
    if let Some(own) = addons.get(id).filter(|own| Some(&own.condition) != before.as_ref()) {
        match &own.condition {
            Condition::Stopped(why) | Condition::Paused(why) | Condition::Cannot(why) => {
                complain(why);
            }
            Condition::Resting | Condition::Working => {}
        }
    }
    *known = addons;
    if is_welcome {
        // Nobody waits for a second one.
        let _nobody = welcomed.send(());
    }
}

fn mark(level: Level) -> &'static str {
    match level {
        Level::Error => "error: ",
        Level::Warning => "warning: ",
        _ => "",
    }
}

/// A compiled module that runs is mapped: Windows lets it be renamed, not replaced. The host makes
/// a new one of the new module by itself.
fn put_aside(compiled: &Path) {
    let aside = (0..100).map(|number| compiled.with_extension(format!("old{number}")));
    for aside in aside {
        // One that still runs stays until the next time.
        let _runs = fs::remove_file(&aside);
        if !aside.exists() {
            let _none = fs::rename(compiled, &aside);
            return;
        }
    }
}
