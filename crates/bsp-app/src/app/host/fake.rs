//! A host that a test plays: it answers as the real one does, from add-ons written down here, and
//! notes what it was told.
//!
//! - It says what there is when it is started, shows the view a test gave a piece, and follows a
//!   switch, a permission and settings with a new list, as the host does.
//! - The add-ons are made for the pictures: names, sentences and settings of the length real ones
//!   have.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::rc::Rc;

use backspin_contract::drawing::Drawing;
use backspin_contract::link::{AddonState, Condition, FromHost, JobState, ToHost};
use backspin_contract::message::ViewId;
use backspin_contract::package::{
    Matter, Other, Package, Permission, Rule, Setting, SettingChoice, SettingKind, SettingValue,
    SettingValues, Setup, Wish,
};
use backspin_contract::place::{Content, Contribution, Place};
use backspin_contract::view::{Icon, Node};
use backspin_contract::{Blob, decode, encode};
use bsp_store::packages::needs;
use ui_view::Link;

use super::HostParts;
use super::line::{Line, State, kept, needs_host};
use super::manage::others::stands;

/// The host a test plays; clones are the same one.
#[derive(Clone, Default)]
pub struct FakeHost(Rc<Inner>);

#[derive(Default)]
struct Inner {
    addons: RefCell<Vec<AddonState>>,
    /// What a piece shows, by `<add-on>/<contribution>`.
    views: RefCell<HashMap<String, Content>>,
    says: RefCell<VecDeque<FromHost>>,
    told: RefCell<Vec<ToHost>>,
    shown: RefCell<Vec<(ViewId, String)>>,
    revision: Cell<u64>,
    is_up: Cell<bool>,
    /// The number of its line ([`State::Up`]).
    line: Cell<u64>,
    down: RefCell<Option<String>>,
    /// It keeps its word on what changed to itself ([`FakeHost::hold`]).
    is_held: Cell<bool>,
    /// What the app speaks; empty before it said so.
    language: RefCell<String>,
}

impl FakeHost {
    pub fn new(addons: Vec<AddonState>) -> Self {
        let host = Self::default();
        *host.0.addons.borrow_mut() = addons;
        host
    }

    /// What the piece `<add-on>/<contribution>` shows.
    pub fn with_view(self, piece: &str, node: Node) -> Self {
        self.with_content(piece, Content::View(node))
    }

    /// What the piece `<add-on>/<contribution>` answers.
    pub fn with_content(self, piece: &str, content: Content) -> Self {
        self.0.views.borrow_mut().insert(piece.to_owned(), content);
        self
    }

    /// The piece `<add-on>/<contribution>`, which is on the screen, shows `node` from now on.
    pub fn now_shows(&self, piece: &str, node: Node) {
        self.0.views.borrow_mut().insert(piece.to_owned(), Content::View(node));
        let shown = self.0.shown.borrow();
        for (view, _) in shown.iter().filter(|(_, own)| own == piece) {
            self.show(*view, piece);
        }
    }

    /// The piece `<add-on>/<contribution>` is a layer over the picture that shows `drawing` on
    /// each of the `count` frames it is asked for at once.
    pub fn with_layer(self, piece: &str, drawing: &Drawing, count: usize) -> Self {
        let frames = Content::Frames(vec![drawing.clone(); count]);
        self.0.views.borrow_mut().insert(piece.to_owned(), frames);
        self
    }

    /// The host does not start, for this reason.
    pub fn down(self, why: &str) -> Self {
        *self.0.down.borrow_mut() = Some(why.to_owned());
        self
    }

    /// The add-ons as they are now.
    pub fn addons(&self) -> Vec<AddonState> {
        self.0.addons.borrow().clone()
    }

    /// What an app that starts now gets: the host greets it anew.
    pub fn parts(&self) -> HostParts {
        self.rest();
        let host = self.clone();
        let starts = self.0.addons.borrow().iter().any(|addon| addon.is_on);
        HostParts {
            line: Box::new(move |_| Box::new(host)),
            kept: Box::new(kept::Nothing),
            starts,
            programs: None,
        }
    }

    /// Whether the host runs.
    pub fn is_up(&self) -> bool {
        self.0.is_up.get()
    }

    /// These are its add-ons from now on.
    pub fn is_now(&self, addons: Vec<AddonState>) {
        *self.0.addons.borrow_mut() = addons;
        self.list();
    }

    pub fn say(&self, message: FromHost) {
        self.0.says.borrow_mut().push_back(message);
    }

    /// Another host came in its place, and has not said Welcome yet.
    pub fn is_another(&self) {
        self.0.line.set(self.0.line.get() + 1);
    }

    pub fn jobs(&self, jobs: Vec<JobState>) {
        self.say(FromHost::Jobs(jobs));
    }

    /// What it was told and did not look at yet.
    pub fn take_told(&self) -> Vec<ToHost> {
        self.0.told.take()
    }

    /// The program of `addon` ends, for the reason `why`.
    pub fn stop(&self, addon: &str, why: &str) {
        self.change(addon, |own| own.condition = Condition::Stopped(why.to_owned()));
    }

    /// From here on a change is confirmed by [`Self::confirm`] alone.
    pub fn hold(&self) {
        self.0.is_held.set(true);
    }

    pub fn confirm(&self) {
        self.0.is_held.set(false);
        self.list();
    }

    fn list(&self) {
        if self.0.is_held.get() {
            return;
        }
        self.say(FromHost::Addons(self.said()));
    }

    /// The add-ons as the host says them: in the app's language, and those that lack another one rest.
    fn said(&self) -> Vec<AddonState> {
        let mut addons = self.0.addons.borrow().clone();
        let language = self.0.language.borrow();
        for own in &mut addons {
            own.package = own.package.in_language(&language);
        }
        let name = |id: &str| {
            let own = addons.iter().find(|own| own.package.id == id)?;
            Some(own.package.name.clone())
        };
        let resting = needs::resting(&stands(&addons)).into_iter();
        let resting: Vec<_> = resting
            .map(|(id, rests)| {
                let line = needs::line(&id, &rests, name);
                (id, rests, line)
            })
            .collect();
        for (id, rests, line) in resting {
            for own in addons.iter_mut().filter(|own| own.package.id == id) {
                own.condition = Condition::Cannot(line.clone());
                own.rests = Some(rests.clone());
            }
        }
        addons
    }

    fn change(&self, id: &str, change: impl FnOnce(&mut AddonState)) {
        let mut addons = self.0.addons.borrow_mut();
        if let Some(addon) = addons.iter_mut().find(|addon| addon.package.id == id) {
            change(addon);
        }
        drop(addons);
        self.list();
    }

    fn show(&self, view: ViewId, piece: &str) {
        if let Some(content) = self.0.views.borrow().get(piece) {
            let revision = self.0.revision.get() + 1;
            self.0.revision.set(revision);
            self.say(FromHost::Shown { view, revision, content: Blob(encode(content)) });
        }
    }
}

impl Link for FakeHost {
    fn send(&self, message: ToHost) {
        if !self.is_up() && !needs_host(&message) {
            return;
        }
        self.start();
        match &message {
            ToHost::Show { view, addon, contribution, .. } => {
                let piece = format!("{addon}/{contribution}");
                self.show(*view, &piece);
                self.0.shown.borrow_mut().push((*view, piece));
            }
            ToHost::Language(tag) => {
                self.0.language.borrow_mut().clone_from(tag);
                self.list();
            }
            ToHost::Switch { addon, is_on } => self.change(addon, |addon| {
                addon.is_on = *is_on;
                addon.condition = Condition::Resting;
            }),
            ToHost::Reload { addon } => {
                self.change(addon, |addon| addon.condition = Condition::Working);
            }
            ToHost::Remove { addon } => {
                let mut addons = self.0.addons.borrow_mut();
                if let Some(own) = addons.iter().find(|own| own.package.id == *addon)
                    && !own.folder.is_empty()
                {
                    let folder = std::path::Path::new(&own.folder);
                    if let Err(error) = bsp_store::packages::uninstall(folder) {
                        self.say(FromHost::Failed {
                            addon: addon.clone(),
                            what: "uninstall".to_owned(),
                            text: error.to_string(),
                            detail: String::new(),
                        });
                        return;
                    }
                    bsp_store::packages::sweep_package(folder);
                }
                addons.retain(|own| own.package.id != *addon);
                drop(addons);
                self.list();
            }
            ToHost::SetSecrets { addon, values } => self.change(addon, |addon| {
                for (name, value) in values {
                    addon.secrets.retain(|own| own != name);
                    if !value.is_empty() {
                        addon.secrets.push(name.clone());
                    }
                }
            }),
            ToHost::SaveSettings { addon, game, values } => {
                type Changed = BTreeMap<String, Option<SettingValue>>;
                self.change(addon, |addon| {
                    let own = match game {
                        Some(game) => addon.games.entry(game.clone()).or_default(),
                        None => &mut addon.settings,
                    };
                    let mut all: Changed = decode(&own.0).unwrap_or_default();
                    all.extend(decode::<Changed>(&values.0).unwrap_or_default());
                    all.retain(|_, value| value.is_some());
                    *own = Blob(encode(&all));
                });
            }
            _ => {}
        }
        self.0.told.borrow_mut().push(message);
    }

    fn receive(&self) -> Option<FromHost> {
        self.0.says.borrow_mut().pop_front()
    }
}

impl Line for FakeHost {
    fn state(&self) -> State {
        match &*self.0.down.borrow() {
            Some(why) => State::Down(why.clone().into()),
            None if self.0.is_up.get() => State::Up(self.0.line.get()),
            None => State::Quiet,
        }
    }

    fn start(&self) {
        if self.0.down.borrow().is_none() && !self.0.is_up.replace(true) {
            self.is_another();
            let addons = self.said();
            self.say(FromHost::Welcome { contract: backspin_contract::CONTRACT, addons });
        }
    }

    fn rest(&self) {
        self.0.is_up.set(false);
    }
}

fn may(permission: Permission, reason: &str) -> Wish {
    Wish { permission, reason: reason.to_owned() }
}

pub fn addon(id: &str, (name, icon): (&str, &str), description: &str, setup: Setup) -> AddonState {
    let package = Package {
        id: id.to_owned(),
        name: name.to_owned(),
        version: "1.2.0".to_owned(),
        contract: backspin_contract::CONTRACT,
        description: description.to_owned(),
        author: "northbyte".to_owned(),
        icon: Some(Icon(icon.to_owned().into())),
        has_code: true,
        setup,
        ..Package::default()
    };
    AddonState { package, is_on: true, is_ours: true, ..AddonState::default() }
}

/// A shipped add-on that keeps clips elsewhere, with a page in the settings. Its engine is there
/// while it is on.
pub fn storage(id: &str, name: &str, is_on: bool) -> AddonState {
    let setup = Setup {
        contributions: vec![
            Contribution::new("place", Place::Storage, name),
            Contribution::new("settings", Place::Settings, name),
        ],
        permissions: vec![may(Permission::SendClips, "keep a copy of your clips there")],
        ..Setup::default()
    };
    let storage = Some(bsp_store::packages::name_in_sidecars(id).to_owned());
    AddonState { is_on, storage, ..addon(id, (name, "cloud"), "Keeps clips.", setup) }
}

/// The S3 storage as it ships, in its own words, so the pages show what the user sees.
pub fn private_cloud(is_on: bool) -> AddonState {
    let mut own = storage("s3-storage", "Private Cloud", is_on);
    let package = &mut own.package;
    package.description =
        "Uploads older clips to your own S3 storage and plays them from there.".to_owned();
    package.version = "0.7.3".to_owned();
    package.author = "Backspin".to_owned();
    package.setup.rules = vec![
        rule(Matter::Network, "Connects only to the S3 storage you enter."),
        rule(Matter::Clips, "Uploads the clips your rules pick and those you pick yourself."),
        rule(
            Matter::RemoveVideos,
            "Only after a checked upload, and only if you set it up or ask for it.",
        ),
        rule(Matter::Credentials, "Keeps the keys of your storage in Windows' Credential Manager."),
        rule(
            Matter::Background,
            "Keeps uploading when the Backspin window is closed. Automatic uploads wait while a \
             game runs.",
        ),
    ];
    own
}

pub fn rule(about: Matter, rule: &str) -> Rule {
    Rule { about, rule: rule.to_owned() }
}

fn game(id: &str, name: &str, description: &str) -> AddonState {
    let setup = Setup {
        games: vec!["{}".to_owned()],
        needs: vec!["backspin.matches/1".to_owned()],
        contributions: vec![Contribution::new("mode", Place::Card, "")],
        permissions: vec![may(Permission::Game, "know when you get a kill")],
        ..Setup::default()
    };
    addon(id, (name, "game-controller"), description, setup)
}

/// Notes to a match, which stand in another add-on and may go to a third.
pub fn notes() -> AddonState {
    let other = |[addon, name, from, why]: [&str; 4]| {
        let [addon, name, from, why] = [addon, name, from, why].map(str::to_owned);
        Other { addon, name, from, why }
    };
    let league = ["league", "League of Legends", "1.2", "to show your notes beside each match"];
    let discord = ["discord", "Discord", "1.0", "to send a note with its clip"];
    let setup = Setup {
        contributions: vec![Contribution::new("notes", Place::Region("league/match".into()), "")],
        needs_addons: vec![other(league)],
        goes_with: vec![other(discord)],
        ..Setup::default()
    };
    addon("notes", ("Match Notes", "pencil-simple"), "Your notes to each match.", setup)
}

/// The settings of Highlights: one of every kind.
pub fn settings() -> Vec<Setting> {
    let text = |text: &str| SettingValue::Text(text.to_owned());
    vec![
        Setting {
            key: "by_itself".to_owned(),
            label: "Make a film after each evening".to_owned(),
            hint: "Of the best moments since the last one.".to_owned(),
            kind: SettingKind::Switch,
            default: SettingValue::Switch(true),
            ..Setting::default()
        },
        Setting {
            key: "longest".to_owned(),
            label: "At most".to_owned(),
            kind: SettingKind::Number { min: 15.0, max: 300.0, step: 5.0, unit: "s".to_owned() },
            default: SettingValue::Number(60.0),
            needs: Some("by_itself".to_owned()),
            ..Setting::default()
        },
        Setting {
            key: "longest_clip".to_owned(),
            label: "At most".to_owned(),
            group: "Each clip".to_owned(),
            is_per_game: true,
            kind: SettingKind::Number { min: 1.0, max: 30.0, step: 1.0, unit: "s".to_owned() },
            default: SettingValue::Number(8.0),
            ..Setting::default()
        },
        Setting {
            key: "order".to_owned(),
            label: "Order".to_owned(),
            kind: SettingKind::Choice {
                choices: [("Best", "The best last"), ("Time", "As they happened")]
                    .map(|(value, label)| SettingChoice {
                        value: value.to_owned(),
                        label: label.to_owned(),
                        ..SettingChoice::default()
                    })
                    .to_vec(),
            },
            default: text("Best"),
            ..Setting::default()
        },
        Setting {
            key: "folder".to_owned(),
            label: "Music from".to_owned(),
            kind: SettingKind::Folder,
            default: text(""),
            ..Setting::default()
        },
    ]
}

/// Every add-on of the pictures, one with a problem.
#[expect(clippy::too_many_lines, reason = "the played add-ons, one after the other")]
pub fn addons() -> Vec<AddonState> {
    let matches = Setup {
        contributions: vec![
            Contribution::new("matches", Place::Page, "Match history"),
            Contribution::new("wall", Place::Wall, "By match"),
            Contribution::new("card", Place::Card, ""),
            Contribution::new("panel", Place::PlayerPanel, "Match"),
        ],
        provides: vec!["backspin.matches/1".to_owned()],
        ..Setup::default()
    };
    let highlights = Setup {
        contributions: vec![
            Contribution::new("film", Place::ClipMenu, "Make a highlight film"),
            Contribution {
                key: Some("Ctrl+H".to_owned()),
                ..Contribution::new("new", Place::Command, "Make a highlight film")
            },
        ],
        permissions: vec![
            may(Permission::MakeClips, "put the finished film into your library"),
            may(Permission::Files("music:".to_owned()), "find music for the film"),
        ],
        settings: settings(),
        ..Setup::default()
    };
    let discord = Setup {
        contributions: vec![Contribution::new("send", Place::ClipMenu, "Send to Discord")],
        permissions: vec![
            may(Permission::Internet("discord.com".to_owned()), "post the clip in your channel"),
            may(Permission::SendClips, "post the clip you picked, and only that one"),
        ],
        settings: vec![Setting {
            key: "webhook".to_owned(),
            label: "Address of your channel".to_owned(),
            hint: "Channel settings, Integrations, Webhooks.".to_owned(),
            kind: SettingKind::Secret {
                placeholder: "https://discord.com/api/webhooks/…".to_owned(),
            },
            ..Setting::default()
        }],
        ..Setup::default()
    };
    let aim = Setup {
        contributions: vec![
            Contribution::new("page", Place::Page, "Aim training"),
            Contribution::new("status", Place::Status, ""),
        ],
        permissions: vec![may(
            Permission::Files("appdata:FPSAimTrainer".to_owned()),
            "read your scores after each run",
        )],
        ..Setup::default()
    };
    let bucket = Setup {
        contributions: vec![
            Contribution::new("bucket", Place::Storage, "Your storage"),
            Contribution::new("settings", Place::Settings, "Your own storage"),
        ],
        permissions: vec![may(Permission::SendClips, "keep a copy of your clips there")],
        ..Setup::default()
    };
    let mut all = vec![
        addon(
            "matches",
            ("Matches", "trophy"),
            "Sorts your clips by match, with the result.",
            matches,
        ),
        addon(
            "highlights",
            ("Highlights", "film-strip"),
            "Cuts your best moments into one film.",
            highlights,
        ),
        addon("discord", ("Discord", "export"), "Posts a clip in your Discord channel.", discord),
        addon(
            "aim",
            ("Aim trainers", "crosshair"),
            "Shows your scores beside the clip of the run.",
            aim,
        ),
        addon(
            "cloud-s3",
            ("Your own storage", "cloud"),
            "Keeps older clips in a storage you rent yourself.",
            bucket,
        ),
        game("league", "League of Legends", "Clips your kills and knows every match."),
        game("cs2", "Counter-Strike 2", "Clips your kills, aces and clutches."),
        game("valorant", "VALORANT", "Clips your kills and multi-kills."),
        game("finals", "THE FINALS", "Clips your eliminations and team wipes."),
        game("apex", "Apex Legends", "Clips your knocks and eliminations."),
    ];
    let set = |all: &mut Vec<AddonState>, id: &str, change: fn(&mut AddonState)| {
        all.iter_mut().filter(|addon| addon.package.id == id).for_each(change);
    };
    set(&mut all, "matches", |addon| {
        addon.condition = Condition::Working;
        addon.memory = 9 << 20;
        addon.cpu_ms = 1_400;
    });
    set(&mut all, "aim", |addon| addon.condition = Condition::Paused("trap".to_owned()));
    set(&mut all, "cloud-s3", |addon| addon.is_on = false);
    set(&mut all, "apex", |addon| addon.is_on = false);
    set(&mut all, "highlights", |addon| {
        let own = SettingValues::from([("longest".to_owned(), SettingValue::Number(90.0))]);
        addon.settings = Blob(encode(&own));
        addon.condition = Condition::Working;
        addon.memory = 14 << 20;
    });
    set(&mut all, "discord", |addon| {
        addon.is_ours = false;
        addon.package.author = "Nolardz".to_owned();
    });
    all
}
