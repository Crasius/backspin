//! The end-to-end check of the add-on host with the real S3 add-on (rule `testing`, End to end):
//! the wired app in kittest, the add-on's program as its child, a local S3 server on loopback. The
//! user's way through it: set up a target on the add-on's page by keyboard, a clip goes up and its
//! card says "Also on …", "Remove from this PC" leaves it "Only on …", and it plays from the
//! bucket.
//!
//! # What it needs
//! - `BSP_ADDON_S3_EXE`: the add-on's program built with its test launch, `cargo build -p
//!   addon-cloud-s3 --features test-launch` (`target\debug\backspin-addon-cloud-s3.exe`). A build
//!   without it refuses the launch, so it never runs on the user's folders or keys.
//! - The local S3 server of `bsp-cloud`'s and the add-on's checks: `BSP_S3_TEST_ENDPOINT`
//!   (`http://127.0.0.1:<port>` and nothing else), `BSP_S3_TEST_ACCESS_KEY`,
//!   `BSP_S3_TEST_SECRET_KEY` and the bucket `BSP_S3_TEST_BUCKET` (else `backspin-e2e`), made
//!   by `bsp-cloud`'s own check.
//!
//! # What it keeps apart from the user's
//! The add-on runs on the world's temp folders, a pipe, a data pipe id, a marker and a key root
//! of this test (`addon_cloud_s3::TEST_LAUNCH`: nine parts joined by `|`, the add-on's format,
//! spelt here because the base links no add-on code). The page saves the keys under the key
//! root; the test deletes that credential at its end with `cmdkey`. The fake recorder reports no
//! game, and the add-on's clock runs [`SPEED`] times as fast, so the minute without a game and
//! the quiet line take seconds.
//!
//! # The page left alone
//! A second test needs only the add-on's program: it shows the add-on's page in the wired app and
//! checks that neither side asks for a frame once it rests. `e2e_measure` prints the CPU of both.

use std::os::windows::process::CommandExt as _;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bsp_model::addon::AddonId;
use bsp_model::ids::ClipId;
use bsp_model::settings::Settings;
use bsp_model::stats::RecorderState;
use bsp_store::addons::Discovered;
use bsp_store::library::ClipEntry;
use egui::Key;
use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};
use ui_player::PlayerState;

use super::play;
use crate::app::App;
use crate::app::addons::dial::PipeDial;
use crate::app::addons::link::{Addon, LinkState};
use crate::app::addons::view::page::{OpenView, PageState};
use crate::app::nav::Page;
use crate::app::parts::AddonParts;
use crate::app::walkthrough::clips::Clip;
use crate::app::walkthrough::{Stage, World};

const ID: &str = "cloud-s3";
/// The add-on's clock against real time (module doc).
const SPEED: u32 = 10;
/// No console window for the add-on's program (`CREATE_NO_WINDOW`).
pub(super) const NO_WINDOW: u32 = 0x0800_0000;
/// The environment variable of the add-on's test launch (`addon_cloud_s3::TEST_LAUNCH`).
const TEST_LAUNCH: &str = "BSP_ADDON_S3_TEST_LAUNCH";

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("{name} is set (module doc)"))
}

/// The add-on's program as the child of this test; killed at the end.
#[derive(Default)]
pub(super) struct Program(pub(super) Mutex<Option<Child>>);

impl Drop for Program {
    fn drop(&mut self) {
        if let Some(child) = self.0.lock().unwrap().as_mut() {
            let _gone = child.kill();
            let _reaped = child.wait();
        }
    }
}

/// The test's credential, deleted at the end whether the test passed or not.
struct Credential(String);

impl Drop for Credential {
    #[expect(clippy::disallowed_methods, reason = "a test, not the UI thread, waits for cmdkey")]
    fn drop(&mut self) {
        let _absent = Command::new("cmdkey")
            .arg(format!("/delete:{}", self.0))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

/// Whether Windows' Credential Manager holds a generic credential named `name`. `cmdkey` says
/// it in the system's language; its heading ends in "`name`:", and only a stored credential
/// adds a line that ends in the name itself.
#[expect(clippy::disallowed_methods, reason = "a test, not the UI thread, waits for cmdkey")]
fn credential_exists(name: &str) -> bool {
    let listed = Command::new("cmdkey").arg(format!("/list:{name}")).output().unwrap();
    String::from_utf8_lossy(&listed.stdout).lines().any(|line| line.trim_end().ends_with(name))
}

/// The local S3 server (module doc, What it needs).
struct Server {
    endpoint: String,
    access: String,
    secret: String,
    bucket: String,
}

impl Server {
    fn from_env() -> Self {
        let endpoint = env("BSP_S3_TEST_ENDPOINT");
        assert!(endpoint.starts_with("http://127.0.0.1:"), "loopback only: {endpoint}");
        Self {
            endpoint,
            access: env("BSP_S3_TEST_ACCESS_KEY"),
            secret: env("BSP_S3_TEST_SECRET_KEY"),
            bucket: std::env::var("BSP_S3_TEST_BUCKET").unwrap_or_else(|_| "backspin-e2e".into()),
        }
    }
}

/// This test's names for the add-on (module doc, What it keeps apart).
pub(super) struct Names {
    addon_pipe: String,
    key_root: String,
    /// The credential the page saves for the first target, `main`.
    credential: String,
    prefix: String,
}

impl Names {
    pub(super) fn new() -> Self {
        let pid = std::process::id();
        let key_root = format!("BackspinTest/app-e2e/{pid}");
        Self {
            addon_pipe: format!(r"\\.\pipe\Backspin.test.app-e2e.{pid}"),
            credential: format!("{key_root}/main"),
            key_root,
            prefix: format!("app-e2e-{pid}"),
        }
    }
}

/// The world: one real clip from 40 days ago whose video was last written an hour ago, the
/// add-on switched on, a recorder that reports no game.
pub(super) fn world() -> (World, ClipEntry) {
    let world = World::new("addon-e2e");
    let entry = Clip::new(1).real().days_ago(40).write(&world.scratch.paths());
    let video = std::fs::File::options().write(true).open(&entry.video_path).unwrap();
    let written = video.metadata().unwrap().modified().unwrap();
    video.set_modified(written - Duration::from_secs(3_600)).unwrap();
    let mut settings = Settings::default();
    settings.addons.set_enabled(AddonId::cloud_s3(), true);
    world.write_settings(&settings);
    world.recorder.set_status(RecorderState::WaitingForGame, Vec::new());
    world.recorder.serve();
    (world, entry)
}

/// The add-on as the app finds and dials it: its shipped manifest, its program started on the
/// test's launch for `world` and kept in `program`, its pipe the launch's.
pub(super) fn addon(world: &World, names: &Names, program: &Arc<Program>) -> AddonParts {
    let exe = PathBuf::from(env("BSP_ADDON_S3_EXE"));
    let paths = world.scratch.paths();
    let pid = std::process::id();
    let launch = [
        paths.config_dir().display().to_string(),
        paths.local_dir().display().to_string(),
        paths.clips_dir().display().to_string(),
        world.recorder.recorder().pipe,
        names.addon_pipe.clone(),
        format!("s3-app-e2e-{pid}"),
        format!("test.app-e2e.{pid}"),
        names.key_root.clone(),
        SPEED.to_string(),
    ]
    .join("|");
    let folder = exe.parent().unwrap().to_path_buf();
    let started = Arc::clone(program);
    let start = Box::new(move |_: &Addon| {
        let child = Command::new(&exe)
            .env(TEST_LAUNCH, &launch)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(NO_WINDOW)
            .spawn()?;
        *started.0.lock().unwrap() = Some(child);
        Ok(())
    });
    let manifest = serde_json::from_str(include_str!("../../../../../addon-cloud-s3/addon.json"));
    let found = vec![Discovered { folder, manifest: Ok(manifest.unwrap()) }];
    let pipe = names.addon_pipe.clone();
    let dial = PipeDial { start, pipe: Box::new(move |_| Ok(pipe.clone())), start_wait: None };
    AddonParts { found, dial: Arc::new(dial) }
}

/// Sets the target up on the add-on's page by keyboard: a click on its title hands the view
/// the keyboard, Tab passes the pause switch to the provider, the last provider is "Other
/// S3-compatible", then region, endpoint, bucket, folder, the keys and "Save and test". Ends
/// once the add-on stored the keys.
fn set_up_target(stage: &mut Stage, server: &Server, names: &Names) {
    stage.open(Page::Addon(0));
    stage.until("the page to show", |app| {
        let open = app.addons_kept.page.map(|held| held.open);
        let view = open.and_then(|open| app.addons.view(open));
        view.is_some_and(|view| view.state() == PageState::Ready)
    });
    let top = ui_theme::theme::tokens::HEADER_HEIGHT;
    let title = egui::pos2(ui_theme::theme::tokens::SIDEBAR_WIDTH + 400.0, top + 39.0);
    stage.harness.event(egui::Event::PointerMoved(title));
    for pressed in [true, false] {
        stage.harness.event(egui::Event::PointerButton {
            pos: title,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    answered(stage);
    for key in [Key::Tab, Key::Tab, Key::Enter, Key::ArrowUp, Key::Enter] {
        press(stage, key);
    }
    let typed = [
        "us-east-1",
        &server.endpoint,
        &server.bucket,
        &names.prefix,
        &server.access,
        &server.secret,
    ];
    for text in typed {
        press(stage, Key::Tab);
        type_text(stage, text);
    }
    press(stage, Key::Tab);
    press(stage, Key::Enter);
    stage.until("the keys to be stored", |_| credential_exists(&names.credential));
}

/// The clip goes up and its card says where else it is; "Remove from this PC" leaves it only
/// there.
fn goes_up_and_leaves(stage: &mut Stage, entry: &ClipEntry) {
    stage.open(Page::Library);
    let id = entry.id;
    stage.until("the copy to be recorded", |app| {
        app.library.entry(id).is_some_and(|kept| !kept.sidecar.copies.is_empty())
    });
    stage.settle();
    assert!(card(stage).contains(", also on "), "{}", card(stage));
    stage.harness.get_by_label_contains("Round 1,").click_secondary();
    stage.until("the add-on's entries", |app| !app.addons.is_waiting());
    stage.settle();
    stage.harness.get_by_role_and_label(Role::MenuItem, "Remove from this PC").click();
    stage.until("the video to leave this PC", |app| !app.library.is_here(id));
    stage.settle();
    assert!(!entry.video_path.exists(), "the video went");
    assert!(card(stage).contains(", only on "), "{}", card(stage));
}

/// The clip plays from the bucket, nothing of it fetched before.
fn plays_from_the_bucket(stage: &Stage, id: ClipId) {
    let streamer = stage.harness.state().addons.streamer();
    let only = stage.harness.state().library.entry(id).unwrap().clone();
    let prepared = streamer.open(&only).unwrap();
    let (player, shown) = play(prepared.clip);
    assert_eq!(shown, PlayerState::Ready);
    drop(player);
    prepared.stream.close();
}

/// Presses `key` and waits for the view's answer.
fn press(stage: &mut Stage, key: Key) {
    stage.harness.key_press(key);
    answered(stage);
}

/// Types `text` into the view's focused field and waits for the view's answer.
fn type_text(stage: &mut Stage, text: &str) {
    stage.harness.event(egui::Event::Text(text.to_owned()));
    answered(stage);
}

/// The open page's view, once the frames that take the queued input sent it its frame-ins,
/// answered every one of them.
fn answered(stage: &mut Stage) {
    stage.harness.step();
    stage.until("the view to answer", |app| {
        let open = app.addons_kept.page.map(|held| held.open);
        let view = open.and_then(|open| app.addons.view(open)).and_then(OpenView::view);
        view.is_some_and(crate::app::addons::view::View::answered_all)
    });
}

/// The card of clip 1, as a screen reader hears it.
fn card(stage: &Stage) -> String {
    let node = stage.harness.get_by_label_contains("Round 1,");
    node.accesskit_node().label().unwrap_or_default().to_lowercase()
}

/// The wired app on the add-on's page, at rest: the view answered every frame-in and asks for no
/// frame.
pub(super) fn page_at_rest(names: &Names, program: &Arc<Program>) -> Stage {
    let (world, _entry) = world();
    let mut parts = world.parts();
    parts.addons = addon(&world, names, program);
    let mut stage = world.start_with(parts);
    stage.until("the add-on to be ready", |app| {
        app.addons.link(ID).is_some_and(|link| link.state() == LinkState::Ready)
    });
    stage.open(Page::Addon(0));
    stage.until("the page to show", |app| {
        let open = app.addons_kept.page.map(|held| held.open);
        open.and_then(|open| app.addons.view(open)).map(OpenView::state) == Some(PageState::Ready)
    });
    stage.settle();
    stage.until("the page to rest", page_rests);
    stage
}

fn page_rests(app: &App) -> bool {
    let open = app.addons_kept.page.map(|held| held.open);
    let view = open.and_then(|open| app.addons.view(open)).and_then(OpenView::view);
    view.is_some_and(crate::app::addons::view::View::rests)
}

/// Regression: with the S3 add-on's page shown and nothing happening, the shipped app's UI thread
/// used 350–400 ms CPU per second, as every paint list asked for the next frame. On a page at rest
/// a frame of the app asks for no other, and the view stays at rest over it.
#[test]
#[ignore = "addon: needs the add-on's program with its test launch (module doc)"]
fn addon_the_app_on_the_add_ons_page_left_alone_asks_for_no_frame() {
    let (names, program) = (Names::new(), Arc::new(Program::default()));
    let mut stage = page_at_rest(&names, &program);
    let asked = stage.count_repaints();
    for _ in 0..10 {
        stage.harness.step();
        assert!(page_rests(stage.harness.state()), "the frame woke the view");
    }
    assert_eq!(asked.load(Ordering::SeqCst), 0, "a page at rest asked for a frame");
}

#[test]
#[ignore = "net: needs the add-on's program with its test launch and the local S3 server"]
fn net_the_wired_app_sets_up_a_target_uploads_removes_and_plays_from_the_bucket() {
    let (server, names) = (Server::from_env(), Names::new());
    assert!(!credential_exists(&names.credential), "a clean start");
    let credential = Credential(names.credential.clone());
    let (world, entry) = world();
    let program = Arc::new(Program::default());
    let mut parts = world.parts();
    parts.addons = addon(&world, &names, &program);
    let mut stage = world.start_with(parts);
    stage.until("the add-on to be ready", |app| {
        app.addons.link(ID).is_some_and(|link| link.state() == LinkState::Ready)
    });
    set_up_target(&mut stage, &server, &names);
    goes_up_and_leaves(&mut stage, &entry);
    plays_from_the_bucket(&stage, entry.id);
    drop(stage);
    drop(program);
    drop(credential);
    assert!(!credential_exists(&names.credential), "the test's credential went");
}
