//! The share on the control thread (`bsp_addon_kit::copies::Desk`): the settings, the gates of the
//! place, its test and what the user asked for on the settings page.
//!
//! - **The gates**, in order: a folder is set, its login stored when it needs one, its test
//!   passed. A refusal of the share stops the moves until a test passes.
//! - **The test** (`crate::place`) runs on a thread of its own, at once after each save
//!   and on the user's ask; also for a folder saved before its test passed.

use std::sync::{Arc, Mutex, PoisonError};

use bsp_addon_kit::copies::control::Moves;
use bsp_addon_kit::copies::{Desk, Shown};
use bsp_cloud::gate::WaitReason;
use bsp_cloud::settings::{AfterUpload, TargetCheck};
use bsp_cloud::target::Target;
use bsp_cloud::target::share::ShareLogin;
use bsp_cloud::transfer::sweep_leftovers;
use bsp_cloud::{CloudSettings, KeyStore, TargetId};
use bsp_i18n::{Kept, Text, kept, text};
use bsp_store::AppPaths;

use crate::place;
use crate::settings::{self, Access, SharePlace, ShareSettings, place_id};
use crate::ui::{Ask, Found, Model, Test};

/// What this add-on posts to its control thread.
pub(crate) enum Mail {
    /// The user asked for something on the settings page.
    View(Ask),
    /// The test of `place` ended: what it found, or why it failed.
    Checked { place: Box<SharePlace>, result: Result<Found, Kept> },
}

/// Where the test of the place stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TestRun {
    Idle,
    /// It starts in the next round without a copy on its way.
    Due,
    Running,
}

/// The share on the control thread (module doc).
pub(crate) struct ShareDesk {
    paths: AppPaths,
    keys: KeyStore,
    settings: ShareSettings,
    stored_user: Option<String>,
    test: Option<Test>,
    test_run: TestRun,
    /// The settings page's form reads the settings again when this changes.
    revision: u64,
    page: Arc<Mutex<Model>>,
}

impl ShareDesk {
    pub(crate) fn new(paths: AppPaths, keys: KeyStore, page: Arc<Mutex<Model>>) -> Self {
        let loaded = settings::load(&paths);
        if let Some(note) = &loaded.note {
            tracing::warn!("The add-on's settings: {note:?}");
        }
        let settings = loaded.settings;
        // A place saved before its test passed is tested at the start.
        let untested = settings.place.as_ref().is_some_and(|place| place.last_check.is_none());
        Self {
            stored_user: place::stored_user(&keys),
            paths,
            keys,
            settings,
            test: None,
            test_run: if untested { TestRun::Due } else { TestRun::Idle },
            revision: 0,
            page,
        }
    }

    /// What the user asked for on the settings page.
    fn on_ask(&mut self, ask: Ask, moves: &mut Moves<Mail>) {
        match ask {
            Ask::Save { place, login } => {
                let mut kept = Ok(());
                if let Some(login) = &login {
                    kept = login.store(&self.keys, &place_id());
                } else if place.access == Access::Windows && self.stored_user.is_some() {
                    kept = ShareLogin::forget(&self.keys, &place_id());
                }
                if let Err(error) = kept {
                    let why = kept!("problem.not_stored", error = error.to_string());
                    self.test = Some(Test::Failed(why));
                    return;
                }
                self.settings.place = Some(*place);
                self.save(moves);
                self.stored_user = place::stored_user(&self.keys);
                self.revision += 1;
                moves.show_figures();
                moves.go_on();
                self.test_run = TestRun::Due;
                self.test = Some(Test::Waiting);
            }
            Ask::Test => {
                self.test_run = TestRun::Due;
                self.test = Some(Test::Waiting);
            }
            Ask::Rules(rules) => {
                self.settings.upload_after = rules.upload_after;
                self.settings.kinds = rules.kinds;
                if let (Some(place), Some(asked)) = (&mut self.settings.place, &rules.place) {
                    place.after_upload = asked.after_upload;
                }
                self.save(moves);
                moves.show_figures();
            }
            Ask::Opened => moves.show_figures(),
            Ask::Pause(paused) => moves.set_paused(paused),
            Ask::TryAgain => moves.try_again(),
        }
    }

    /// Saves the settings; a failure is the page's to say. The library is planned anew.
    fn save(&mut self, moves: &mut Moves<Mail>) {
        moves.look_again();
        if let Err(error) = settings::save(&self.paths, &self.settings) {
            let why = kept!("problem.not_saved", error = error.to_string());
            moves.problem(why.clone());
            self.test = Some(Test::Failed(why));
        }
    }

    /// The test of `tested` ended.
    fn checked(
        &mut self,
        tested: &SharePlace,
        result: Result<Found, Kept>,
        moves: &mut Moves<Mail>,
    ) {
        self.test_run = TestRun::Idle;
        let Some(place) = self.settings.place.as_mut().filter(|place| place.same_place(tested))
        else {
            // The user saved another place meanwhile; its own test follows.
            return;
        };
        match result {
            Ok(found) => {
                tracing::info!("The share passed its test.");
                place.last_check = Some(TargetCheck {
                    at: moves.wall(),
                    can_delete: found.can_delete,
                    stores_crc64nvme: true,
                });
                moves.go_on();
                moves.sweep_again();
                self.test = Some(Test::Passed(found));
                self.save(moves);
            }
            Err(why) => {
                tracing::info!("The share failed its test: {}", why.source());
                self.test = Some(Test::Failed(why));
            }
        }
    }
}

impl Desk for ShareDesk {
    type Mail = Mail;

    /// Removes the temp files of copies no young journal names.
    fn sweep(&self) -> bsp_addon_kit::copies::Sweep {
        sweep_leftovers
    }

    fn checksum(&self) -> bool {
        true
    }

    fn rules(&self) -> CloudSettings {
        self.settings.as_rules()
    }

    fn target_id(&self) -> TargetId {
        place_id()
    }

    fn label(&self) -> Option<String> {
        self.settings.place.as_ref().map(SharePlace::label)
    }

    fn after_upload(&self) -> AfterUpload {
        self.settings.place.as_ref().map(|place| place.after_upload).unwrap_or_default()
    }

    fn closed(&self) -> Option<WaitReason> {
        let Some(place) = &self.settings.place else {
            return Some(WaitReason::NoTarget);
        };
        if place.access == Access::Saved && self.stored_user.is_none() {
            return Some(WaitReason::KeysMissing);
        }
        place.last_check.is_none().then_some(WaitReason::NotTested)
    }

    fn waits_text(&self, reason: WaitReason) -> Kept {
        let words: Text = match reason {
            WaitReason::NoTarget => text!("waits.no_place"),
            WaitReason::KeysMissing => text!("waits.no_password"),
            WaitReason::NotTested => text!("waits.not_tested"),
            WaitReason::NoRecorder => text!("waits.no_recorder"),
            WaitReason::Paused => text!("waits.paused"),
            other => other.message(),
        };
        words.into()
    }

    fn target(&self) -> Result<Arc<dyn Target>, Kept> {
        let place = self.settings.place.as_ref();
        let place = place.ok_or_else(|| self.waits_text(WaitReason::NoTarget))?;
        Ok(Arc::new(place::target(place, &self.keys)?))
    }

    fn reload(&mut self) {
        self.settings = settings::load(&self.paths).settings;
        self.stored_user = place::stored_user(&self.keys);
        self.revision += 1;
    }

    fn on(&mut self, mail: Mail, moves: &mut Moves<Mail>) {
        match mail {
            Mail::View(ask) => self.on_ask(ask, moves),
            Mail::Checked { place, result } => self.checked(&place, result, moves),
        }
    }

    fn is_due(&self) -> bool {
        self.test_run == TestRun::Due
    }

    fn is_busy(&self) -> bool {
        self.test_run == TestRun::Running
    }

    fn start_due(&mut self, moves: &mut Moves<Mail>) {
        if let Some(place) = self.settings.place.clone() {
            self.test_run = TestRun::Running;
            self.test = Some(Test::Testing);
            place::test(place, self.keys.clone(), moves.post());
        }
    }

    fn can_delete(&self) -> Option<bool> {
        self.settings.place.as_ref()?.last_check.map(|check| check.can_delete)
    }

    fn show(&mut self, shown: Shown) -> bool {
        let model = Model {
            settings: self.settings.clone(),
            stored_user: self.stored_user.clone(),
            overview: shown.overview,
            paused: shown.is_paused,
            test: self.test.clone(),
            revision: self.revision,
        };
        let mut page = self.page.lock().unwrap_or_else(PoisonError::into_inner);
        let is_new = *page != model;
        *page = model;
        is_new
    }
}
