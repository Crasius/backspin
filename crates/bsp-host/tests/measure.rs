//! What the host costs: its start, its memory, the way from a click to the new picture, a change of
//! one clip in a large library, and the frames of a layer over a video. It prints numbers and judges
//! nothing.
//!
//! ```text
//! BACKSPIN_PROFILE=measure BSP_HOST_EXE=<backspin-host.exe> BSP_PROGRAMS=<folder with addons2> \
//! BSP_ADDON_WASM=<module with a page and a button> \
//! cargo test --release -p bsp-host --test measure -- --ignored --nocapture --test-threads 1
//! ```
//!
//! The clips are those of the profile's own folder, which something else fills before (the
//! invented ones of `scripts/v2.ps1`, for one).

#![expect(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]
#![expect(clippy::print_stdout, reason = "a measurement is read on the console")]
#![expect(clippy::disallowed_methods, reason = "it reads the real clock and waits for a process")]

mod support;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use backspin_contract::clip::{ClipId, Span};
use backspin_contract::layer::{Drawn, Layer, Placed};
use backspin_contract::link::{About, Cause, Condition, FromHost, ToHost, Who};
use backspin_contract::message::{FromAddon, ViewId};
use backspin_contract::package::{Permission, Setup, Wish};
use backspin_contract::place::{Content, Contribution, Place as Where};
use backspin_contract::storage::{Folder, STORAGE, Storage};
use backspin_contract::view::Value;
use backspin_contract::{Blob, encode};
use bsp_cloud::target::{Recorded, RemoteStat};
use bsp_cloud::{CloudCopy, Objects, TargetId};
use bsp_host::RESTS_AFTER;
use bsp_ipc::storage::message::action::UPLOAD_NOW;
use bsp_ipc::storage::message::{FromStorage, ToStorage};
use bsp_ipc::{StorageClient, StorageEvent, host_pipe_name, storage_pipe_name};
use bsp_model::addon::AddonId;
use bsp_model::clip::Sidecar;
use bsp_model::time::WallTime;
use bsp_model::units::ByteSize;
use bsp_store::library::catalogue::Catalogue;
use bsp_store::packages::{COMPILED_FILE, Choice, Choices, SHIPPED_FOLDER, name_in_sidecars};
use bsp_store::{AppPaths, library};
use bsp_wasm::Engine;
use support::all::{All, View};
use support::module::{self, ASKED, Module};
use support::{App, write_package};

fn given(name: &str) -> PathBuf {
    std::env::var_os(name).unwrap_or_else(|| panic!("{name} is not set")).into()
}

/// The folders of a profile whose name begins with `measure`; no other is ever touched.
fn paths() -> AppPaths {
    let profile = bsp_model::profile::profile();
    assert!(profile.is_some_and(|own| own.starts_with("measure")), "it has a profile of its own");
    AppPaths::for_user().unwrap()
}

/// A folder with the host's program, for its packages beside it.
fn programs() -> PathBuf {
    let folder = std::env::temp_dir().join(format!("bsp-host-measure-{}", std::process::id()));
    std::fs::create_dir_all(folder.join(SHIPPED_FOLDER)).unwrap();
    std::fs::copy(given("BSP_HOST_EXE"), folder.join("backspin-host.exe")).unwrap();
    folder
}

struct Running {
    host: Child,
    began: Instant,
    folder: PathBuf,
}

impl Running {
    fn start(folder: PathBuf) -> Self {
        let began = Instant::now();
        let host = Command::new(folder.join("backspin-host.exe")).spawn().unwrap();
        Self { host, began, folder }
    }

    /// The host with `count` copies of the module, all switched on, and the views of their pages.
    fn copies(count: usize) -> (Self, Vec<View>) {
        let folder = programs();
        let module = std::fs::read(given("BSP_ADDON_WASM")).unwrap();
        let engine = Engine::new().unwrap();
        let (code, setup) = (engine.compile(&module).unwrap(), engine.setup_of(&module).unwrap());
        let mut choices = Choices::default();
        let mut views = Vec::new();
        for number in 0..count {
            let id = format!("own-{number}");
            let folder = folder.join(SHIPPED_FOLDER).join(&id);
            write_package(&folder, &id, &module, setup.clone());
            std::fs::write(folder.join(COMPILED_FILE), &code).unwrap();
            choices.addons.insert(id.clone(), Choice { is_on: Some(true), ..Choice::default() });
            let contribution = setup.contributions[0].id.clone();
            views.push(View { addon: id, contribution, place: Where::Page, about: About::None });
        }
        choices.save(&paths()).unwrap();
        (Self::start(folder), views)
    }

    /// The host with every shipped add-on, all switched on.
    fn shipped() -> (Self, All) {
        let folder = programs();
        copy(&given("BSP_PROGRAMS").join(SHIPPED_FOLDER), &folder.join(SHIPPED_FOLDER));
        let all = All::switched_on(&paths(), &folder);
        (Self::start(folder), all)
    }

    /// The memory of the process, once it is quiet.
    fn memory(&self) -> String {
        let ask = format!(
            "$p = Get-Process -Id {}; '{{0:n1}} MB private, {{1:n1}} MB working set, {{2}} threads' \
             -f ($p.PrivateMemorySize64 / 1MB), ($p.WorkingSet64 / 1MB), $p.Threads.Count",
            self.host.id()
        );
        let said = Command::new("powershell").args(["-NoProfile", "-Command", &ask]).output();
        String::from_utf8(said.unwrap().stdout).unwrap().trim().to_owned()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _gone = self.host.kill();
        let _gone = self.host.wait();
        if let Err(error) = std::fs::remove_dir_all(&self.folder) {
            println!("{} stays: {error}", self.folder.display());
        }
    }
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for item in std::fs::read_dir(from).unwrap().map(Result::unwrap) {
        let to = to.join(item.file_name());
        if item.path().is_dir() {
            copy(&item.path(), &to);
        } else {
            std::fs::copy(item.path(), to).unwrap();
        }
    }
}

fn app() -> App {
    loop {
        // The first moment the pipe is there is what it measures.
        if let Some(app) = App::connect(&host_pipe_name().unwrap(), Who::App) {
            return app;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn show(app: &App, views: &[View]) {
    for (view, own) in (1..).zip(views) {
        app.show(view, &own.addon, &own.contribution, own.about.clone());
    }
}

/// What the app hears of its views until it is quiet for a moment.
#[derive(Default)]
struct Heard {
    first: Option<Duration>,
    last: Duration,
    bytes: usize,
    /// The bytes each view showed; none for one that looks as before.
    views: BTreeMap<u64, usize>,
}

fn listen(app: &App, began: Instant) -> Heard {
    const QUIET: Duration = Duration::from_millis(700);
    let mut heard = Heard::default();
    let mut wait = Duration::from_secs(10);
    while let Ok(notice) = app.notices.recv_timeout(wait) {
        wait = QUIET;
        match notice {
            FromHost::Shown { view, content, .. } => {
                heard.last = began.elapsed();
                heard.first.get_or_insert(heard.last);
                heard.bytes += content.0.len();
                *heard.views.entry(view.0).or_default() += content.0.len();
            }
            FromHost::Resting(view) => println!("view {} lost its add-on", view.0),
            _ => {}
        }
    }
    heard
}

fn say(what: &str, heard: &Heard) {
    println!(
        "  {what}: {} views, first after {:.1?}, last after {:.1?}, {} KB",
        heard.views.len(),
        heard.first.unwrap_or_default(),
        heard.last,
        heard.bytes / 1024
    );
}

#[test]
#[ignore = "measure: start and memory of the host"]
fn start_and_memory() {
    for count in [0, 1, 10, 30] {
        let (running, views) = Running::copies(count);
        let app = app();
        let pipe = running.began.elapsed();
        show(&app, &views);
        let heard = listen(&app, running.began);
        println!("{count} copies of a small add-on awake: pipe after {pipe:.1?}");
        say("shown", &heard);
        println!("  {}", running.memory());
        for view in (1..).take(views.len()) {
            app.send(ToHost::Hide(ViewId(view)));
        }
        std::thread::sleep(RESTS_AFTER + Duration::from_secs(2));
        println!("  asleep again: {}", running.memory());
    }
    let (running, all) = Running::shipped();
    let app = app();
    let pipe = running.began.elapsed();
    let views = all.views("cs2");
    println!(
        "{} shipped add-ons on, {} clips: pipe after {pipe:.1?}",
        all.packages.len(),
        all.clips.len()
    );
    listen(&app, running.began);
    println!("  nothing shown: {}", running.memory());
    show(&app, &views[..1]);
    listen(&app, running.began);
    println!("  one awake: {}", running.memory());
    let began = Instant::now();
    show(&app, &views);
    say("every view of all of them", &listen(&app, began));
    println!("  all awake: {}", running.memory());
}

fn round_trips(app: &App, name: &str) {
    const COUNT: usize = 2000;
    let (mut revision, _) = app.shown(1);
    let mut took = Vec::with_capacity(COUNT);
    for _ in 0..COUNT {
        let began = Instant::now();
        app.send(ToHost::Act {
            view: ViewId(1),
            revision,
            action: 0,
            value: Value::None,
            cause: Cause::User,
        });
        revision = app.shown(1).0;
        took.push(began.elapsed());
    }
    took.sort();
    let (half, most, all) = (took[COUNT / 2], took[COUNT * 99 / 100], took[COUNT - 1]);
    println!("{name}: p50 {half:.1?}, p99 {most:.1?}, max {all:.1?}");
}

#[test]
#[ignore = "measure: from a click to the new view"]
fn from_a_click_to_the_new_view() {
    let (_running, views) = Running::copies(1);
    let app = app();
    show(&app, &views);
    round_trips(&app, "idle");
    show(&app, &views);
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

/// The user opens a menu, closes it and opens the next: what a view waits for its add-on.
#[test]
#[ignore = "measure: a view that is opened and closed again and again"]
fn a_view_opened_again_and_again() {
    let (_running, views) = Running::copies(1);
    let app = app();
    let mut took: Vec<Duration> = (0..100)
        .map(|_| {
            let began = Instant::now();
            show(&app, &views);
            app.shown(1);
            let took = began.elapsed();
            app.send(ToHost::Hide(ViewId(1)));
            std::thread::sleep(Duration::from_millis(20));
            took
        })
        .collect();
    let first = took.remove(0);
    took.sort();
    let (half, late) = (took[took.len() / 2], took[took.len() * 95 / 100]);
    println!("a view: the first after {first:.1?}, then p50 {half:.1?}, p95 {late:.1?}");
}

#[test]
#[ignore = "measure: a change of one clip in a large library"]
fn a_clip_changes_in_a_large_library() {
    let (running, all) = Running::shipped();
    let app = app();
    let mut games: BTreeMap<&str, usize> = BTreeMap::new();
    for (_, game) in &all.clips {
        *games.entry(game).or_default() += 1;
    }
    let (game, count) = games.into_iter().max_by_key(|(_, count)| *count).unwrap();
    println!("{} clips, {count} of them of {game}", all.clips.len());
    let every = all.views(game);
    let on_the_wall = |own: &View| {
        matches!(own.place, Where::Wall | Where::Card | Where::Rail | Where::WallHead)
            && !matches!(&own.about, About::Library(other) | About::Game(other) if other != game)
    };
    let (wall, others): (Vec<_>, Vec<_>) = every.into_iter().partition(on_the_wall);
    let began = running.began;
    show(&app, &wall);
    app.shown_any();
    println!("  the first of the wall {:.1?} after the start", began.elapsed());
    listen(&app, began);

    let library = Catalogue::of(&paths());
    let entry = library::scan(&library).entries.into_iter();
    let mut entry = entry.max_by_key(|own| (own.sidecar.game.as_str() == game, own.id)).unwrap();
    // What each add-on worked since its start, in milliseconds.
    let worked = || -> BTreeMap<String, u64> {
        let tool = App::connect(&host_pipe_name().unwrap(), Who::Tool).unwrap();
        tool.until(|notice| match notice {
            FromHost::Welcome { addons, .. } => {
                Some(addons.into_iter().map(|own| (own.package.id, own.cpu_ms)).collect())
            }
            _ => None,
        })
    };
    let mut change = |what: &str| {
        let before = worked();
        for _ in 0..5 {
            entry = library::update_sidecar(&library, &entry, |own| own.favourite = !own.favourite)
                .unwrap();
            let began = Instant::now();
            let clip = backspin_contract::clip::ClipId(entry.id.as_u128());
            app.send(ToHost::ClipsChanged(vec![clip]));
            let heard = listen(&app, began);
            say(what, &heard);
            let own = |view: &u64| {
                (1..)
                    .zip(wall.iter().chain(&others))
                    .find(|(own, _)| own == view)
                    .map(|(_, own)| own)
            };
            let names = heard.views.iter().filter_map(|(view, bytes)| Some((own(view)?, bytes)));
            let names = names.map(|(own, bytes)| {
                format!("{}/{} {} KB", own.addon, own.contribution, bytes / 1024)
            });
            println!("    {}", names.collect::<Vec<_>>().join(", "));
        }
        let now = worked();
        let each = now.iter().map(|(id, ms)| (id, ms - before.get(id).copied().unwrap_or(0)));
        let each = each.filter(|(_, ms)| *ms > 0).map(|(id, ms)| format!("{id} {} ms", ms / 5));
        println!("    processor time of each change: {}", each.collect::<Vec<_>>().join(", "));
    };
    change("a change with the wall open");
    println!("  {}", running.memory());

    for (view, own) in (1 + wall.len() as u64..).zip(&others) {
        app.show(view, &own.addon, &own.contribution, own.about.clone());
    }
    listen(&app, Instant::now());
    change("a change with every view of all add-ons open");
    println!("  {}", running.memory());
}

/// `layer` in its first look on a picture 1,080 high, with the pieces it begins with.
fn drawn(layer: &Layer) -> Drawn {
    let height = f32::from(layer.spot.height) / 10_000.0 * 1080.0;
    let mut drawn = Drawn {
        surface: 1,
        size: [height, height],
        scale: 1.0,
        values: layer.looks.first().map(|look| look.values.clone()).unwrap_or_default(),
        ..Drawn::default()
    };
    let Some(pieces) = &layer.pieces else { return drawn };
    let set = pieces.sets.iter().find(|own| own.id == pieces.set).unwrap();
    let shown = pieces.all.iter().filter(|own| set.pieces.contains(&own.id));
    drawn.pieces = shown.map(placed).collect();
    let ends = drawn.pieces.iter().map(|own| {
        let cell = own.cell;
        [cell.0 + u16::from(cell.2), cell.1 + u16::from(cell.3)]
    });
    drawn.grid = ends.fold([0, 0], |most, own| [most[0].max(own[0]), most[1].max(own[1])]);
    drawn.size[0] = height * f32::from(drawn.grid[0]) / f32::from(drawn.grid[1].max(1));
    drawn
}

fn placed(own: &backspin_contract::layer::Piece) -> Placed {
    Placed { id: own.id.clone(), label: own.label.clone(), cell: own.home }
}

/// The player asks for half a second at a time and is two of them ahead: what a stretch takes, and
/// what a second of video costs the add-on. The input is the made-up one of the settings' editor.
#[test]
#[ignore = "measure: the frames of a layer over a video"]
fn the_frames_of_a_layer() {
    const FRAMES: u32 = 30;
    const STRETCHES: i64 = 120;
    let (_running, all) = Running::shipped();
    let app = app();
    let layers = all.packages.iter().flat_map(|own| {
        let layers = own.setup.contributions.iter();
        layers.filter_map(|added| Some((&own.id, &added.id, added.layer.as_deref()?)))
    });
    for (view, (addon, contribution, layer)) in (1..).zip(layers) {
        let blob = Blob(encode(&drawn(layer)));
        let worked = || {
            let tool = App::connect(&host_pipe_name().unwrap(), Who::Tool).unwrap();
            tool.until(|notice| match notice {
                FromHost::Welcome { addons, .. } => {
                    addons.into_iter().find(|own| own.package.id == *addon).map(|own| own.cpu_ms)
                }
                _ => None,
            })
        };
        let (before, mut took, mut bytes, mut shapes) = (worked(), Vec::new(), 0, 0);
        for at in 0..STRETCHES {
            let about = About::Frames {
                clip: ClipId::SAMPLE,
                // The sample is four seconds long.
                from: Span(at % 8 * 500),
                step_us: 16_667,
                count: FRAMES,
                surface: 1,
                drawn: blob.clone(),
            };
            let began = Instant::now();
            app.show(view, addon, contribution, about);
            let content = app.until(|notice| match notice {
                FromHost::Shown { view: own, content, .. } if own == ViewId(view) => Some(content),
                _ => None,
            });
            took.push(began.elapsed());
            bytes += content.0.len();
            if let Ok(Content::Frames(frames)) = backspin_contract::decode(&content.0) {
                shapes += frames.iter().map(|own| own.shapes.len()).sum::<usize>();
            }
        }
        let first = took[0];
        took.sort();
        let (half, late) = (took[took.len() / 2], took[took.len() * 95 / 100]);
        let frames = usize::try_from(STRETCHES).unwrap() * FRAMES as usize;
        println!(
            "{addon}: a stretch of {FRAMES} frames: first {first:.1?}, p50 {half:.1?}, p95 {late:.1?}; a \
             frame: {} bytes, {} shapes; {STRETCHES} stretches worked {} ms",
            bytes / frames,
            shapes / frames,
            worked() - before
        );
    }
}

/// An add-on that keeps clips in the folder `nas`, on whatever happens.
fn keeps_clips_in(nas: &Path) -> (Setup, Vec<u8>) {
    let wish = |permission| Wish { permission, reason: "for the measure".to_owned() };
    let setup = Setup {
        permissions: vec![wish(Permission::Storage), wish(Permission::SendClips)],
        contributions: vec![Contribution::new("storage", Where::Storage, "NAS")],
        works_in_background: true,
        storage: STORAGE,
        ..Setup::default()
    };
    let folder = Folder { path: nas.display().to_string(), ..Folder::default() };
    let content = Content::Storage(Box::new(Storage::new("NAS", folder)));
    let content = Blob(encode(&content));
    let shown = FromAddon::Shown { view: ViewId(ASKED), revision: 1, content };
    (setup.clone(), Module::new(setup).on("Show", "", vec![shown]).made())
}

/// Writes `count` clips as the recorder and two storages leave them: moments, sound, and for each
/// second one a copy with the small files beside it at either place. A hundred of the others are old
/// enough to go there.
fn fill(paths: &AppPaths, count: u128, storages: [&str; 2]) {
    let folder = paths.clips_dir().join("counter-strike-2");
    std::fs::create_dir_all(&folder).unwrap();
    let written: Sidecar = serde_json::from_str(include_str!("clip.json")).unwrap();
    let library = Catalogue::of(paths);
    for id in 1..=count {
        let name = format!("Counter-Strike 2 2026-11-06 21-30-{id:05} Ace");
        let video = folder.join(format!("{name}.mp4"));
        std::fs::write(&video, b"video").unwrap();
        let days = if id < 200 { 60 } else { 1 };
        let at = std::time::SystemTime::now() - Duration::from_secs(days * 86_400);
        std::fs::File::options().write(true).open(&video).unwrap().set_modified(at).unwrap();
        let modified = at.duration_since(std::time::UNIX_EPOCH).unwrap().as_millis();
        let modified = WallTime::from_unix_millis(i64::try_from(modified).unwrap());
        let mut own = Sidecar { id: bsp_model::ids::ClipId::from_u128(id), ..written.clone() };
        own.created = modified;
        own.audio = own.audio.iter().cycle().take(3).copied().collect();
        let marker = |at: i64| {
            let mut said =
                serde_json::json!({"kind": "kill", "source": "game_api", "confidence": 100});
            said["at"] = (at * 10_000_000).into();
            serde_json::from_value(said).unwrap()
        };
        own.markers = (1..=6).map(marker).collect();
        for addon in storages.iter().filter(|_| id % 2 == 0) {
            let stat = |bytes| RemoteStat {
                size: ByteSize::from_bytes(bytes),
                etag: "9b2cf535f27731c974343645a3985328".to_owned(),
                version: Some("4_z27c88f1d182b150646ff0b16_f200ec353a2184825".to_owned()),
                ..RemoteStat::default()
            };
            let object = |ends: &str| format!("Backspin/counter-strike-2/{name}.{ends}");
            let beside = ["jpg", "json", "bspinput"].map(|ends| {
                (ends.to_owned(), Recorded { object: object(ends), stat: stat(20_000) })
            });
            let copy = CloudCopy {
                target: TargetId::new("share").unwrap(),
                beside: BTreeMap::new(),
                sent: ["jpg", "json", "bspinput"].map(|ends| (ends.to_owned(), 7)).into(),
                objects: Objects { beside: beside.into(), ..Objects::default() },
                object: object("mp4"),
                size: ByteSize::from_bytes(5),
                file_modified: modified,
                etag: "9b2cf535f27731c974343645a3985328-19".to_owned(),
                crc64nvme: Some(0x1234_5678_9abc_def0),
                uploaded: modified,
                verified: true,
                left: Vec::new(),
            };
            let addon = AddonId::new(name_in_sidecars(addon)).unwrap();
            own.copies.push(copy.into_copy_of(addon, "NAS"));
        }
        library::write_new(&library, &own, &video).unwrap();
    }
}

/// What the host holds at rest once two storages have read the library: `BSP_CLIPS` made-up clips
/// in the profile's own folder.
#[test]
#[ignore = "measure: a host at rest with two storages"]
fn a_host_at_rest_with_two_storages() {
    let count: u128 = given("BSP_CLIPS").to_str().unwrap().parse().unwrap();
    let (paths, folder) = (paths(), programs());
    let ids = ["share-one", "share-two"];
    if !paths.clips_dir().join("counter-strike-2").exists() {
        fill(&paths, count, ids);
    }
    let engine = Engine::new().unwrap();
    let mut packages = Vec::new();
    for id in ids {
        packages.push((id, keeps_clips_in(&folder.join(format!("nas-{id}")))));
    }
    packages.push(("lists", (module::page(), module::showing(10, ""))));
    for (id, (setup, module)) in packages {
        std::fs::create_dir_all(folder.join(format!("nas-{id}"))).unwrap();
        let own = folder.join(SHIPPED_FOLDER).join(id);
        write_package(&own, id, &module, setup);
        std::fs::write(own.join(COMPILED_FILE), engine.compile(&module).unwrap()).unwrap();
    }
    Choices::default().save(&paths).unwrap();
    let running = Running::start(folder);
    let app = app();
    app.until(|notice| matches!(notice, FromHost::Welcome { .. }).then_some(()));
    println!("{count} clips; the add-ons off: {}", running.memory());

    // Another program may ask for a clip whatever the gates say: the storage reads the library.
    let asks = |id: &str| {
        let (seen, events) = std::sync::mpsc::channel();
        let pipe = storage_pipe_name(id).unwrap();
        let client = loop {
            let seen = seen.clone();
            let client = StorageClient::connect(&pipe, move |event| drop(seen.send(event)));
            if let Ok(client) = client {
                break client;
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        let clip = Some(bsp_model::ids::ClipId::from_u128(2).to_string());
        client.send(&ToStorage::Invoke { job: 1, action: UPLOAD_NOW.to_owned(), clip }).unwrap();
        let done = |event| matches!(event, StorageEvent::Notice(FromStorage::Done { .. }));
        while !done(events.recv().unwrap()) {}
        // It reads after its answer.
        std::thread::sleep(Duration::from_secs(3));
    };
    for id in ids {
        app.start(id);
        println!("  {id} on: {}", running.memory());
        asks(id);
        println!("  {id} has read the library: {}", running.memory());
    }
    for _ in 0..3 {
        ids.into_iter().for_each(asks);
    }
    println!("  each three times more: {}", running.memory());
    app.start("lists");
    // The host reads the whole list for it; the clips of a real game are too many for the module.
    app.show(1, "lists", "page", About::Library("no game".to_owned()));
    app.shown(1);
    println!("  a view of the library: {}", running.memory());
    app.send(ToHost::Hide(ViewId(1)));
    app.state("lists", |own| own.condition == Condition::Resting);
    std::thread::sleep(Duration::from_secs(15));
    println!("  and after it closed: {}", running.memory());
}
