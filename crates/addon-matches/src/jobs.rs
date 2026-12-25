//! The work that takes a while: one job at a time on a thread of its own, started from a clip's
//! menu, or the highlights video by itself when a match ends.

use std::path::PathBuf;
use std::thread::JoinHandle;

use bsp_addon::message::action::Outcome;
use bsp_addon::message::{FromAddon, Progress};
use bsp_addon_kit::threads;
use bsp_ipc::ClientId;
use bsp_model::clip::Sidecar;
use bsp_model::ids::ClipId;
use bsp_model::time::{Clock, QpcClock, TimeSpan};
use bsp_store::{AppPaths, settings_file};

use crate::montage::{self, Source};
use crate::{Desk, Mail, clips, discord, voice};

/// How often an app hears how far a job is.
const TOLD_EVERY: TimeSpan = TimeSpan::from_millis(250);

/// What a job does.
pub enum Work {
    /// The video `title` of `sources`.
    Highlights { title: String, sources: Vec<Source> },
    /// A copy of a clip without the microphone's noise.
    CleanVoice { source: Box<Source>, title: String },
    /// A clip to the user's Discord channel, with the message `words`.
    Discord { video: PathBuf, words: String },
}

/// What a job ended with: the clip it made, if any, and its sentence; or why not.
pub type Ended = Result<(Option<ClipId>, String), String>;

/// The app and its number of the job; none for a job the add-on started by itself.
pub type Asker = Option<(ClientId, u64)>;

impl Work {
    fn run(
        self,
        paths: &AppPaths,
        folder: &std::path::Path,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Ended {
        match self {
            Self::Highlights { title, sources } => {
                let made = montage::make(paths, &sources, &title, progress);
                made.map(|(id, said)| (Some(id), said))
                    .map_err(|error| format!("The highlights video was not made: {error}."))
            }
            Self::CleanVoice { source, title } => {
                let made = clean(paths, &source, title, progress);
                made.map(|id| (Some(id), "Made a copy with a clean microphone.".to_owned()))
                    .map_err(|error| format!("The copy was not made: {error}."))
            }
            Self::Discord { video, words } => {
                discord::send(&video, &words, folder, progress).map(|said| (None, said))
            }
        }
    }
}

fn clean(
    paths: &AppPaths,
    source: &Source,
    title: String,
    progress: &mut dyn FnMut(u64, u64),
) -> std::io::Result<ClipId> {
    let whole: &Sidecar = &source.sidecar;
    let sidecar = Sidecar {
        rounds: whole.rounds.clone(),
        matches: whole.matches.clone(),
        tags: whole.tags.clone(),
        ..montage::made_from(whole, title)
    };
    let video = montage::path_of(paths, &sidecar)?;
    if let Err(error) = voice::clean(&source.video, &video, progress) {
        montage::take_back(&video);
        return Err(error);
    }
    montage::keep(&sidecar, &video)?;
    Ok(sidecar.id)
}

#[expect(clippy::multiple_inherent_impl, reason = "its jobs, beside what they do")]
impl Desk {
    /// Starts what the menu entry `action` on the clip `clip` does; why not, in the user's words.
    pub fn invoke(
        &mut self,
        client: ClientId,
        job: u64,
        (action, clip): (&str, &str),
    ) -> Result<(), String> {
        self.clips = clips::scan(&self.paths);
        let work = clips::work(action, clip, &self.clips, &self.known)?;
        self.start(Some((client, job)), work)
    }

    pub fn start(&mut self, asker: Asker, work: Work) -> Result<(), String> {
        if self.working.is_some() {
            return Err(
                "Matches is still working on another clip. Try again when it is done.".into()
            );
        }
        let storage = settings_file::load(&self.paths).settings.storage;
        let (paths, folder) = (self.paths.clone().with_storage(&storage), self.folder.clone());
        let notices = self.server.as_ref().map(|server| server.notices().clone());
        let post = self.post.clone();
        let run = move || {
            if let Err(error) = threads::lower_thread_priority() {
                tracing::warn!("The thread keeps normal priority: {error}");
            }
            let tell = |message: &dyn Fn(u64) -> FromAddon| {
                if let (Some((client, job)), Some(notices)) = (asker, &notices) {
                    // An app that closed hears nothing; the job goes on all the same.
                    let _app_gone = notices.send(client, &message(job));
                }
            };
            tell(&|job| FromAddon::Started { job });
            let mut told = QpcClock.now();
            let mut progress = |done, total| {
                if QpcClock.now() - told >= TOLD_EVERY {
                    told = QpcClock.now();
                    tell(&|job| FromAddon::Progress { job, progress: Progress { done, total } });
                }
            };
            let ended = work.run(&paths, &folder, &mut progress);
            // Nobody reads it once the program ends.
            drop(post.send(Mail::Ended(asker, ended)));
        };
        let thread = std::thread::Builder::new().name("matches-job".to_owned()).spawn(run);
        self.working = Some(thread.map_err(|error| format!("The work did not start: {error}."))?);
        Ok(())
    }

    pub fn on_ended(&mut self, asker: Asker, ended: Ended) {
        // It sent this as its last act.
        self.working.take().map(JoinHandle::join);
        match ended {
            Ok((made, sentence)) => {
                tracing::info!("{sentence}");
                if let Some(clip) = made {
                    self.changed(&[clip.to_string()], asker.map(|(client, _)| client));
                }
                if let Some((client, job)) = asker {
                    let (outcome, sentence) = (Outcome::Nothing, Some(sentence));
                    self.send(client, &FromAddon::Done { job, outcome, sentence });
                }
                self.push();
            }
            Err(sentence) => {
                tracing::warn!("{sentence}");
                if let Some((client, job)) = asker {
                    self.send(client, &FromAddon::Failed { job, sentence });
                }
            }
        }
    }

    /// Tells the apps that show a library, and `also`, to read the clips `ids` again.
    pub fn changed(&self, ids: &[String], also: Option<ClientId>) {
        let also = also.filter(|client| !self.watching.contains(client));
        for client in self.watching.iter().copied().chain(also) {
            for clip in ids {
                self.send(client, &FromAddon::ClipChanged { clip: clip.clone() });
            }
        }
    }
}
