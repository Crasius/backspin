//! A clip's public link in the library, with Backspin Cloud itself at the app's line to the host
//! and its service in the test: "Share link" stands under Play and shares in the quality the
//! add-on suggests, the others stand beside it, the clip's card names each step of the job, the
//! menu stops it, and the address the job ends with is on the clipboard with the toast that says so
//! and opens it. The card then carries the link's mark. On a selection the clicked clip alone is
//! shared.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use backspin_contract::clip::{ClipId as Shared, Time};
use backspin_contract::link::{FromHost, ToHost};
use backspin_contract::op::{Fault, HttpReply, HttpRequest, Op};
use backspin_contract::storage::{
    ComesTo, Making, MakingStep, Plays, Published, Quality, StorageOp,
};
use backspin_contract::{Blob, answer};
use bsp_ipc::storage::message::ToStorage;
use bsp_model::addon::AddonId;
use bsp_model::ids::ClipId;
use bsp_model::settings::Theme;
use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};
use serde_json::json;
use ui_base::platform::opened_links;
use ui_theme::test_support::shots;
use ui_theme::toasts::Severity;
use ui_view::Link;

use super::copies_walkthrough::{cloud, with_copy};
use super::{Clip, Stage, World, shots_on};
use crate::app::addons::fake::{self, FakeDial};
use crate::app::addons::link::LinkState;
use crate::app::host::line::{Line, State, kept};
use crate::app::host::{HostParts, Wake};

/// The add-on's id, and the storage of the copy on clip 2.
const CLOUD: &str = "backspin-cloud";
const COPY_AT: &str = "cloud-s3";
const SHARE: &str = "Share link";
const LINK: &str = "https://cloud.backspin-clips.com/s/abc";
/// The link and the file it plays, as the service names both.
const VIDEO: &str = "0d9a7f5e-0000-4000-8000-000000000001";
/// Longer than what the add-on knows counts as new when a menu opens.
const LATER: i64 = 60 * 60 * 1000;

/// The service: a plan with links, and the links there are.
#[derive(Clone, Default)]
struct Service {
    has_link: Rc<Cell<bool>>,
    is_blocked: Rc<Cell<bool>>,
}

impl Service {
    fn answer(&self, request: &HttpRequest) -> Result<Blob, Fault> {
        let path = request.url.split("/api/v1/").nth(1).unwrap();
        let body = match (request.method.as_str(), path) {
            ("GET", "account") => json!({
                "email": "ada@example.com",
                "accountPage": "https://cloud.backspin-clips.com/account",
                "plan": { "gigabytes": 250, "status": "Active", "canShare": true },
            }),
            ("GET", "storage") => {
                json!({ "usedBytes": 0, "limitBytes": 250_000_000_000_u64, "deletionAt": null })
            }
            ("GET", "shares") if self.has_link.get() => json!({ "shares": [{
                "id": VIDEO, "objectId": VIDEO, "url": LINK, "blocked": self.is_blocked.get(),
            }] }),
            ("GET", "shares") => json!({ "shares": [] }),
            ("POST", "shares") => {
                self.has_link.set(true);
                json!({ "id": VIDEO, "url": LINK })
            }
            other => panic!("the service is not asked for {other:?}"),
        };
        let body = Blob(body.to_string().into_bytes());
        Ok(answer::REPLY.write(&HttpReply { status: 200, headers: Vec::new(), body }))
    }
}

/// The app's line to the add-on at work.
struct Staged(bsp_addon_stage::Stage, Wake);

impl Link for Staged {
    fn send(&self, message: ToHost) {
        self.0.send(message);
        if self.0.is_waiting() {
            (self.1)();
        }
    }

    fn receive(&self) -> Option<FromHost> {
        self.0.receive()
    }
}

impl Line for Staged {
    fn state(&self) -> State {
        State::Up
    }

    fn start(&self) {}

    fn rest(&self) {}
}

/// The app with the add-on, which is signed in to `service`.
struct Shares {
    app: Stage,
    host: bsp_addon_stage::Stage,
    service: Service,
}

/// The storage of clip 2's copy: it has nothing to offer in a menu.
fn storage() -> Arc<FakeDial> {
    FakeDial::new(Arc::new(|message: &ToStorage| match message {
        ToStorage::Hello { .. } => fake::hello(COPY_AT),
        ToStorage::ClipActions { ask, clips, .. } => fake::offers(*ask, clips, |_| None),
        _ => Vec::new(),
    }))
}

/// The add-on at work beside the one for collections and tags, set up as the user had it in the
/// program before it.
fn host(world: &World, now: Time, service: &Service) -> bsp_addon_stage::Stage {
    let paths = world.scratch.paths();
    let folder = paths.addon_dir(&AddonId::new(CLOUD).unwrap());
    std::fs::create_dir_all(&folder).unwrap();
    let account = "account-b5fc85e55755f9e0d030a10ab4429b6b";
    let before = json!({ "account": account, "link_quality": "balanced" });
    std::fs::write(folder.join("settings.json"), before.to_string()).unwrap();
    let host = bsp_addon_stage::Stage::new(paths, now);
    host.sign_in_before("backspin-cloud.sign-in");
    let service = service.clone();
    host.outside(move |op| match op {
        Op::Http(request) => Some(service.answer(request)),
        _ => None,
    });
    let [original, high, balanced, small] =
        ["1440p120 · 212 MB", "1440p120 · 101 MB", "1080p60 · 41 MB", "1080p60 · 21 MB"]
            .map(str::to_owned);
    let comes_to = ComesTo { original, high, balanced, small };
    host.set_plays(Plays { is_reached: true, comes_to, ..Plays::default() });
    host.with::<backspin_cloud::TheAddon>(CLOUD, "Backspin Cloud", "cloud")
        .with::<organise::TheAddon>("organise", "Collections and tags", "stack")
}

fn started(world: World, service: Service) -> Shares {
    let mut parts = world.parts();
    let now = Time(parts.clock.wall_now().as_unix_millis());
    let host = host(&world, now, &service);
    let line = host.clone();
    parts.host = HostParts {
        line: Box::new(move |wake| -> Box<dyn Line> { Box::new(Staged(line, wake)) }),
        kept: Box::new(kept::Nothing),
        starts: true,
        programs: None,
    };
    let dial = storage();
    parts.addons = cloud(&dial);
    let mut app = world.start_with(parts);
    dial.set_wake(app.wakes.wake());
    app.until("the storage to be ready", |app| {
        app.addons.link(COPY_AT).is_some_and(|link| link.state() == LinkState::Ready)
    });
    app.settle();
    Shares { app, host, service }
}

impl Shares {
    /// Draws what the host or the service changed.
    fn settle(&mut self) {
        self.app.wakes.wake()();
        self.app.settle();
    }

    fn open_menu(&mut self) {
        self.app.harness.get_by_label_contains("Round 2,").click_secondary();
        self.app.settle();
    }

    /// The links the app was asked to make the files for since the last look.
    fn asked(&self) -> Vec<(Shared, Quality)> {
        let asked = self.host.asked_storages().into_iter().filter_map(|op| match op {
            StorageOp::Publish { clip, quality } => Some((clip, quality)),
            _ => None,
        });
        asked.collect()
    }

    /// Shares the clip as Small, or with a click on the entry itself.
    fn share(&mut self, as_small: bool) {
        self.open_menu();
        if as_small {
            self.item(Role::MenuItem, SHARE).hover();
            self.app.settle();
            self.item(Role::MenuItemCheckBox, "Balanced").hover();
            self.app.settle();
            self.shoot("share-menu");
            self.item(Role::MenuItemCheckBox, "Small").click();
        } else {
            self.item(Role::MenuItem, SHARE).click();
        }
        self.app.settle();
    }

    fn item<'a>(&'a self, role: Role, label: &'a str) -> egui_kittest::Node<'a> {
        self.app.harness.get_by_role_and_label(role, label)
    }

    /// The app is at this step of the link's files, and 42 % of it is done.
    fn goes(&mut self, does: MakingStep, at: u8) {
        self.host.storage_goes(&answer::MAKING.write(&Making { does, at, of: 3, part: 0.42 }));
        self.settle();
    }

    /// The files of the link lie at the storage.
    fn files_are_there(&self) {
        let files = Published { video: VIDEO.to_owned(), ..Published::default() };
        self.host.end_storage(&Ok(answer::PUBLISHED.write(&files)));
        self.app.wakes.wake()();
    }

    fn shoot(&mut self, name: &str) {
        if !shots_on() {
            return;
        }
        for (theme, suffix) in [(Theme::Light, "-light"), (Theme::Dark, "")] {
            ui_theme::theme::activate(&self.app.harness.ctx, theme);
            self.app.settle();
            let path = shots::save(&mut self.app.harness, &format!("{name}{suffix}")).unwrap();
            assert!(path.is_some_and(|path| path.is_file()));
        }
    }

    fn toasts(&self) -> Vec<(Severity, String)> {
        let standing = self.app.harness.state().toasts.standing();
        standing.map(|toast| (toast.severity(), toast.text().to_owned())).collect()
    }

    /// What a screen reader hears of the card of clip 2.
    fn card_says(&self) -> String {
        let card = self.app.harness.get_by_label_contains("Round 2,");
        card.accesskit_node().label().unwrap_or_default()
    }

    /// Where the entries of the open menu stand, and which of them rest.
    fn tops<const N: usize>(&self, labels: [&str; N]) -> [(f32, bool); N] {
        labels.map(|label| {
            let item = self.item(Role::MenuItem, label);
            (item.rect().top(), item.accesskit_node().is_disabled())
        })
    }
}

fn clip() -> Shared {
    Shared(ClipId::from_u128(2).as_u128())
}

#[test]
fn a_link_is_asked_for_shown_on_the_card_and_copied_when_it_is_there() {
    let world = World::new("link-made");
    let _entry = with_copy(&world);
    let _other = Clip::new(3).write(&world.scratch.paths());
    let mut own = started(world, Service::default());
    own.app.harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    own.app.settle();
    own.share(true);
    assert_eq!(own.asked(), [(clip(), Quality::Small)], "the clicked clip alone");

    for (at, does, said) in [
        (1, MakingStep::Encoding, "re-encoding the video: 42 %"),
        (2, MakingStep::Uploading, "uploading: 42 %"),
    ] {
        own.goes(does, at);
        let wanted = format!(", sharing, step {at} of 3: {said}");
        assert!(own.card_says().contains(&wanted), "{}", own.card_says());
        own.shoot(&format!("share-step-{at}"));
    }
    let shared = "shared: anyone with the link can watch it";
    assert!(!own.card_says().contains(shared));

    own.files_are_there();
    let mut clipboard = Vec::new();
    while own.toasts().is_empty() {
        own.app.wakes.drain();
        own.app.harness.step();
        let commands = &own.app.harness.output().platform_output.commands;
        clipboard.extend(commands.iter().filter_map(|command| match command {
            egui::OutputCommand::CopyText(text) => Some(text.clone()),
            _ => None,
        }));
    }
    assert_eq!(clipboard, [LINK], "the address is on the clipboard");
    let said = "Link copied. Anyone with it can watch the clip.".to_owned();
    assert_eq!(own.toasts(), [(Severity::Success, said)]);
    own.app.settle();
    own.shoot("share-toast");
    own.item(Role::Button, "Open link").click();
    own.app.settle();
    assert_eq!(opened_links(), [LINK], "the toast opens the link");
    assert!(own.card_says().contains(shared), "{}", own.card_says());
    own.shoot("share-copied");

    own.service.is_blocked.set(true);
    let now = own.app.harness.state().sources.clock.wall_now().as_unix_millis();
    own.host.set_now(Time(now + LATER));
    own.open_menu();
    assert!(own.card_says().contains("its link was blocked"), "{}", own.card_says());
}

/// While the service makes the link the card names the last of the steps.
#[test]
fn the_last_step_is_the_link_itself() {
    let world = World::new("link-last-step");
    let _entry = with_copy(&world);
    let _other = Clip::new(3).write(&world.scratch.paths());
    let mut own = started(world, Service::default());
    own.app.harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    own.app.settle();
    own.share(false);
    own.goes(MakingStep::Uploading, 2);
    // The service takes its time.
    own.host.outside(|_| None);
    own.files_are_there();
    own.app.settle();
    let wanted = ", sharing, step 3 of 3: creating the link";
    assert!(own.card_says().contains(wanted), "{}", own.card_says());
    own.shoot("share-step-3");
}

/// The entries about the link stand under Play from the menu's first frame and can be picked:
/// nothing below them moves when the add-on answers.
#[test]
fn the_menus_share_entries_stand_under_play_before_the_add_on_answers() {
    let world = World::new("link-places");
    let _entry = with_copy(&world);
    let service = Service::default();
    service.has_link.set(true);
    let mut own = started(world, service);
    own.host.end_storage(&Ok(answer::CLIPS_OF.write(&vec![(VIDEO.to_owned(), clip())])));
    own.settle();
    own.app.harness.get_by_label_contains("Round 2,").click_secondary();
    own.app.harness.run_steps(4);
    let labels = ["Play", "Copy link", "Stop sharing", "Select"];
    let before = own.tops(labels);
    assert!(before.is_sorted_by(|a, b| a.0 < b.0), "{before:?}");
    assert_eq!(before.map(|(_, rests)| rests), [false; 4]);
    own.app.settle();
    let after = own.tops(labels);
    assert_eq!(after.map(|(top, _)| top), before.map(|(top, _)| top), "nothing moved");
    assert!(after.iter().all(|(_, rests)| !rests), "{after:?}");
    own.shoot("share-menu-linked");
}

/// Regression ("One moment." on a resting entry): a click on "Share link" before the add-on
/// answered for the clip shares it, in the quality of the add-on's settings.
#[test]
fn a_clip_is_shared_before_the_add_on_answers() {
    let world = World::new("link-at-once");
    let _entry = with_copy(&world);
    let mut own = started(world, Service::default());
    own.app.harness.get_by_label_contains("Round 2,").click_secondary();
    own.app.harness.run_steps(4);
    own.shoot("share-at-once");
    own.item(Role::MenuItem, SHARE).click();
    own.app.settle();
    assert_eq!(own.asked(), [(clip(), Quality::Balanced)]);
}

#[test]
fn a_link_that_is_being_made_stops_from_the_clips_menu() {
    let world = World::new("link-stopped");
    let _entry = with_copy(&world);
    let mut own = started(world, Service::default());
    own.share(false);
    assert_eq!(own.asked(), [(clip(), Quality::Balanced)]);
    assert!(own.host.is_at_storage(CLOUD));
    own.open_menu();
    own.item(Role::MenuItem, "Stop making the link").click();
    own.app.settle();
    assert!(!own.host.is_at_storage(CLOUD), "the app is told to stop");
    assert_eq!(own.toasts(), [(Severity::Info, "No link was made.".to_owned())]);
}
