//! Everything the app takes from outside the process, in one place, so the walkthroughs can pass
//! their own (crate doc, Seams): [`Parts::for_user`] builds the shipped app's.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use bsp_i18n::Language;
use bsp_model::time::{Clock, QpcClock};
use bsp_store::AppPaths;
use bsp_store::collections::CollectionWrites;
use bsp_store::json_file::{self, JsonLoad};
use bsp_store::library::picture::Moment;
use bsp_store::settings_file::{self, SettingsLoad};
use ui_base::platform::{PickExe, PickFolder, PickPicture};
use ui_base::runtime::{COLD_BUDGET_BYTES, ColdTier};
use ui_editor::{ClipFiles, DiskFiles};
use ui_library::{PictureSource, Sources, Unplayable, Writes};
use ui_player::Sound;
use ui_player::stills::{RgbaImage, StillError};

use super::addons::dial::PipeDial;
use super::addons::link::Dial;
use super::link::{Pause, Recorder};
use super::retention::{self, Delete};
use super::ui_state::UiState;
use crate::platform;
use crate::second_start::WindowUp;

/// The pipe name when Windows does not give the user's name. A recorder that cannot get it
/// either opens no pipe, so the link reports the recorder as not running.
const FALLBACK_PIPE: &str = r"\.\pipe\Backspin";
/// The format of the editor's strip pixels on disk; a new layout takes the next number.
const STRIP_FORMAT: u32 = 1;

/// The add-ons the app found and how it reaches them (`super::addons`).
pub struct AddonParts {
    pub found: Vec<bsp_store::addons::Discovered>,
    pub dial: Arc<dyn Dial>,
}

impl AddonParts {
    /// The packages in `addons\` beside the running app, reached over their pipes; their programs
    /// start from their folders as the recorder does (`platform::start_addon`).
    pub fn beside_app() -> Self {
        let found = std::env::current_exe()
            .ok()
            .and_then(|exe| {
                let folder = exe.parent()?;
                // What is left of an add-on the user uninstalled (`addons::ui::uninstall`).
                bsp_store::addons::sweep(folder);
                Some(bsp_store::addons::discover(folder))
            })
            .unwrap_or_default();
        Self { found, dial: Arc::new(PipeDial::new(Box::new(platform::start_addon))) }
    }

    /// No add-on: nothing is found and nothing dials.
    pub fn none() -> Self {
        Self { found: Vec::new(), dial: Arc::new(PipeDial::new(Box::new(|_| Ok(())))) }
    }
}

pub struct Parts {
    /// The data folders without the settings' clips folder (the pages apply it).
    pub paths: AppPaths,
    pub settings: SettingsLoad,
    pub ui_state: JsonLoad<UiState>,
    pub clock: Arc<dyn Clock>,
    pub utc_offset_minutes: fn() -> i32,
    /// The library's thumbnails.
    pub pictures: PictureSource,
    /// The library's writes next to a clip (favourite, tags, rename, delete, its picture).
    pub writes: Arc<dyn Writes>,
    /// The collections' definitions file and a clip's membership.
    pub collections: Arc<dyn CollectionWrites>,
    /// The editor's writes next to a clip (the trimmed save, the export with the overlay, the
    /// kept points, favourite, rename, labels, delete).
    pub editor_files: Arc<dyn ClipFiles>,
    /// Retention's delete.
    pub delete: Delete,
    /// The add-ons beside the app and how they are reached: their pipes in the app; none in a
    /// shot start and the walkthroughs, which pass the in-memory add-on where they need one.
    pub addons: AddonParts,
    pub recorder: Recorder,
    /// The editor's sound: the default output device in the app, none in the walkthroughs.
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
    /// The Steam client's folder, whose pictures of a game the settings' Games pages show; the
    /// walkthroughs pass none or a temp folder, never the user's.
    pub steam: Option<PathBuf>,
    /// The running build, the app's licence and the third-party notices, for the settings'
    /// About ([`about`]; the walkthroughs pass a build of their own).
    pub about: ui_settings::About,
    /// The free space of the clips folder's drive, for the settings' Storage: the disk's in the
    /// app, a fixed 612 GB in the walkthroughs.
    pub free_space: ui_settings::FreeSpace,
    /// Tries one codec on the graphics card, for the settings' Codec test: a process of the
    /// recorder's program in the app; every codec works in a shot start and the walkthroughs.
    pub check_codec: ui_settings::CodecProbe,
    /// The PC, for what the setup recommends.
    pub machine: ui_base::platform::Machine,
    /// The language "Match system" takes: Windows' in the app, English in a shot start and the
    /// walkthroughs.
    pub language: &'static Language,
    /// Tells a second start that the window is up ([`crate::second_start`]); only the user's
    /// app has one.
    pub window_up: Option<WindowUp>,
}

impl Parts {
    /// The user's folders and files, the system clock, the player's stills, the disk, the default
    /// sound device, and the recorder beside the app on the user's pipe.
    pub fn for_user(paths: AppPaths) -> Self {
        let exe =
            platform::recorder_path().unwrap_or_else(|_| PathBuf::from(bsp_model::exe::RECORDER));
        let pipe = bsp_ipc::default_pipe_name().unwrap_or_else(|_| FALLBACK_PIPE.to_owned());
        let start = exe.clone();
        let recorder = Recorder {
            pipe,
            exe,
            start: Box::new(move || platform::start_recorder(&start)),
            pause: Pause::default(),
        };
        let is_first = !paths.ui_state_file().exists();
        let mut parts = Self::on_disk(paths, recorder);
        parts.ui_state.value.setup_seen &= !is_first;
        Self {
            language: bsp_i18n::system_language(),
            check_codec: platform::check_codec,
            machine: ui_base::platform::Machine::read(),
            ..parts
        }
    }

    /// A shot start's ([`crate::shot`]): its own folders on the disk as [`Self::for_user`] reads
    /// them, but no write next to a clip and a recorder that is never reached.
    pub fn for_shot(paths: AppPaths) -> Self {
        Self::on_disk(paths, crate::shot::recorder()).without_clip_writes()
    }

    /// These parts with every write next to a clip refused ([`crate::shot`]): the library's, the
    /// collections', the editor's, and retention's delete; and no add-on is found.
    pub fn without_clip_writes(self) -> Self {
        let refused = Arc::new(crate::shot::NoWrites);
        Self {
            writes: Arc::clone(&refused) as Arc<dyn Writes>,
            collections: Arc::clone(&refused) as Arc<dyn CollectionWrites>,
            editor_files: refused,
            delete: crate::shot::no_delete,
            // A prototype's hook, not for a pull request: the add-ons in a shot start.
            addons: if std::env::var_os("BSP_SHOT_ADDONS").is_some() {
                AddonParts::beside_app()
            } else {
                AddonParts::none()
            },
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
        let export = super::exports::overlay::exporter(paths.local_dir().to_path_buf());
        Self {
            paths,
            settings,
            ui_state,
            clock,
            utc_offset_minutes: ui_base::platform::utc_offset_minutes,
            pictures: Arc::new(still_picture),
            writes: disk.writes,
            collections: disk.collections,
            editor_files: Arc::new(DiskFiles { export }),
            delete: retention::delete_for_good,
            addons: AddonParts::beside_app(),
            recorder,
            editor_sound: Sound::Device,
            strips,
            reduced_motion: ui_base::platform::prefers_reduced_motion(),
            text_scale: ui_base::platform::text_scale(),
            pick_folder: Box::new(ui_base::platform::pick_folder),
            pick_exe: Box::new(ui_base::platform::pick_exe),
            pick_picture: Box::new(ui_base::platform::pick_picture),
            steam: bsp_store::steam::steam_folder(),
            about: about(),
            free_space: bsp_store::free_space,
            check_codec: |_| Some(bsp_ipc::CodecVerdict::Works),
            machine: ui_base::platform::Machine { refresh_hz: Some(144), ..Default::default() },
            language: &bsp_i18n::LANGUAGES[0],
            window_up: None,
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
    use bsp_decode::{Backend, DecodeError, Refusal, RuntimeState};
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
            DecodeError::Runtime(RuntimeState::Missing),
            DecodeError::NoBackend { vendor: 0x1414 },
            DecodeError::Failed { backend: Backend::Nvdec, call: "cuvidDecodePicture", code: 1 },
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
