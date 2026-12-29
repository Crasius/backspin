//! `Backspin Recorder.exe` around the recording pipeline: single instance, the IPC server, the
//! hotkeys, the tray icon and menu, the clip sound, process priority, CPU sets and `EcoQoS`,
//! autostart, logging, settings reload and a clean shutdown (`docs/architecture.md`, Processes).
//! The pipeline itself is `bsp-engine`; this crate drives it only through
//! [`bsp_model::control::Pipeline`], so it builds and tests against a fake. The binary's `main`
//! calls [`run`](fn@run).
//!
//! The same binary is also the export worker: started with `--export <job file>` it runs one
//! "Export with overlay" and ends, without any of the parts below ([`export`]). Started with
//! `--check-codec` it tries one codec and ends ([`control::codecs::check`]).
//!
//! # Threads
//! - **Control thread**, the thread that calls [`run`](fn@run): owns the pipeline, the settings and the
//!   last status ([`control`]). It sleeps on the control queue and does nothing else: no file
//!   or pipe I/O beyond `settings.json` on a reload and `games.json` when a detected game or its
//!   switch changed, no sound, no window calls.
//! - **Window thread** (`bsp-shell`, [`shell`]): one hidden top-level window that is never shown.
//!   It receives `WM_HOTKEY` for keyboard bindings (`RegisterHotKey`, AC-03), `WM_INPUT` for mouse
//!   buttons and modifier keys (Raw Input with `RIDEV_INPUTSINK`), and the tray icon's callbacks;
//!   while a session records input it pushes the mouse and key reports of the same `WM_INPUT`
//!   stream into the input log, only while the recorded game is in front ([`input`]);
//!   while that is so, it reads its Raw Input queue once per drain period (2 ms) in place of
//!   waking for every report;
//!   it draws the tray icon and runs its context menu. It stamps each press with the clock when
//!   the message arrives and pushes it to the control queue, and so it does with sleep, resume,
//!   lock and unlock (`WM_POWERBROADCAST`, `WM_WTSSESSION_CHANGE`). While a game runs and a game
//!   action has a key or its session records input, a 100 ms foreground poll (`WM_TIMER`) lets
//!   the game hotkeys hold their keys, and the input log keep reports, only while the game is
//!   in front.
//! - **Analog thread** (`bsp-analog`, [`analog`]): reads the press depth of a keyboard with analog
//!   keys from its own vendor-defined HID collection, opened for reading only (AC-03),
//!   and pushes it into the input log's depth ring. It holds a keyboard handle only while a
//!   session records the press depth and sleeps in a wait without a timeout otherwise; it wakes
//!   for the first report of a keyboard at rest and then once per drain period while reports
//!   come, when it is asked for its keyboards and when a device came or went.
//! - **Codec test thread** (`bsp-codecs`, [`control`]): lives while the codecs of a graphics card
//!   are tested, once per card and driver; it waits for one process per codec.
//! - **Host link thread** (`bsp-host-link`, [`host`]): finds and starts the add-on host while an
//!   add-on is on and sends it what the games say; the threads that hear a game wait for its
//!   answers, nobody else does.
//! - **IPC threads** (`bsp-ipc`): one per client slot and one dispatch thread. The dispatch thread
//!   stamps each command with its arrival time and pushes it to the control queue.
//! - **Sound thread** (`bsp-sound`, [`sound`]): started at the first clip sound; it calls
//!   `PlaySoundW`, whose first call opens the audio device and may take long.
//! - **Log thread** (`bsp-log`, `bsp_store::logging`): writes and rotates `recorder.log`.
//! - **The pipeline's own threads** (`bsp-engine`): they reach the recorder only through the
//!   [`PipelineSink`](bsp_model::control::PipelineSink), which pushes to the control queue.
//!
//! # Queues
//! Every queue is bounded and says what it drops (rule `rust`, RS-ENG-03); the limits are ours.
//! - **Control queue** ([`queue`]): 64 messages plus 32 slots that only pipeline results
//!   (`ClipSaved`, `CommandFailed`, `GameRemembered`) and presence changes may use. A status refresh coalesces with
//!   one already queued; when the queue is full, the queued status refresh goes first, then
//!   input is dropped (counted, logged by the control thread). A saved clip is dropped only when
//!   96 messages wait, which takes a control thread stuck for minutes.
//! - **Shell mailbox** (control to window thread): 16 messages; tray views are sent only when
//!   they change; a full mailbox drops the newest (counted).
//! - **IPC outboxes** (`bsp-ipc`): 64 frames per client; a stalled app loses notices, the recorder
//!   never waits on it.
//! - **Input log** (`bsp_input::InputLog`, window thread and `bsp-analog` to the engine's
//!   readers): three rings made once at start for the replay buffer plus 15 s, 1,000 mouse bins,
//!   32 key samples and 256 depth samples per second; a full ring gives its oldest sample to the
//!   newest, counted where that sample was younger than the log's span. The window thread never
//!   waits for a reader; the depth ring's two writers share one mutex held for one push.
//! - **Sound requests**: 1; a request while one waits plays once for both.
//! - **Log lines**: 256; a full queue drops the newest line and counts it. No thread, a pipeline
//!   thread included, ever waits on the disk to log.
//!
//! # Why the control thread never blocks on the pipeline
//! Every [`Pipeline`](bsp_model::control::Pipeline) call returns at once: the engine queues the
//! work on its own threads and reports the result as an event through the sink, which only
//! pushes to the control queue under a lock held for one push. `status()` is a cheap copy. The
//! one call that waits is `shutdown()`: at exit, after which nothing else runs, and when the
//! user goes away (sleep, lock), when nobody presses anything. So a saved clip, a hotkey and an
//! app command never wait behind each other for longer than a queue push.
//!
//! # Idle
//! While no game runs the recorder wakes only on messages: the control thread waits without a
//! timeout, the window thread in `GetMessageW`, the `bsp-analog` thread on its wake-up event,
//! the IPC threads on their pipe events. No timer
//! runs below 1 s; the once-a-second status broadcast and the foreground poll of the game
//! hotkeys run only while a game runs ([`control::status_interval`], [`hotkeys::FOCUS_POLL`]),
//! the window thread's drain timer only while a session records input and its game is in front,
//! and the `bsp-analog` thread's only while its keyboard sends reports ([`input::DRAIN_PERIOD`]).
//! `EcoQoS` is on while no game runs (PL-07).

bsp_i18n::catalog!("en", "de", "es");

pub mod analog;
pub mod autostart;
mod beside;
pub mod control;
#[cfg(test)]
mod control_tests;
pub mod export;
pub mod host;
pub mod hotkeys;
pub mod input;
pub mod media;
mod platform;
pub mod process;
pub mod queue;
mod run;
#[cfg(test)]
mod scratch;
pub mod shell;
pub mod sound;
pub mod tray;

pub use control::{ListPrograms, PipelineStart, StartPipeline};
pub use run::{Launch, run};
