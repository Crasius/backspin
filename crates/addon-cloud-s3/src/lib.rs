//! `Backspin S3 Storage.exe`, the add-on `cloud-s3` (`docs/architecture.md`, Cloud): the program that
//! sends the user's clips to the S3-compatible bucket they set up, plays clips only in the bucket
//! for the app's player and owns the target's settings page. It has no window and no tray icon; the
//! recorder starts it while the add-on is switched on, and so does the app. A debug build with the
//! feature `test-launch` also takes a test's folders, pipes and key store (`launch`). It is the one
//! program of the product that connects past this machine, through `bsp-cloud`. The binary's `main`
//! calls `run`(fn@run).
//!
//! What uploads and whether it may is `bsp-cloud`'s: `plan` says which clips are due, `gate`
//! whether an upload may run now, `transfer` moves one clip through its journal. The control
//! thread (`upload`) is the loop around them; the front (`front`) serves the app's streams,
//! views and clip menus (`clip`, `ui`) on the add-on kit (`bsp_addon_kit`).
//!
//! # The loop
//! The control thread runs rounds (`upload`): read the library and plan when something may
//! have changed, gather the gates' facts cheapest first (`bsp_addon_kit::uploads::gates`), start jobs or stop
//! the running ones, publish the status (`upload::status`). A job (`upload::work`) is a clip,
//! the sweep of unfinished uploads no journal names, or a measurement of the line
//! (`bsp_addon_kit::uploads::measure`). Clips go up several at a time, and each sends its parts side by side;
//! the sweep and a measurement run alone (`bsp_addon_kit::uploads::jobs`). All of them share sixteen
//! lanes, which bound the open connections and the memory (16 parts of 16 MiB), and the one
//! budget of the user's rate limit (`bsp_cloud::transfer::lanes`, `bsp_cloud::pace`).
//!
//! # Threads
//! - **Control thread**, the thread that calls [`serve`]: owns the settings, the plan, the
//!   gates and the job's handle. It does file I/O only for the settings files, the library's
//!   scan and the sidecar of a clip the user asks to upload, and no network I/O at all.
//! - **Workers** (`bsp-upload`), one per job, up to eight clips at once and eight more the
//!   user asked for, in background processing mode: each reads its clip, talks to the target
//!   and writes the journal and the sidecar (`upload::work`).
//! - **Part threads** (`bsp-upload-part`, and `bsp-measure` for a speed test), one per part on
//!   its way, at most sixteen in the process, below normal priority: each sends the bytes its
//!   worker read and ends (`bsp_cloud::transfer::upload`, Side by side).
//! - **Resolver** (`bsp-resolve`), for the length of one name lookup (`bsp_addon_kit::uploads::line`).
//! - **Connection test** (`cloud-s3-check`), for the length of one test (`upload`).
//! - **Clips from the bucket** (`cloud-s3-restore`), while the clips the library is missing are added,
//!   with eight reading threads below normal priority (`restore`).
//! - **Pipe threads** (`bsp-ipc`): the add-on's pipe server for the app (one per client slot, one
//!   dispatch thread, which runs the front) and the reader of the recorder's pipe
//!   (`bsp_addon_kit::uploads::recorder`).
//! - **Clip threads** (`front`): one per stream's open, clip menu and action on a copy, each
//!   below normal priority; of the Bring backs four download at once and the others wait
//!   without a thread (`places`); a stream's data pipes and its fetch thread (`bsp_addon_kit::stream`,
//!   `bsp_cloud::source`); one per open view (`bsp_addon_kit::view`).
//! - **Log thread** (`bsp-log`, `bsp_store::logging`).
//!
//! # Queues
//! - **The mailbox** (`mailbox`): 64 messages to the control thread; a sender waits when it
//!   is full, and nothing is dropped.
//! - **The pipes' outboxes** (`bsp-ipc`): 64 frames per app, 32 commands to the recorder; a
//!   full one refuses the message, and the next round sends the status again when it changed.
//!
//! # Waking
//! The control thread sleeps in its mailbox for as long as nothing can change:
//! - **While a game runs**, without a timer: it wakes on the recorder's status, once a second,
//!   and does nothing but note it. By itself it reads no file, opens no socket and resolves no name.
//! - **With nothing due**, until the plan's next change, at most 15 minutes.
//! - **Paused, or the module's gate closed**, until the app says otherwise.
//! - **Waiting for the minute without a game or for the quiet line, and while a clip goes
//!   up**, once a second.
//!
//! # The game's start
//! The recorder reports a game within its own scan and status interval. The report is mail;
//! the round right after it closes the game gate and stops every job the add-on started by
//! itself: each one's stop signal ends its waits, and hanging up closes all their
//! connections at once, so no byte of theirs leaves after that. An upload the user started by
//! hand has connections of its own and goes on (`upload::jobs`).
//!
//! # Yielding
//! Below-normal priority for every thread but a view's, background processing mode for the
//! worker's disk reads (`bsp_addon_kit::threads`), the recorder's processors for the fetch
//! threads while a game runs, and the user's rate limit in the transfer (`bsp_cloud::pace`).
//!
//! # Anti-cheat and network
//! Nothing here touches another process (rule `anticheat`): the game's state is the
//! recorder's word on its pipe. Every connection is `bsp-cloud`'s, to the configured target
//! only (rule `desktop`, Network); this crate opens no socket and resolves no name itself.
//! While a game runs only what it uploads by itself waits, and what that needs: the speed test and
//! the sweep.

bsp_i18n::catalog!("en", "de", "es");

mod addon;
mod clip;
mod front;
mod launch;
mod mailbox;
mod places;
mod restore;
mod run;
mod ui;
mod upload;

pub use addon::{EXE, MANIFEST_JSON, SETTINGS_VIEW, manifest};
pub use launch::{TAKES_TEST_LAUNCH, TEST_LAUNCH, TestLaunch};
pub use run::{ADDON_LOG, Ended, Setup, run, serve};
