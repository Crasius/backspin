//! A host whose thread is the test ([`Stage`]): the test stands in for the core's and takes the events
//! itself, so everything somebody else can do before the core does the next thing has happened.

use std::fs::{self, File, OpenOptions};
use std::os::windows::fs::OpenOptionsExt as _;
use std::path::Path;
use std::sync::mpsc::{Receiver, Sender, channel};

use backspin_contract::CONTRACT;
use backspin_contract::link::{FromHost, SPEAKS, ToHost, Who};
use backspin_contract::package::{Package, Setup};
use bsp_cloud::KeyStore;
use bsp_ipc::{HostClient, HostServer, PipeEvent};
use bsp_store::packages::{CODE_FILE, PACKAGE_FILE};
use bsp_wasm::{Engine, Limits};

use super::{Core, Event};
use crate::scratch::Scratch;
use crate::{Compile, Launch, Made, Seams};

pub(in crate::core) struct Here;

impl Compile for Here {
    fn compile(&self, module: &[u8], code: &Path) -> Result<(), String> {
        let made = Engine::new().and_then(|engine| engine.compile(module));
        fs::write(code, made.map_err(|error| error.to_string())?).map_err(|error| error.to_string())
    }
}

/// A host whose thread is the test. It ends as one does, and then its folders go.
pub(in crate::core) struct Stage {
    pub(in crate::core) core: Core,
    pub(in crate::core) arrived: Receiver<Event>,
    pub(in crate::core) pipe: String,
    _events: Sender<Event>,
    _server: HostServer,
    /// The last one: it waits for what the core lets go of.
    pub(in crate::core) own: Scratch,
}

impl Drop for Stage {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            self.core.end(&self.arrived);
        }
    }
}

/// A host with one package `bad`, that does what `code` says in every call.
pub(in crate::core) fn with_one(name: &str, setup: Setup, code: &[u8]) -> Stage {
    with_own(name, setup, code, (Box::new(Here), Seams::default()))
}

/// [`with_one`] with a compiler and seams of the test's own.
pub(in crate::core) fn with_own(
    name: &str,
    setup: Setup,
    code: &[u8],
    (compiler, seams): (Box<dyn Compile>, Seams),
) -> Stage {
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
        compiler,
        secrets: Box::new(|_| KeyStore::in_memory()),
        limits: Limits::default(),
        seams,
        language: &bsp_i18n::LANGUAGES[0],
        stays: true,
    });
    let Made { mut core, events, arrived, gone, server } = made.unwrap();
    core.find_addons();
    own.goes_after(gone);
    Stage { core, arrived, pipe, _events: events, _server: server, own }
}

/// Opens `file` so that nobody else can.
pub(in crate::core) fn alone(file: &Path) -> File {
    OpenOptions::new().read(true).share_mode(0).open(file).unwrap()
}

/// A window the host has welcomed, and what it hears from then on.
pub(in crate::core) fn window(
    core: &mut Core,
    arrived: &Receiver<Event>,
    pipe: &str,
) -> (HostClient, Receiver<FromHost>) {
    line(core, arrived, pipe, Who::App)
}

/// The line of `who`, whom the host has welcomed, and what it hears from then on.
pub(in crate::core) fn line(
    core: &mut Core,
    arrived: &Receiver<Event>,
    pipe: &str,
    who: Who,
) -> (HostClient, Receiver<FromHost>) {
    let (seen, notices) = channel();
    let app = HostClient::connect(pipe, move |event| {
        if let PipeEvent::Notice(notice) = event {
            let _over = seen.send(notice);
        }
    });
    let app = app.unwrap();
    app.send(&ToHost::Hello { who, contract: CONTRACT, speaks: SPEAKS }).unwrap();
    while core.clients.is_empty() {
        core.take(arrived.recv().unwrap());
    }
    (app, notices)
}
