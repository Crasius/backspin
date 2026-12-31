//! A host for one test with folders of its own, and an app at its pipe.

#![allow(dead_code, reason = "each test program uses its part")]

pub mod all;
pub mod module;

use std::cell::{Cell, RefCell};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};

use backspin_contract::link::{
    About, AddonState, Agreed, Condition, FromHost, SPEAKS, ToHost, Who,
};
use backspin_contract::message::ViewId;
use backspin_contract::package::{Package, Setup};
use backspin_contract::place::Content;
use backspin_contract::{Blob, CONTRACT, decode};
use bsp_cloud::KeyStore;
use bsp_host::{Compile, Host, Launch, Seams};
use bsp_ipc::{HostClient, PipeEvent};
use bsp_store::AppPaths;
use bsp_store::packages::{CODE_FILE, PACKAGE_FILE, SHIPPED_FOLDER};
use bsp_wasm::{Engine, Limits};

static NEXT: AtomicU32 = AtomicU32::new(0);

/// The compiler inside the test program.
struct Here;

impl Compile for Here {
    fn compile(&self, module: &[u8], code: &Path) -> Result<(), String> {
        let made = Engine::new().and_then(|engine| engine.compile(module));
        fs::write(code, made.map_err(|error| error.to_string())?).map_err(|error| error.to_string())
    }
}

pub struct Place {
    root: PathBuf,
    pub paths: AppPaths,
    /// The shipped packages lie in here.
    pub programs: PathBuf,
    pub pipe: String,
    pub keys: KeyStore,
}

impl Place {
    pub fn new(name: &str) -> Self {
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let own = format!("bsp-host-{name}-{}-{number}", std::process::id());
        let root = std::env::temp_dir().join(&own);
        let _none = fs::remove_dir_all(&root);
        let [config, local, clips] = ["config", "local", "clips"].map(|own| root.join(own));
        for folder in [&config, &local, &clips] {
            fs::create_dir_all(folder).unwrap();
        }
        let paths = AppPaths::new(config, local, clips);
        let programs = root.join("programs");
        Self {
            root,
            paths,
            programs,
            pipe: format!(r"\\.\pipe\{own}"),
            keys: KeyStore::in_memory(),
        }
    }

    /// Puts a package among the shipped ones: `wasm`, and the setup it says or the one given.
    pub fn package(&self, id: &str, wasm: &[u8], setup: Option<Setup>) -> Package {
        let folder = self.programs.join(SHIPPED_FOLDER).join(id);
        let setup = setup.unwrap_or_else(|| Engine::new().unwrap().setup_of(wasm).unwrap());
        write_package(&folder, id, wasm, setup)
    }

    /// A clip with a video of `bytes` bytes.
    pub fn clip(&self, id: u128, sidecar: &str, bytes: usize) {
        let folder = self.paths.clips_dir().join("cs2");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join(format!("clip {id}.json")), sidecar).unwrap();
        fs::write(folder.join(format!("clip {id}.mp4")), vec![7; bytes]).unwrap();
    }

    pub fn host(&self, limits: Limits, seams: Seams) -> Host {
        let keys = self.keys.clone();
        Host::start(Launch {
            paths: self.paths.clone(),
            programs: self.programs.clone(),
            pipe: self.pipe.clone(),
            compiler: Box::new(Here),
            secrets: Box::new(move |_| keys.clone()),
            limits,
            seams,
            language: &bsp_i18n::LANGUAGES[0],
            stays: true,
        })
        .unwrap()
    }

    /// Somebody at the pipe. The recorder is one the host knows by then: what add-ons order goes to
    /// it, and its first word and the one of whoever makes them order something come on two pipes.
    pub fn app(&self, who: Who) -> App {
        let app = App::connect(&self.pipe, who).expect("the host is there");
        if who == Who::Recorder {
            app.until(|notice| matches!(notice, FromHost::Welcome { .. }).then_some(()));
        }
        app
    }

    /// A tool of before the pipe learned its first word ([`SPEAKS`]).
    pub fn older_tool(&self) -> App {
        App::connect_with(&self.pipe, (Who::Tool, 0), || {}).expect("the host is there")
    }

    /// An app that reads nothing until the sender is dropped.
    pub fn stalling_app(&self) -> (App, Sender<()>) {
        let (reads_on, stalls) = channel();
        let app = App::connect_with(&self.pipe, (Who::App, SPEAKS), move || {
            let _reads_on = stalls.recv();
        });
        (app.expect("the host is there"), reads_on)
    }
}

/// Writes a package into its folder.
pub fn write_package(folder: &Path, id: &str, wasm: &[u8], setup: Setup) -> Package {
    fs::create_dir_all(folder).unwrap();
    let package = Package {
        id: id.to_owned(),
        name: id.to_owned(),
        contract: CONTRACT,
        has_code: true,
        setup,
        ..Package::default()
    };
    fs::write(folder.join(PACKAGE_FILE), serde_json::to_vec(&package).unwrap()).unwrap();
    fs::write(folder.join(CODE_FILE), wasm).unwrap();
    package
}

/// Gives the package in `folder` this version.
pub fn set_version(folder: &Path, version: &str) {
    let file = folder.join(PACKAGE_FILE);
    let package: Package = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    let package = Package { version: version.to_owned(), ..package };
    fs::write(file, serde_json::to_vec(&package).unwrap()).unwrap();
}

impl Drop for Place {
    fn drop(&mut self) {
        let gone = fs::remove_dir_all(&self.root);
        // A test that fails says that, and not what it left.
        if !std::thread::panicking() {
            gone.expect("the test ended everything that has a file of its folder open");
        }
    }
}

/// Fails with the reason when the add-on stopped or cannot run: nothing it owes a test comes then.
pub fn assert_runs(own: &AddonState) {
    let why = match &own.condition {
        Condition::Stopped(why) | Condition::Paused(why) | Condition::Cannot(why) => Some(why),
        Condition::Resting | Condition::Working => None,
    };
    assert_eq!(why, None, "{} does not run", own.package.id);
}

/// The app, or a tool, at the other end.
pub struct App {
    client: HostClient,
    pub notices: Receiver<FromHost>,
    /// The add-ons as it knows them, from the whole list and every change since.
    addons: RefCell<Vec<AddonState>>,
    /// An add-on of the test stops on purpose ([`App::lets_stop`]).
    lets_stop: Cell<bool>,
}

impl App {
    /// Joins the host at `pipe`; `None` while there is none.
    pub fn connect(pipe: &str, who: Who) -> Option<Self> {
        Self::connect_with(pipe, (who, SPEAKS), || {})
    }

    /// `before` runs before each message is read.
    fn connect_with(
        pipe: &str,
        (who, speaks): (Who, u32),
        before: impl Fn() + Send + 'static,
    ) -> Option<Self> {
        let (seen, notices) = channel();
        let client = HostClient::connect(pipe, move |event| {
            before();
            if let PipeEvent::Notice(notice) = event {
                let _over = seen.send(notice);
            }
        });
        let app = Self {
            client: client.ok()?,
            notices,
            addons: RefCell::default(),
            lets_stop: Cell::default(),
        };
        app.send(ToHost::Hello { who, contract: CONTRACT, speaks });
        Some(app)
    }

    #[expect(clippy::needless_pass_by_value, reason = "a test makes what it sends on the spot")]
    pub fn send(&self, message: ToHost) {
        self.client.send(&message).unwrap();
    }

    /// Waits for the next message `pick` takes; what comes before it is passed over. What an add-on
    /// failed at ends the test when `pick` does not want it, and so does one that was stopped
    /// ([`App::lets_stop`]): what is waited for may never come.
    pub fn until<T>(&self, mut pick: impl FnMut(FromHost) -> Option<T>) -> T {
        loop {
            let notice = self.whole(self.notices.recv().expect("the host is there"));
            let failed = match &notice {
                FromHost::Failed { addon, what, text, detail } => {
                    Some(format!("{addon}, {what}: {text} ({detail})"))
                }
                FromHost::Addons(all) => all.iter().find_map(|own| match &own.condition {
                    Condition::Stopped(why) if !self.lets_stop.get() => {
                        Some(format!("{} stopped: {why}", own.package.id))
                    }
                    _ => None,
                }),
                _ => None,
            };
            if let Some(found) = pick(notice) {
                return found;
            }
            assert!(failed.is_none(), "it failed: {}", failed.unwrap_or_default());
        }
    }

    /// From now on an add-on that stops is part of the test.
    pub fn lets_stop(&self) {
        self.lets_stop.set(true);
    }

    /// How some add-ons stand now as the whole list; any other notice as it is.
    pub fn whole(&self, notice: FromHost) -> FromHost {
        let mut all = self.addons.borrow_mut();
        match notice {
            FromHost::Welcome { ref addons, .. } | FromHost::Addons(ref addons) => {
                all.clone_from(addons);
                notice
            }
            FromHost::Stand(changed) => {
                for now in changed {
                    let own = all.iter_mut().find(|own| own.package.id == now.package.id);
                    own.expect("the list had it").stands(now);
                }
                FromHost::Addons(all.clone())
            }
            other => other,
        }
    }

    /// Has the package at `from` installed, whose add-on nobody has: with the yes it takes.
    pub fn install_new(&self, from: &Path) {
        let path = from.display().to_string();
        self.send(ToHost::Install { path: path.clone(), agreed: None });
        let agreed = Some(self.asked(from));
        self.send(ToHost::Install { path, agreed });
    }

    /// Waits for the question about the package at `from`; the yes to it.
    pub fn asked(&self, from: &Path) -> Agreed {
        self.until(|notice| match notice {
            FromHost::WantsMore { path, package, sum, wishes } => {
                assert_eq!(path, from.display().to_string());
                let permissions = wishes.into_iter().map(|own| own.permission).collect();
                let Package { id: addon, version, .. } = *package;
                Some(Agreed { addon, version, sum, permissions })
            }
            _ => None,
        })
    }

    pub fn switch(&self, addon: &str, is_on: bool) {
        self.send(ToHost::Switch { addon: addon.to_owned(), is_on });
        self.state(addon, |state| state.is_on == is_on);
    }

    /// Switches an add-on on that has to run; fails with the reason when it cannot.
    pub fn start(&self, addon: &str) {
        self.send(ToHost::Switch { addon: addon.to_owned(), is_on: true });
        assert_runs(&self.state(addon, |state| state.is_on));
    }

    /// Waits until an add-on is as `is_it` wants it.
    pub fn state(&self, addon: &str, is_it: impl Fn(&AddonState) -> bool) -> AddonState {
        self.until(|notice| match notice {
            FromHost::Addons(addons) | FromHost::Welcome { addons, .. } => {
                addons.into_iter().find(|own| own.package.id == addon).filter(|own| is_it(own))
            }
            _ => None,
        })
    }

    /// The same for one that may be so already: what this app heard of it so far counts too.
    pub fn stands(&self, addon: &str, is_it: impl Fn(&AddonState) -> bool) -> AddonState {
        let is_so = |own: &&AddonState| own.package.id == addon && is_it(own);
        let known = self.addons.borrow().iter().find(is_so).cloned();
        known.unwrap_or_else(|| self.state(addon, is_it))
    }

    pub fn show(&self, view: u64, addon: &str, contribution: &str, about: About) {
        let (addon, contribution) = (addon.to_owned(), contribution.to_owned());
        self.send(ToHost::Show { view: ViewId(view), addon, contribution, about });
    }

    /// The next content of a view, with its revision.
    pub fn shown(&self, view: u64) -> (u64, Content) {
        self.until(|notice| match notice {
            FromHost::Shown { view: own, revision, content } if own == ViewId(view) => {
                Some((revision, decode(&content.0).unwrap()))
            }
            _ => None,
        })
    }

    /// Waits for the next content of a view, whatever it is.
    pub fn shown_raw(&self, view: u64) {
        let is_it = |notice| matches!(notice, FromHost::Shown { view: own, .. } if own.0 == view);
        self.until(|notice| is_it(notice).then_some(()));
    }

    /// Waits for the next content of each of these views, whatever it is.
    pub fn shown_all(&self, views: &[u64]) {
        let mut open = views.to_vec();
        while !open.is_empty() {
            let shown = self.until(|notice| match notice {
                FromHost::Shown { view, .. } if open.contains(&view.0) => Some(view.0),
                _ => None,
            });
            open.retain(|view| *view != shown);
        }
    }

    /// Waits for the next content of any view.
    pub fn shown_any(&self) {
        self.until(|notice| matches!(notice, FromHost::Shown { .. }).then_some(()));
    }

    pub fn answer(&self, ask: u64, result: Vec<u8>) {
        self.send(ToHost::Answer { ask, result: Ok(Blob(result)) });
    }
}
