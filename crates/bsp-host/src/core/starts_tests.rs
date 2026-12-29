//! The order of what the app hears. The test stands in for the core's thread and takes the events
//! itself, so everything a new start can do before the core gets to tell has happened.

#[path = "../../tests/support/module.rs"]
mod module;

use std::fs;
use std::path::Path;
use std::sync::mpsc::channel;

use backspin_contract::CONTRACT;
use backspin_contract::link::{About, Condition, FromHost, ToHost, Who};
use backspin_contract::message::ViewId;
use backspin_contract::package::{Package, Setup};
use backspin_contract::view::Value;
use bsp_cloud::KeyStore;
use bsp_ipc::{HostClient, PipeEvent};
use bsp_store::packages::{CODE_FILE, PACKAGE_FILE};
use bsp_wasm::{Engine, Limits};

use crate::core::Event;
use crate::scratch::Scratch;
use crate::{Compile, Launch, Made, Seams};

struct Here;

impl Compile for Here {
    fn compile(&self, wasm: &Path, code: &Path) -> Result<(), String> {
        let module = fs::read(wasm).map_err(|error| error.to_string())?;
        let made = Engine::new().and_then(|engine| engine.compile(&module));
        fs::write(code, made.map_err(|error| error.to_string())?).map_err(|error| error.to_string())
    }
}

/// A host with one package `bad`, that does what `code` says in every call.
fn with_one(name: &str, setup: Setup, code: &[u8]) -> (Scratch, String, Made) {
    let own = Scratch::new(name);
    let folder = own.paths.user_packages_dir().join("bad");
    fs::create_dir_all(&folder).unwrap();
    let package = Package {
        id: "bad".to_owned(),
        name: "bad".to_owned(),
        contract: CONTRACT,
        has_code: true,
        setup,
        ..Package::default()
    };
    fs::write(folder.join(PACKAGE_FILE), serde_json::to_vec(&package).unwrap()).unwrap();
    fs::write(folder.join(CODE_FILE), code).unwrap();
    let pipe = format!(r"\\.\pipe\bsp-host-{name}-{}", std::process::id());
    let made = Made::of(Launch {
        paths: own.paths.clone(),
        programs: own.paths.local_dir().join("programs"),
        pipe: pipe.clone(),
        compiler: Box::new(Here),
        secrets: Box::new(|_| KeyStore::in_memory()),
        limits: Limits::default(),
        seams: Seams::default(),
        language: &bsp_i18n::LANGUAGES[0],
        stays: true,
    });
    let mut made = made.unwrap();
    made.core.find_addons();
    (own, pipe, made)
}

/// The recorder has a line for such an add-on as long as it runs. Without it and without a window
/// the user has quit Backspin, and a host that stayed would run until the PC is turned off.
#[test]
fn an_add_on_that_works_in_the_background_holds_no_host_that_nobody_uses() {
    let setup = Setup { works_in_background: true, ..Setup::default() };
    let (_own, pipe, made) = with_one("nobody", setup, &module::showing(1, ""));
    let Made { mut core, arrived, events: _events, server: _server } = made;
    let app = HostClient::connect(&pipe, |_| {}).unwrap();
    app.send(&ToHost::Hello { who: Who::App, contract: CONTRACT }).unwrap();
    app.send(&ToHost::Switch { addon: "bad".to_owned(), is_on: true }).unwrap();
    while !core.is_on("bad") {
        core.take(arrived.recv().unwrap());
    }
    core.leave();
    assert!(!core.is_over, "the app is there");
    drop(app);
    while !core.clients.is_empty() {
        core.take(arrived.recv().unwrap());
    }
    core.leave();
    assert!(core.is_over);
}

#[test]
fn the_app_hears_why_an_add_on_stopped_before_its_next_start_is_up_and_shows_something() {
    let code = module::showing(1, "unreachable");
    let (_own, pipe, made) = with_one("told-first", module::page(), &code);
    let Made { mut core, arrived, events: _events, server: _server } = made;
    let mut takes_until = |is_it: fn(&Event) -> bool| {
        loop {
            let event = arrived.recv().unwrap();
            let is_last = is_it(&event);
            core.take(event);
            if is_last {
                return;
            }
        }
    };

    let (seen, notices) = channel();
    let app = HostClient::connect(&pipe, move |event| {
        if let PipeEvent::Notice(notice) = event {
            let _over = seen.send(notice);
        }
    });
    let app = app.unwrap();
    let (addon, view) = ("bad".to_owned(), ViewId(1));
    app.send(&ToHost::Hello { who: Who::App, contract: CONTRACT }).unwrap();
    app.send(&ToHost::Switch { addon: addon.clone(), is_on: true }).unwrap();
    let (contribution, about) = ("page".to_owned(), About::None);
    app.send(&ToHost::Show { view, addon, contribution, about }).unwrap();
    takes_until(|event| matches!(event, Event::Began { .. }));
    let revision = notices.iter().find_map(|notice| match notice {
        FromHost::Shown { revision, .. } => Some(revision),
        _ => None,
    });
    let revision = revision.unwrap();
    app.send(&ToHost::Act { view, revision, action: 0, value: Value::None, by_itself: false })
        .unwrap();

    // The next start is up before the core is done with the end of this one.
    takes_until(|event| matches!(event, Event::Ended { .. }));
    takes_until(|event| matches!(event, Event::Began { .. }));
    core.tell();

    notices.iter().find(|notice| *notice == FromHost::Resting(view)).unwrap();
    let next = notices.recv().unwrap();
    let FromHost::Addons(addons) = next else { panic!("{next:?} came first") };
    let condition = &addons[0].condition;
    assert!(matches!(condition, Condition::Stopped(why) if why.contains("unreachable")));
}
