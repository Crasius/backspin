//! The work that takes a while: one job at a time on a thread of its own, started from a clip's
//! menu, or a match's videos by themselves when it ends.

use bsp_i18n::t;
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

use crate::card::Card;
use crate::montage::{self, Cut, Source};
use crate::play::{self, Play};
use crate::prefs::Prefs;
use crate::{Desk, Mail, clips, discord, voice};

/// How often an app hears how far a job is.
const TOLD_EVERY: TimeSpan = TimeSpan::from_millis(250);

/// What a job does.
pub enum Work {
    /// The video `title` of `sources`, cut as `cut` says.
    Highlights { title: String, sources: Vec<Source>, cut: Cut },
    /// The clip `title` of the play `play` of `source` behind `card`.
    Play { title: String, source: Box<Source>, play: Play, card: Box<Card> },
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
        prefs: Prefs,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Ended {
        match self {
            Self::Highlights { title, sources, cut } => {
                let made = montage::make(paths, (&sources, &cut), &title, progress);
                made.map(|(id, said)| (Some(id), said))
                    .map_err(|error| t!("jobs.highlights", error = error.to_string()))
            }
            Self::Play { title, source, play, card } => {
                let options = prefs.of(source.sidecar.game.as_str());
                let made =
                    play::make(paths, folder, &source, (play, title, &card), &options, progress);
                if let Ok((id, _)) = &made
                    && let Err(error) = crate::tagging::note_play(folder, &id.to_string())
                {
                    tracing::warn!("The play's tag was not noted: {error}");
                }
                made.map(|(id, said)| (Some(id), said)).map_err(|error| t!("jobs.play", error))
            }
            Self::CleanVoice { source, title } => {
                let made = clean(paths, &source, title, progress);
                made.map(|id| (Some(id), t!("jobs.clean_made").to_owned()))
                    .map_err(|error| t!("jobs.clean_failed", error = error.to_string()))
            }
            Self::Discord { video, words } => {
                discord::send((&video, &words), prefs.discord, folder, progress)
                    .map(|said| (None, said))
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
        parts: whole.parts.clone(),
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
        let work = clips::work(action, clip, &self.clips, &self.known, &self.prefs.cut)?;
        self.start(Some((client, job)), work)
    }

    pub fn start(&mut self, asker: Asker, work: Work) -> Result<(), String> {
        if self.working.is_some() {
            return Err(t!("jobs.busy").to_owned());
        }
        let storage = settings_file::load(&self.paths).settings.storage;
        let (paths, folder) = (self.paths.clone().with_storage(&storage), self.folder.clone());
        let notices = self.server.as_ref().map(|server| server.notices().clone());
        let (post, prefs) = (self.post.clone(), self.prefs);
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
                    tell(&|job| FromAddon::Progress {
                        job,
                        progress: Progress { done, total },
                        step: None,
                    });
                }
            };
            let ended = work.run(&paths, &folder, prefs, &mut progress);
            // Nobody reads it once the program ends.
            drop(post.send(Mail::Ended(asker, ended)));
        };
        let thread = std::thread::Builder::new().name("matches-job".to_owned()).spawn(run);
        self.working =
            Some(thread.map_err(|error| t!("jobs.not_started", error = error.to_string()))?);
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
                    self.send(client, &FromAddon::Done { job, outcome, sentence, copies: None });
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

    /// Tells the apps that show a library, and `also`, to read the clips `ids` again. While none
    /// shows, the next that does hears it: it may have read them before.
    pub fn changed(&mut self, ids: &[String], also: Option<ClientId>) {
        if self.watching.is_empty() {
            self.unseen.extend(ids.iter().cloned());
        }
        let also = also.filter(|client| !self.watching.contains(client));
        for client in self.watching.iter().copied().chain(also) {
            for clip in ids {
                self.send(client, &FromAddon::ClipChanged { clip: clip.clone() });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use bsp_addon::message::ToAddon;
    use bsp_ipc::{AddonClient, AddonServer, PipeEvent};
    use bsp_store::AppPaths;

    use super::*;

    #[test]
    fn a_library_that_shows_later_hears_which_clips_changed_before() {
        let root = std::env::temp_dir().join(format!("bsp-jobs-{}", std::process::id()));
        let paths = AppPaths::new(root.join("config"), root.join("local"), root.join("clips"));
        let manifest = serde_json::from_str(include_str!("../addon.json")).unwrap();
        let mut desk = Desk::new(manifest, paths, root.join("matches"), mpsc::channel().0);
        let pipe = format!(r"\\.\pipe\Backspin.test-jobs-{}", std::process::id());
        let (post, asked) = mpsc::channel();
        let server = AddonServer::start(&pipe, move |client, command| {
            drop(post.send((client, command)));
        });
        desk.server = Some(server.unwrap());
        let (post, heard) = mpsc::channel();
        let app = AddonClient::connect(&pipe, move |event| {
            if let PipeEvent::Notice(FromAddon::ClipChanged { clip }) = event {
                post.send(clip).unwrap();
            }
        });
        let app = app.unwrap();
        desk.changed(&["one".to_owned(), "two".to_owned()], None);
        desk.changed(&["one".to_owned()], None);
        for _ in 0..2 {
            // The second time there is nothing left to say.
            app.send(&ToAddon::Watch { on: true }).unwrap();
            let (client, command) = asked.recv().unwrap();
            assert!(!desk.on_app(client, &command));
        }
        desk.changed(&["three".to_owned()], None);
        let next = || heard.recv().unwrap();
        assert_eq!([next(), next(), next()], ["one", "two", "three"]);
        drop(std::fs::remove_dir_all(root));
    }

    /// Says which play every match on this PC gets, with the clip to give `BSP_CLIP_ID`.
    #[test]
    #[ignore = "reads the library of this PC"]
    fn every_real_matchs_play_is_told() {
        let paths = AppPaths::for_user().unwrap();
        let known = crate::told::Known::open(&paths.local_dir().join("addons").join("matches"));
        let clips = clips::scan(&paths);
        let mut told = std::collections::BTreeSet::new();
        for clip in &clips {
            if let Ok(Work::Play { title, play, card, .. }) =
                clips::work(clips::PLAY, &clip.id, &clips, &known, &Cut::default())
                && told.insert(title)
            {
                println!("{} | {} | {:?} | {card:?}", clip.id, play.run, play.end - play.start);
            }
        }
    }

    /// Makes the play of the game of real clips (ids parted by commas) and the best of the first
    /// one's day, in a library of its own.
    #[test]
    #[ignore = "needs BSP_RECORDER, BSP_CLIP_ID, BSP_OUT and a hardware encoder"]
    fn a_real_clips_videos_are_made() {
        let value = |name| std::env::var(name).unwrap();
        let paths = AppPaths::for_user().unwrap();
        let folder = paths.local_dir().join("addons").join("matches");
        let known = crate::told::Known::open(&folder);
        let clips = clips::scan(&paths);
        let out = PathBuf::from(value("BSP_OUT"));
        let made = AppPaths::new(out.join("config"), out.join("local"), out.join("clips"));
        let ids = value("BSP_CLIP_ID");
        // The page's choices as its file has them, else the suggested ones.
        let options = std::env::var("BSP_OPTIONS").map_or_else(
            |_| crate::play::Options::default(),
            |text| serde_json::from_str(&text).unwrap(),
        );
        let prefs = Prefs { options, ..Prefs::default() };
        let plays = ids.split(',').map(|id| (clips::PLAY, id));
        for (action, id) in plays.chain(ids.split(',').take(1).map(|id| (clips::DAY, id))) {
            match clips::work(action, id, &clips, &known, &Cut::default()) {
                Ok(work) => {
                    println!("{:?}", work.run(&made, &out, prefs, &mut |_, _| {}).unwrap().1);
                }
                Err(error) => println!("{action}: {error}"),
            }
        }
    }
}
