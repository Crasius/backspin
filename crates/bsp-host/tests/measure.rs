//! What the host costs: its start, its memory with many add-ons, and the way from a click to the
//! new picture. It prints numbers and judges nothing.
//!
//! ```text
//! BSP_HOST_EXE=<backspin-host.exe> BSP_ADDON_WASM=<module with a page and a button> \
//! BACKSPIN_PROFILE=measure cargo test --release -p bsp-host --test measure -- --ignored --nocapture
//! ```

#![expect(clippy::print_stdout, reason = "a measurement is read on the console")]

mod support;

use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use backspin_contract::link::{About, ToHost, Who};
use backspin_contract::message::ViewId;
use backspin_contract::package::Package;
use backspin_contract::view::Value;
use bsp_ipc::host_pipe_name;
use bsp_store::AppPaths;
use bsp_store::packages::{COMPILED_FILE, Choice, Choices, SHIPPED_FOLDER};
use bsp_wasm::Engine;
use support::{App, write_package};

fn given(name: &str) -> PathBuf {
    std::env::var_os(name).unwrap_or_else(|| panic!("{name} is not set")).into()
}

/// The host with `count` copies of the module, all switched on.
struct Running {
    host: Child,
    began: Instant,
    folder: PathBuf,
    package: Option<Package>,
}

impl Running {
    fn start(count: usize) -> Self {
        assert!(bsp_model::profile::profile().is_some(), "it measures in a profile of its own");
        let folder = std::env::temp_dir().join(format!("bsp-host-measure-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let program = folder.join("backspin-host.exe");
        std::fs::copy(given("BSP_HOST_EXE"), &program).unwrap();
        let module = std::fs::read(given("BSP_ADDON_WASM")).unwrap();
        let engine = Engine::new().unwrap();
        let (code, setup) = (engine.compile(&module).unwrap(), engine.setup_of(&module).unwrap());
        let mut choices = Choices::default();
        let mut package = None;
        for number in 0..count {
            let id = format!("own-{number}");
            let folder = folder.join(SHIPPED_FOLDER).join(&id);
            package = Some(write_package(&folder, &id, &module, setup.clone()));
            std::fs::write(folder.join(COMPILED_FILE), &code).unwrap();
            choices.addons.insert(id, Choice { is_on: Some(true), ..Choice::default() });
        }
        choices.save(&AppPaths::for_user().unwrap()).unwrap();
        let began = Instant::now();
        let host = Command::new(&program).spawn().unwrap();
        Self { host, began, folder, package }
    }

    fn app(&self) -> App {
        loop {
            // It is a measurement: the first moment the pipe is there is what it waits for.
            if let Some(app) = App::connect(&host_pipe_name().unwrap(), Who::App) {
                return app;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn page(&self) -> String {
        self.package.as_ref().unwrap().setup.contributions[0].id.clone()
    }

    /// Working set and private memory in KB.
    fn memory(&self) -> (u64, u64) {
        let ask = format!(
            "$p = Get-Process -Id {}; \"$($p.WorkingSet64) $($p.PrivateMemorySize64)\"",
            self.host.id()
        );
        let said = Command::new("powershell").args(["-NoProfile", "-Command", &ask]).output();
        let said = String::from_utf8(said.unwrap().stdout).unwrap();
        let mut numbers = said.split_whitespace().map(|own| own.parse::<u64>().unwrap() / 1024);
        (numbers.next().unwrap(), numbers.next().unwrap())
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _gone = self.host.kill();
        let _gone = self.host.wait();
        remove(&self.folder);
    }
}

fn remove(folder: &Path) {
    if let Err(error) = std::fs::remove_dir_all(folder) {
        println!("{} stays: {error}", folder.display());
    }
}

#[test]
#[ignore = "measure: start and memory of the host"]
fn start_and_memory() {
    for count in [0, 1, 10, 30] {
        let running = Running::start(count);
        let app = running.app();
        let connected = running.began.elapsed();
        for number in 0..count {
            app.show(1 + number as u64, &format!("own-{number}"), &running.page(), About::None);
        }
        let mut first = None;
        for number in 0..count {
            app.shown_any();
            if number == 0 {
                first = Some(running.began.elapsed());
            }
        }
        let all = running.began.elapsed();
        let (working, private) = running.memory();
        println!(
            "{count:>2} add-ons: pipe after {connected:?}, first view after {first:?}, all after \
             {all:?}, working set {working} KB, private {private} KB"
        );
    }
}

fn round_trips(app: &App, name: &str) {
    const COUNT: usize = 2000;
    let (mut revision, _) = app.shown(1);
    let mut took = Vec::with_capacity(COUNT);
    for _ in 0..COUNT {
        let began = Instant::now();
        app.send(ToHost::Act { view: ViewId(1), revision, action: 0, value: Value::None });
        revision = app.shown(1).0;
        took.push(began.elapsed());
    }
    took.sort();
    let at = |part: f64| took[(part * (COUNT - 1) as f64) as usize];
    println!("{name}: p50 {:?}, p99 {:?}, max {:?}", at(0.5), at(0.99), at(1.0));
}

#[test]
#[ignore = "measure: from a click to the new view"]
fn from_a_click_to_the_new_view() {
    let running = Running::start(1);
    let app = running.app();
    app.show(1, "own-0", &running.page(), About::None);
    round_trips(&app, "idle");
    app.show(1, "own-0", &running.page(), About::None);
    let stop = AtomicBool::new(false);
    std::thread::scope(|scope| {
        for _ in 0..std::thread::available_parallelism().map_or(8, usize::from) {
            scope.spawn(|| {
                while !stop.load(Ordering::Relaxed) {
                    std::hint::spin_loop();
                }
            });
        }
        round_trips(&app, "all cores busy");
        stop.store(true, Ordering::Relaxed);
    });
}
