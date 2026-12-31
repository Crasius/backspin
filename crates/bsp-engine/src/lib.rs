//! The recording pipeline (`docs/architecture.md`, Recording pipeline; Events and auto clips):
//! game watcher, capture, pacing, NV12 conversion, NVENC encode, three audio tracks, the replay
//! ring, manual and automatic clips, long recordings, the games' event sources (push
//! integrations, poll sources, stats files, logs and the HUD detector,
//! `bsp_model::game::GameSource`),
//! health and statistics.
//! [`Engine`] implements [`bsp_model::control::Pipeline`]; the recorder process (`bsp-recorder`)
//! drives it through that trait only, beside the one call it hands on from `bsp-capture`:
//! [`running_programs`], measured on the recorder's own worker for the app's "Add a game".
//!
//! # Threads
//!
//! | Thread | Lives | Does | Waits on |
//! |---|---|---|---|
//! | control (`bsp-engine control`) | engine | game watcher (1.5 s), trigger policy (every wake, at least 4 Hz while a game runs), health and statistics (1 Hz), disk space (30 s), settings, commands, the push trackers (`gsi`), session start and stop, ring snapshots, the stats thread's start and join (`stats_files`) | the control channel, 250 ms while a game runs, the next watcher scan otherwise |
//! | WGC callback | session (bsp-capture's frame pool thread) | the surface's view, push to the capture hand-off, wake the video thread | nothing |
//! | video (`bsp-engine video`) | session | `FramePacer`, output lease, `Converter::convert`; the black-capture check (`frame::content`); the HUD detector (below); NVENC open (lazily, at the first frame's size), `register`, `submit`, `drain`, `push_video` into the ring, the recording's video feed | its input, until the pacer's next slot closes or the statistics are due; after a repeat NVENC's frames in flight, each at most one frame period; while a cut or a recording's end waits for a frame NVENC holds (`ring::order`), that frame, a period at a time |
//! | sound opening (`bsp-engine sound`) | a start or a resume of the stages, until its tracks are open (`control::live`) | starts the audio captures and the audio encoder thread, one track after the other; the capture begins behind it, or after 300 ms without it | each capture's opening |
//! | audio capture (`bsp-audio <track>`, up to 3) | session (bsp-audio) | WASAPI process loopback of the game tree and of all but it, the microphone; the audio queues | the WASAPI event |
//! | audio encoder (`bsp-engine audio`) | session | pops every track's queue, `AacEncoder::encode`, `push_audio` into the ring, the track's feed of a recording | its input: a queue's second chunk or end, each chunk while a cut or a recording's end waits for one (`ring::order`), or a command |
//! | disk (`bsp-engine disk`) | the program, from its first engine on | clip files (`ClipWriter`), their records (`recording::state`), input tracks and sidecars, recovery of the recording or clip a crash left behind, today's auto-clip bytes | its job channel |
//! | recording writer (`bsp-engine recording`) | one recording | `FragmentWriter`, its record (`recording::state`), the input track, the sidecar | its feeds |
//! | GSI listener (`gsi-listener`) | while `integrations.installed` lists an API (bsp-events) | loopback HTTP from every push game (CS2, Dota 2) | `WSAPoll` |
//! | poll (`poll <game>`, one per poll API) | while a running game has that poll source, one thread per game (`poll`, bsp-events) | one round a second against the game's loopback API (League of Legends: HTTPS GET on `127.0.0.1:2999`), its updates to the control channel | its socket (500 ms connect, 1 s read), then the stop channel for a second |
//! | stats (`stats <game>`) | while a running game has its stats-files source, one thread per game (`stats_files`, bsp-events) | once a second the game's stats folder's last write, a listing and the new run files when it changed (KovaaK's), its updates to the control channel | the disk, then the stop channel for a second |
//! | log (`log <game>`) | while a running game has its log source, one thread per game (`log_tail`, bsp-events) | four times a second what the game appended to its log, read shared, through the game's line reader; the facts to the control channel | the disk, then the stop channel for 250 ms |
//!
//! Only the WGC callback, the video and audio threads are pipeline threads (PL-01).
//! They never sleep, never wait for another stage's progress, never do file I/O and never take a
//! lock that is held for more than a copy. Each waits only when it has nothing to do, for its own
//! input; a producer wakes its consumer (`Thread::unpark`) after each hand-over. The control,
//! disk, recording writer, poll, stats and log threads may block; nothing on the frame path waits
//! for them.
//!
//! # Queues
//!
//! | Queue | From, to | Bound | When full | Counted in |
//! |---|---|---|---|---|
//! | control channel | API, GSI listener, poll, stats and log threads, detector, writers, to control | 64 messages | a command fails with `CommandFailed`; a GSI payload, a poll, stats or log update or a detector event is dropped (newest); the disk and recording writers wait for room (they are not pipeline threads); settings go to a latest-value slot instead and are never lost | the log; `detector_results_lost` for detector events |
//! | detector read-backs | GPU to video | 3 staging buffers (`bsp_gpu::READBACK_SLOTS`) | the oldest unread pass is overwritten | `detector_results_lost` |
//! | video commands | control to video | 8 | the next ones wait at the control thread, in order, which goes on (`frame::outbox`) | none |
//! | audio commands | control to audio encoder | 4 | as the video commands | none |
//! | capture surfaces | WGC to video | WGC's 7 buffers: 1 WGC composes into, the others in the hand-off (at most 4), in the pacer (at most 2) or read by the card | WGC composes no frame until one is back | none; the pacer repeats the last frame (`frames_duplicated`) |
//! | capture hand-off | WGC callback to video | 4 frames | the oldest frame is dropped | `frames_dropped` |
//! | pacer | video | 1 pending arrival and the last frame | the newest arrival per slot wins; a late one is dropped | `frames_paced_out`, `frames_duplicated` |
//! | output pool | video | 4 NV12 textures (2 in NVENC, 1 shown, 1 being written) | the slot repeats the last frame | `frames_dropped` |
//! | NVENC output slots | video | 2 (`DEFAULT_QUEUE_DEPTH`, PL-07) | `Busy`: drain, retry once, else the frame is dropped | `frames_dropped`, `encoder_queue_max` |
//! | audio queue per track | capture to audio encoder | 256 chunks of 1024 frames (5.46 s) | the newest chunk is lost and becomes silence at its time | `audio_glitches` |
//! | replay ring | video, audio encoder | the buffer budget and the buffer length (`config`) | the oldest GOP is evicted | the ring's own counters |
//! | recording video feed | video to recording writer | 4 s of the bitrate, 32 to 256 MiB | the recording stops cleanly (finished file, `CommandFailed`) | the log |
//! | recording audio feed, one per track | audio encoder to recording writer | 512 KiB (21 s at 192 kbit/s) | as the video feed | the log |
//! | disk jobs | control to disk | 12 jobs: every group the trigger policy of each of the 2 runs holds (`bsp_policy::MAX_GROUPS`) and a manual clip with its second part (`clips::disk`, The queue) | the clip fails with `CommandFailed` | the log |
//! | clips that wait for their last moment | control (`control::clips::cuts`) | as many as the disk jobs, 4 s each | the clip fails with `CommandFailed` | the log |
//! | recent events | control | 256 events (manual-clip markers) | the oldest is dropped | none |
//! | recording markers | control to recording writer | 4096 events | the newest is dropped | the log |
//!
//! The recording feeds copy each packet once more (the ring keeps its own copy): a writer that
//! snapshots the ring would close the ring's newest block on every read and lose the recording
//! when the ring evicts faster than the disk writes. This is the one exception to RS-PERF-06.
//!
//! # Time
//!
//! One clock, the QPC timeline of `bsp-model` (PL-04), injected as [`bsp_model::time::Clock`]:
//! WGC stamps frames with it, WASAPI stamps audio with it, GSI payloads, hotkeys and commands are
//! stamped with it on arrival. The pacer moves each frame to the centre of its output slot, which
//! becomes the frame's pts; an AAC packet carries the QPC time of its first sample. Every file
//! (clip or recording) has its own origin, its first video keyframe, and each track's pts is
//! `TrackSpec::ticks_between(origin, first)` for its first packet plus the ticks from there for
//! the rest, so a contiguous AAC track stays at exactly 1024 ticks per packet (`clips`).
//!
//! # GPU
//!
//! One `bsp_gpu::GpuDevice` per session, on the game's adapter: the settings' `general.gpu`, else
//! the high-performance adapter (PL-06: `bsp_gpu::AdapterChoice::of_setting`, the rule the
//! settings' GPU row, the decoders and the export share). bsp-gpu turns multithread protection on,
//! so what WGC does with its surfaces on its own thread and the video thread's dispatches and
//! NVENC's maps share the one immediate context; only the video thread binds compute state. No
//! frame leaves the GPU.
//!
//! # Allocation
//!
//! After warm-up nothing per frame or per packet allocates (PL-03): the hand-offs are fixed
//! arrays, textures come from pools made at the first frame, the ring copies into its arena, the
//! feeds are preallocated byte rings, and the pacer and NVENC's submit and drain allocate nothing
//! (their crates' tests). The engine's own steps are proven by the counting-allocator tests of
//! `frame::pacing` (pacer to encoder hand-over), `ring` (encoder drain and audio packets
//! into the ring and the feed) and `detect` (the detector's frame step).
//!
//! # Detector
//!
//! A session of a game with the source `GameSource::ScreenRules` runs the game's shipped
//! profile in the user's HUD language (`addons/<id>/game/hud/<code>/`, read with the
//! game's package) on the video thread (`frame::convert`, design in
//! `detect`):
//!
//! - **Setup** on the control thread, when the video stages begin and when the game's package brings
//!   other rules while they run (`detect::renew`): `bsp_gpu::RegionStats::new` with the
//!   profile's regions and colour classes, the masks from `RegionStats::masks` (allocated once)
//!   and `bsp_detect::Detector::new`. A game change is a new session with its own detector or none.
//! - **Per frame**, on each arrival's surface before its lease moves into the pacer:
//!   `RegionStats::submit` for the first frame of each 100 ms slot of frame time (at most 10 Hz;
//!   a gap in the frames does not burst), `RegionStats::poll` every frame without waiting, and on
//!   a finished pass `Detector::tick` with its masks and its frame's time, the event's time.
//! - **Events** go to the control thread with `try_send` (`ControlMessage::Detected`) and from
//!   there like push events to the trigger policy, the recent events and a recording's markers,
//!   while the game runs its detector: not in `auto_clips.disabled_games`. The control thread
//!   switches the detector with the settings through a flag; switched off it runs no pass.
//! - **HDR:** the region pass tone-maps an FP16 capture to SDR first, as the conversion does,
//!   so an HDR session keeps its detector.
//! - **Counters:** `detector_events` (handed to the control thread), `detector_results_lost`
//!   (overwritten read-backs, events dropped on a full channel), `detect_gpu_us` (mean pass GPU
//!   time) and `detect_tick_us` (the slowest tick of the last second).
//!
//! # Push sources
//!
//! A game's push source (`GameSource::LocalApiPush`) needs nothing in the session: every
//! installed game's payloads arrive at the one listener whatever runs, each feeds its game's
//! tracker, and the control thread routes the events to a session of that game (`control::clips`;
//! design in `gsi`). No code keys on a game's id: the games and their integrations come from the
//! registry (`bsp_games`), and a session starts its game's sources by what `GameProfile::sources`
//! lists.
//!
//! # Poll sources
//!
//! A game's poll sources (`GameSource::LocalApiPoll`) run with the session: while its
//! game runs and is not in `auto_clips.disabled_games`, the control thread keeps one poll
//! thread for the game (`bsp_events::poll::PollThread`), which runs the game's round over its
//! official loopback API once a second and sends its updates through the control channel
//! (`ControlMessage::Poll`). The control thread feeds the game's tracker and routes its events
//! like push events, logs when the API first answers and when it stops, reports failures under
//! the integration's label and logs a stopped thread's counters (design in `poll`).
//!
//! # Input
//!
//! The recorder's window thread keeps the user's mouse movement and key presses in the input
//! log (`bsp_input::InputLog`) and hands the engine its reader ([`Engine::set_input`]).
//! While a run's game records input, a clip gets the input of its window as the
//! companion file `<stem>.bspinput` (copied by the control thread when the clip is cut, written
//! by the disk thread) and a long recording appends its own fragment by fragment (the recording
//! writer); the library carries the file with the clip (`bsp_store::library::input`). The log is
//! read without a lock, and no pipeline thread reads or writes it (design in `clips::input`
//! and `recording::input`).
//!
//! # Stats-files sources
//!
//! A game's stats-files source (`GameSource::StatsFiles`) runs with the session too:
//! while its game runs and is not switched off, the control thread keeps one stats thread
//! (`bsp_events::stats_files::StatsThread`) on the game's stats folder, which it finds in the
//! user's Steam libraries. A run that beats its scenario's best comes through the control
//! channel (`ControlMessage::Stats`) as a highscore: an event at the run's end that reaches back
//! over the run, and a caption that names the clips holding it (design in `stats_files`).
//!
//! # Log sources
//!
//! A game's log source (`GameSource::LogFile`) runs with the session too: while its game runs and
//! is not switched off, the control thread keeps one tail thread
//! (`bsp_events::log_tail::LogTailThread`) on the log the game writes for itself (VALORANT's
//! `ShooterGame.log`), which hands the facts of the game's line reader through the control
//! channel (`ControlMessage::Log`). They are facts of the run, not events: the match, its mode
//! and map, its rounds and its end. The run's mode gate shuts every source's events in a mode the
//! user keeps off and in the menus, its rounds group them into one clip per round, and the
//! match's facts stay for the match report (design in `control::sources::log_tail` and
//! `control::run::facts`).

bsp_i18n::catalog!("en", "de", "es");

mod audio;
mod clips;
mod clock;
mod config;
mod control;
mod detect;
mod devices;
mod engine;
pub mod export;
mod frame;
mod gsi;
mod health;
mod holds;
mod platform;
mod poll;
mod recording;
mod ring;
#[cfg(test)]
mod stages;
mod stats;
mod stats_files;
#[cfg(test)]
mod test_kinds;

#[cfg(test)]
mod e2e_gpu;
#[cfg(test)]
mod e2e_health_tests;
#[cfg(test)]
mod e2e_multi_tests;
#[cfg(test)]
mod e2e_tests;

pub use bsp_capture::programs::{RunningProgram, running_programs};
pub use clips::disk::writes::Writes;
pub use control::{AddonDoor, RunBook, TellHost};
pub use detect::reads_its_screen;
pub use devices::recording_gpu;
pub use engine::{Engine, EngineError, GameCodes, HostSide, Kept};

// The allocation-free tests (RS-ENG-02) count through this allocator; it never ships.
#[cfg(test)]
#[global_allocator]
static ALLOCATOR: bsp_testkit::CountingAllocator = bsp_testkit::CountingAllocator;
