//! Everything the app takes from outside the process, in one place, so the walkthroughs can pass
//! their own (crate doc, Seams): [`Parts::for_user`] builds the shipped app's.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use bsp_i18n::Language;
use bsp_model::profile::named;
use bsp_model::time::{Clock, QpcClock};
use bsp_store::AppPaths;
use bsp_store::json_file::{self, JsonLoad};
use bsp_store::library::catalogue::Catalogue;
use bsp_store::library::films::shelf::Shelf;
use bsp_store::library::picture::Moment;
use bsp_store::packages::{self, Missing};
use bsp_store::settings_file::{self, SettingsLoad};
use ui_base::platform::{PickExe, PickFolder, PickPackage, PickPicture};
use ui_base::runtime::{COLD_BUDGET_BYTES, ColdTier, EXIT_WAIT};
use ui_editor::{ClipFiles, DiskFiles};
use ui_library::{PictureSource, Sources, Unplayable, Writes};
use ui_player::Sound;
use ui_player::stills::{RgbaImage, StillError};

use super::addons::dial::PipeDial;
use super::addons::link::Dial;
use super::addons::{self, Storage};
use super::exports::layers::Layers;
use super::host::HostParts;
use super::link::{Pause, Recorder};
use super::retention::{self, Delete};
use super::ui_state::UiState;
use crate::platform;
use crate::second_start::WindowUp;

/// The format of the editor's strip pixels on disk; a new layout takes the next number.
const STRIP_FORMAT: u32 = 1;

/// The storages the app starts with and how it reaches them (`super::addons`).
pub struct AddonParts {
    pub storages: Vec<Storage>,
    /// The add-ons that are on and are not installed any more (`addons::ui::places`).
    pub missing: Vec<Missing>,
    pub dial: Arc<dyn Dial>,
}

impl AddonParts {
    /// The storages on the disk, reached over their pipes.
    fn on_disk(paths: &AppPaths) -> Self {
        let exe = std::env::current_exe().unwrap_or_default();
        let programs = exe.parent().unwrap_or(Path::new(""));
        let missing = packages::missing(paths, programs);
        Self { storages: addons::on_disk(paths, programs), missing, ..Self::none() }
    }

    /// No storage.
    pub fn none() -> Self {
        Self { storages: Vec::new(), missing: Vec::new(), dial: Arc::new(PipeDial) }
    }
}

pub struct Parts {
    /// The data folders without the settings' clips folder (the pages apply it).
    pub paths: AppPaths,
    /// The app's one hold of the library, for all in it that read or change clips.
    pub library: Arc<Catalogue>,
    pub settings: SettingsLoad,
    pub ui_state: JsonLoad<UiState>,
    pub clock: Arc<dyn Clock>,
    pub utc_offset_minutes: fn() -> i32,
    /// The library's thumbnails.
    pub pictures: PictureSource,
    /// The library's writes next to a clip (favourite, rename, delete, its picture).
    pub writes: Arc<dyn Writes>,
    /// The editor's writes next to a clip (the trimmed save, the export with the overlay, the
    /// kept points, favourite, rename, labels, delete).
    pub editor_files: Arc<dyn ClipFiles>,
    /// Retention's delete.
    pub delete: Delete,
    /// The storages and how they are reached: their pipes in the app; none in a shot start and the
    /// walkthroughs, which pass one in memory where they need it.
    pub addons: AddonParts,
    /// The way to the add-on host and what its views showed last (`super::host`).
    pub host: HostParts,
    pub recorder: Recorder,
    /// How the threads of exports get what add-ons draw over a clip.
    pub layers: Layers,
    /// Where the editor's sound goes: the default output device in the app. The walkthroughs have none.
    pub editor_sound: Sound,
    /// The disk tier of the editor's timeline strips; `None` keeps them in memory only.
    pub strips: Option<Arc<ColdTier>>,
    /// Windows' "Animation effects" is off.
    pub reduced_motion: bool,
    /// Windows' text size.
    pub text_scale: f32,
    /// The settings' folder picker: the shell's in the app; the walkthroughs answer Cancel, so
    /// no dialog opens in a test.
    pub pick_folder: PickFolder,
    /// Add a game's program picker, as the folder picker: the walkthroughs answer Cancel or the
    /// file a walkthrough chose.
    pub pick_exe: PickExe,
    /// A game's own picture's picker, as the folder picker: the walkthroughs answer Cancel or the
    /// picture a walkthrough chose.
    pub pick_picture: PickPicture,
    /// The picker for an add-on in a file, as the folder picker: the walkthroughs answer Cancel or
    /// the file a walkthrough chose.
    pub pick_package: PickPackage,
    /// The Steam client's folder, whose pictures of a game the settings' Games pages show; the
    /// walkthroughs pass none or a temp folder, never the user's.
    pub steam: Option<PathBuf>,
    /// The running build, the app's licence and the third-party notices, for the settings'
    /// About ([`about`]; the walkthroughs pass a build of their own).
    pub about: ui_settings::About,
    /// The free space of the clips folder's drive, for the settings' Storage: the disk's in the
    /// app, a fixed 612 GB in the walkthroughs.
    pub free_space: ui_settings::FreeSpace,
    /// The replay buffer's drive, for the settings' Recording and the setup: the disk's answer
    /// in the app, always an SSD of 1 TB in the walkthroughs, whatever drive the PC has.
    pub buffer_drive: ui_settings::DriveCheck,
    /// The PC, for what the setup recommends.
    pub machine: ui_base::platform::Machine,
    /// The language "Match system" takes: Windows' in the app, English in a shot start and the
    /// walkthroughs.
    pub language: &'static Language,
    /// Tells a second start that the window is up ([`crate::second_start`]); only the user's
    /// app has one.
    pub window_up: Option<WindowUp>,
    /// How long the app's end waits for the last writes; the walkthroughs wait until every job ended,
    /// whose files are in their folder.
    pub exit_wait: Option<Duration>,
}

impl Parts {
    /// The user's folders and files, the system clock, the player's stills, the disk, the default
    /// sound device, and the recorder beside the app on the user's pipe.
    pub fn for_user(paths: AppPaths) -> Self {
        let exe =
            platform::recorder_path().unwrap_or_else(|_| PathBuf::from(bsp_model::exe::RECORDER));
        // Without the user's name a name nobody serves: a recorder that cannot get it either
        // opens no pipe, so the link reports the recorder as not running.
        let pipe =
            bsp_ipc::default_pipe_name().unwrap_or_else(|_| format!(r"\\.\pipe\{}", named()));
        let start = exe.clone();
        let recorder = Recorder {
            pipe,
            exe,
            start: Box::new(move || platform::start_recorder(&start)),
            starts_with_app: bsp_model::profile::profile().is_none(),
            pause: Pause::default(),
        };
        // Who has settings but lost the state of the views is no new user.
        let is_new = !paths.ui_state_file().exists() && !paths.settings_file().exists();
        let mut parts = Self::on_disk(paths, recorder);
        if is_new {
            parts.ui_state.value.begin();
        }
        parts.addons = AddonParts::on_disk(&parts.paths);
        parts.host = HostParts::beside_app(&parts.paths);
        parts.language = bsp_i18n::system_language();
        parts.machine = ui_base::platform::Machine::read();
        parts
    }

    /// The words of this process in the user's language, for a start that shows no window.
    pub fn speak() {
        let settings = AppPaths::for_user().map(|paths| settings_file::load(&paths).settings);
        let choice = settings.unwrap_or_default().general.language;
        bsp_i18n::set_language(choice.over(bsp_i18n::system_language()));
    }

    /// A shot start's ([`crate::shot`]): its own folders on the disk as [`Self::for_user`] reads
    /// them, but no write next to a clip and a recorder that is never reached.
    pub fn for_shot(paths: AppPaths) -> Self {
        Self::on_disk(paths, crate::shot::recorder()).without_clip_writes()
    }

    /// These parts with every write next to a clip refused ([`crate::shot`]): the library's, the
    /// editor's, and retention's delete; and there is no add-on.
    pub fn without_clip_writes(self) -> Self {
        let refused = Arc::new(crate::shot::NoWrites);
        Self {
            writes: Arc::clone(&refused) as Arc<dyn Writes>,
            editor_files: refused,
            delete: crate::shot::no_delete,
            addons: AddonParts::none(),
            host: HostParts::none(),
            ..self
        }
    }

    /// The parts on the disk under `paths`, with `recorder`.
    fn on_disk(paths: AppPaths, recorder: Recorder) -> Self {
        let settings = settings_file::load(&paths);
        let ui_state = json_file::load_json(&paths.ui_state_file());
        let clock: Arc<dyn Clock> = Arc::new(QpcClock);
        let disk = Sources::on_disk(paths.clone(), Arc::clone(&clock));
        // A cache that cannot open costs only decodes: the strips stay in memory.
        let strips = paths
            .strips_dir()
            .and_then(|dir| {
                ColdTier::open(dir, STRIP_FORMAT, COLD_BUDGET_BYTES, Arc::clone(&clock))
            })
            .ok()
            .map(Arc::new);
        let layers = Layers::default();
        let shelf = Shelf::of(&paths);
        let export =
            super::exports::overlay::exporter(paths.local_dir().to_path_buf(), layers.clone());
        Self {
            paths,
            library: Arc::clone(&disk.library),
            settings,
            ui_state,
            clock,
            utc_offset_minutes: ui_base::platform::utc_offset_minutes,
            pictures: Arc::new(still_picture),
            writes: disk.writes,
            editor_files: Arc::new(DiskFiles { library: disk.library, shelf, export }),
            layers,
            delete: retention::delete_for_good,
            addons: AddonParts::none(),
            host: HostParts::none(),
            recorder,
            editor_sound: Sound::Device,
            strips,
            reduced_motion: ui_base::platform::prefers_reduced_motion(),
            text_scale: ui_base::platform::text_scale(),
            pick_folder: Box::new(ui_base::platform::pick_folder),
            pick_exe: Box::new(ui_base::platform::pick_exe),
            pick_picture: Rc::new(ui_base::platform::pick_picture),
            pick_package: Box::new(ui_base::platform::pick_package),
            steam: bsp_store::steam::steam_folder(),
            about: about(),
            free_space: bsp_store::free_space,
            buffer_drive: AppPaths::replay_buffer_disk,
            machine: ui_base::platform::Machine { refresh_hz: Some(144), ..Default::default() },
            language: &bsp_i18n::LANGUAGES[0],
            window_up: None,
            exit_wait: Some(EXIT_WAIT),
        }
    }
}

/// The library's picture of a clip: a still on the GPU's decoder like the player's
/// (`ui_player::stills`).
fn still_picture(video: &Path, moment: Moment, width: u32) -> Result<RgbaImage, Unplayable> {
    ui_player::stills::thumbnail(video, moment.at, moment.earliest, width).map_err(unplayable)
}

/// Why the card of a clip whose still failed cannot play: a file's fault by its kind, and every
/// answer of the GPU's decoder with that decoder's own sentence (no other decoder tries).
pub(super) fn unplayable(error: StillError) -> Unplayable {
    match error {
        StillError::Media(error) => Unplayable::of(&error),
        StillError::Decode(error) => {
            tracing::info!(%error, "library: the GPU's decoder gave no picture");
            Unplayable::NoDecoder(error)
        }
    }
}

/// The running build as the build script names it (`BSP_BUILD_COMMIT`, `BSP_BUILD_DATE`; a local
/// build has neither; `BSP_CHANNEL`, its channel) with the texts the app embeds: `LICENSE` and
/// the committed third-party notices.
pub fn about() -> ui_settings::About {
    let build = ui_settings::Build::new(
        env!("CARGO_PKG_VERSION"),
        option_env!("BSP_BUILD_COMMIT"),
        option_env!("BSP_BUILD_DATE"),
    )
    .for_channel(ui_settings::Channel::from_build(option_env!("BSP_CHANNEL")));
    ui_settings::About::new(build, LICENCE, NOTICES)
}

/// The texts [`about`] embeds.
pub const LICENCE: &str = include_str!("../../../../LICENSE");
pub const NOTICES: &str = include_str!("../../../../assets/notices/THIRD-PARTY-NOTICES.txt");

#[cfg(test)]
mod tests {
    use bsp_decode::test_support::refusing;
    use bsp_decode::{DecodeError, Refusal};
    use bsp_media::test_support::{TempDir, write_full_chroma_clip};
    use bsp_model::clip::VideoCodec;
    use bsp_model::time::TimeSpan;

    use super::*;

    #[test]
    fn the_users_app_reads_the_monitor() {
        let dir = TempDir::new("parts-monitor");
        let path = |name: &str| dir.path().join(name);
        let paths = AppPaths::new(path("config"), path("local"), path("clips"));
        let machine = Parts::for_user(paths).machine;
        assert_eq!(machine, ui_base::platform::Machine::read());
        assert!(machine.processor.is_some() && machine.memory.is_some());
    }

    /// A clip the GPU's decoder refuses: its card says it cannot play and why, in the refusal's own
    /// sentence, never "Video damaged"; a file that is gone stays "File missing". No other decoder
    /// makes its picture.
    #[test]
    fn a_refused_still_says_cant_play_with_the_refusals_sentence() {
        let dir = TempDir::new("parts-refused");
        let path = dir.join("clip.mp4");
        write_full_chroma_clip(&path);
        let refusals = [
            DecodeError::Refused {
                codec: VideoCodec::Hevc,
                full_chroma: true,
                bit_depth: 8,
                why: Refusal::FullChroma,
            },
            DecodeError::Driver { version: 1 },
            DecodeError::Failed { call: "DecoderBeginFrame", code: 1 },
        ];
        for error in refusals {
            let gpu = refusing(error);
            let still =
                bsp_decode::stills::thumbnail_on(&gpu, &path, TimeSpan::ZERO, TimeSpan::ZERO, 160);
            let card = still.map_err(unplayable).err().unwrap();
            assert_eq!(card, Unplayable::NoDecoder(error), "{error:?}");
            assert_eq!((card.headline(), card.sentence()), ("Can't play", error.sentence()));
        }
        let moment = Moment { at: TimeSpan::ZERO, earliest: TimeSpan::ZERO };
        let gone = still_picture(&dir.join("gone.mp4"), moment, 160);
        assert_eq!(gone.err(), Some(Unplayable::Missing));
    }
}
