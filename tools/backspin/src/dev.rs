//! `backspin dev`: every save builds the add-on, and the running Backspin has it a moment later.
//!
//! A change is an event of the file system, never a look every so often. What is saved while a
//! build runs starts the next one. When Backspin does not run, the package waits in the user's
//! add-ons, and the next save finds a Backspin that was started since.

use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use backspin_contract::CONTRACT;
use backspin_contract::link::{AddonState, Agreed, Condition, FromHost, SPEAKS, ToHost, Who};
use backspin_contract::message::Level;
use backspin_contract::package::COMPILED_FILE;
use backspin_contract::package::Setup;
use bsp_ipc::PipeEvent;
use bsp_ipc::host::{HostClient, host_pipe_name};
use bsp_store::AppPaths;
use bsp_store::packages::{self, proof};
use bsp_wasm::Engine;

use crate::build::{self, Speed};
use crate::others;
use crate::pack::{self, Made};
use crate::project;
use crate::saves::Saves;
use crate::{Result, complain, say};

/// How long the host may take to say who it is.
const HELLO: Duration = Duration::from_secs(5);

pub(crate) fn dev(names: &[String]) -> Result {
    let projects = project::find(names, false)?;
    let [own] = &projects[..] else {
        return Err("`dev` works on one add-on at a time".to_owned());
    };
    let mut saves = Saves::of(&[own.watched()])?;
    let engine = Engine::new().map_err(|error| error.to_string())?;
    let mut backspin = Backspin::new(&own.package.id)?;
    let mut last = Vec::new();
    say(format!("{} is built on every save. Ctrl+C ends it.", own.package.name));
    loop {
        match round(&engine, names, &mut last, &mut backspin) {
            Ok(()) => {}
            Err(error) => complain(error),
        }
        if saves.next().is_none() {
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
            tell_changes(pack::read(&folder).as_ref(), made);
            made.write_whole(&folder, None)?;
            say("Built. Backspin does not run; start it, and switch the add-on on under Add-ons.");
            return Ok(());
        };
        let known =
            self.known.lock().unwrap_or_else(PoisonError::into_inner).get(&self.id).cloned();
        tell_changes(known.as_ref().map(|own| &own.package.setup), made);
        let send = |message: &ToHost| host.send(message).map_err(|error| error.to_string());
        let addon = self.id.clone();
        match &known {
            // An update carries our signature, which nothing that is built here has.
            Some(own) if own.is_ours && is_in(&self.paths.user_packages_dir(), &own.folder) => {
                return Err(format!(
                    "{} {} is an update of Backspin's. Take it out under Settings, Add-ons first.",
                    own.package.name, own.package.version
                ));
            }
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
                // Who writes it knows what it wants to do.
                let package = &made.package;
                let wishes = package.setup.permissions.iter();
                let agreed = Agreed {
                    addon: addon.clone(),
                    version: package.version.clone(),
                    sum: proof::sum(&staged).map_err(|error| error.to_string())?,
                    permissions: wishes.map(|own| own.permission.clone()).collect(),
                    opens: packages::opens(package),
                };
                let path = staged.display().to_string();
                send(&ToHost::Install { path, agreed: Some(agreed) })?;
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
        let hello = ToHost::Hello { who: Who::Tool, contract: CONTRACT, speaks: SPEAKS };
        if host.send(&hello).is_err() || welcome.recv_timeout(HELLO).is_err() {
            self.host = None;
        }
    }
}

fn is_in(folder: &Path, package: &str) -> bool {
    Path::new(package).parent() == Some(folder)
}

/// Says what the package before had and this one has no more, and what of it may not be what its
/// author means.
fn tell_changes(before: Option<&Setup>, made: &Made) {
    let now = &made.package.setup;
    let gone = before.into_iter().flat_map(|before| pack::gone(before, now));
    gone.chain(pack::hints(now)).chain(others::hints(&made.package)).for_each(say);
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
        FromHost::Stand(changed) => {
            let mut all = known.lock().unwrap_or_else(PoisonError::into_inner).clone();
            for now in changed {
                if let Some(own) = all.get_mut(&now.package.id) {
                    own.stands(now);
                }
            }
            (false, all.into_values().collect())
        }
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
