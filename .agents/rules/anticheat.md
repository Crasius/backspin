---
paths:
  - "crates/bsp-capture/**"
  - "crates/bsp-audio/**"
  - "crates/bsp-events/**"
  - "crates/bsp-detect/**"
  - "crates/bsp-integration/**"
  - "crates/bsp-games/**"
  - "crates/game-*/**"
  - "crates/bsp-engine/**"
  - "crates/bsp-recorder/**"
  - "crates/bsp-gpu/**"
  - "docs/games.md"
---

# Anti-cheat safety: what the app may do to a game

The recorder runs next to games protected by Easy Anti-Cheat, BattlEye, Riot Vanguard, VAC, FACEIT and Denuvo Anti-Cheat. A ban of the player's account is the worst failure this product can have; no feature is worth that risk. The app therefore treats every game as a black box: it sees the picture the operating system composes, the sound the operating system mixes, and what the game itself publishes through an official local API. Rule ids are `AC-<nn>`.

Game capture tools that hook the graphics API inject a DLL or a Vulkan layer into the game. Anti-cheats tolerate those only through allow lists. We never do that.

## Rules

**AC-01 Operating-system capture only.** Video comes from Windows.Graphics.Capture (window or monitor item); audio from WASAPI (endpoint loopback, process loopback, microphone). Never inject a DLL, install a graphics or Vulkan/OpenXR layer, hook Present, or load anything into a game process.
- Why: injection is what anti-cheats look for; WGC and WASAPI are the APIs the OS offers every app and never touch the game process.
- Enforced by: repo-lint RL016 (banned APIs), review of every new `windows` feature module.

**AC-02 No handle beyond a name lookup.** The game watcher reads a process's image path from the kernel's process table (`NtQuerySystemInformation` with `SystemProcessIdInformation`), which opens no process; only where that fails, and to wait for a game's exit, may the app open a game process, and only with `PROCESS_QUERY_LIMITED_INFORMATION` (`QueryFullProcessImageNameW`). `tools/ac-proof` counts the handles to a process and the messages to its windows while the watcher and the evidence run against it; run it after every change to `crates/bsp-capture/src/platform/`. The exclusive full-screen signal (`SHQueryUserNotificationState`) asks the shell, one message to a window of `explorer.exe`, never one to the game. Never read or write its memory, enumerate its modules or threads, suspend it, debug it, duplicate its handles or dump it. Allowed beside it, since it needs no handle at all: plain reads of the Steam client's own image files in `<Steam>\appcache\librarycache\` for the game tiles, a folder of the Steam client outside every game folder (`docs/games.md`, Steam artwork); and shared-access, read-only reads of a game's own settings file and of its Steam app manifest (`steamapps\appmanifest_<id>.acf`) for the language and colour-mode hint on its settings page, never written or locked. Also allowed, for the game evidence of the watcher (`bsp_capture` module `evidence`): the system's per-process `GPU Engine` performance counters, read through the PerfLib V2 consumer API by the process id, which the kernel's graphics scheduler publishes for every process and which open no process; Windows' own game list, the `MatchedExeFullPath` values under `HKCU\System\GameConfigStore\Children`, read only; and a 3 s WGC session on a candidate's window, on a thread and a WARP device of its own, that counts frame arrivals and reads no frame (AC-01).
- Why: a memory-read handle on a protected process is the signature of an external cheat.
- Enforced by: RL016 (`OpenProcess` needs a waiver naming `PROCESS_QUERY_LIMITED_INFORMATION`, `NtQuerySystemInformation` one naming `SystemProcessIdInformation`; the other process APIs and classes are not waivable), review.

**AC-03 No input hooks, no input synthesis, no writes to an input device.** Keyboard hotkeys use `RegisterHotKey`; mouse buttons use Raw Input with `RIDEV_INPUTSINK`; the input overlay keeps relative mouse movement and the presses of the keys in the user's capture set from the same Raw Input reports, only while the recorded game is in front and never while the typing guard holds; the press depth of those keys comes from the keyboard's own vendor-defined HID collection, opened for reading only and kept under the same two conditions; controllers use XInput or Windows.Gaming.Input polling. The game watcher learns which running game is in front by a poll, never an event: `GetForegroundWindow` and `GetWindowThreadProcessId` on each wake of the control thread while two or more games run, mapped to a game by the processes of its last scan, with no process handle and no message to any window (`bsp_capture` module `watcher`, Focus). Exports of the app and of an add-on pause while a game is in front: they compare the same two calls with the process ids of the recorder's reports (`bsp_app` module `exports`, `bsp_addon_kit::export`). The game evidence polls the session's idle time (`GetLastInputInfo`, one tick count), the controllers' packet numbers (`XInputGetState`, of which only the packet number is kept) and the raw game controllers' readings of `Windows.Gaming.Input` (`RawGameController::GetCurrentReading`, kept only until the next poll to see whether they changed, so a controller that is not an XInput one counts too): no content, no hook, and only in the scans while an attempt on a process runs. Never `WH_KEYBOARD_LL`, `WH_MOUSE_LL`, `SetWinEventHook`, `SendInput` or any other synthesised input. Never send an output or a feature report to an input device, and never open one for writing.
- Why: low-level input hooks and synthetic input are classic macro and aimbot vectors and are what anti-cheats flag first. A write to a keyboard goes through the channel its configurator uses for actuation points, remaps and macros, and asking a board for its depth can cost the game a key press.
- Enforced by: RL016; the HID handle is opened with `GENERIC_READ` only. RL016 denies `HidD_SetOutputReport` and `HidD_SetFeature` everywhere, and every write access or write call in a file that names a `HidD_*`/`HidP_*` call (`tools/repo-lint/README.md`).

**AC-04 Official integrations only.** Game events come from documented, publisher-supported channels: CS2 and Dota 2 Game State Integration (a `gamestate_integration_*.cfg` file in the game's `cfg` folder, Valve's documented mechanism), the League of Legends Live Client Data API on `127.0.0.1:2999`, a publisher's own services a game integration calls (first Riot's for VALORANT), and others listed with their source and hosts in `docs/games.md`. An exception, for the recorder's VALORANT integration only, although Riot documents none of these channels: VALORANT's own text log `ShooterGame.log` (read shared, never written), the Riot Client's local API on `127.0.0.1` (port and password from its lockfile) and Riot's `pd` match details, called with the player's own session. The risk is recorded in `docs/games.md`, VALORANT. Never parse game memory, capture or decrypt network traffic (no Npcap, no WinDivert), read encrypted or anti-cheat-protected files, or modify game files beyond the documented integration file.
- Why: the publisher sanctions its own API; everything else is reverse engineering of a protected product.
- Enforced by: review of each integration's sources and hosts against `docs/games.md` (AC-08).

**AC-05 No overlay over the game.** The app draws nothing on top of a running game: no topmost, layered or click-through window over the game's monitor. Feedback while playing (clip saved, recording started) is a short sound and the tray icon state.
- Why: external topmost overlays are how ESP cheats draw; some anti-cheats scan for them, and an in-game overlay would need injection (AC-01).
- Enforced by: review of every window style the app creates (`WS_EX_TOPMOST`, `WS_EX_LAYERED`, `WS_EX_TRANSPARENT`).

**AC-06 Detection sees only what we recorded.** Detectors (rule `detect`) read the frames and audio the recorder already captured, through the same WGC and WASAPI path. They never get a second channel into the game.
- Why: one capture path keeps the whole app inside AC-01.
- Enforced by: RL005 (`bsp-detect` depends on `bsp-gpu` and `bsp-model` only), review.

**AC-07 No privileged components.** No kernel driver, no service running as SYSTEM, no admin rights, no code that tampers with signing or the OS (rule `desktop`, Rights).
- Why: anti-cheats inspect drivers and elevated processes, and a recorder needs none.
- Enforced by: the application manifest (`asInvoker`), review.

**AC-08 Verify per game, record it.** Before a game profile ships, `docs/games.md` records the game, its anti-cheat, the capture mode, the integration used and the maintainer's verification (date, session played with the recorder active, result). Agents never start, join or automate a game.
- Why: no vendor publishes a statement on WGC capture; a real session played with the recorder active is the only proof we have.
- Enforced by: review of `docs/games.md` with every new profile.

**AC-09 Beside a running game, only what the user or the game's publisher asks for goes over the network.** Internet access is not banned: the recorder and the app may connect, and a game integration may call its game publisher's own services while the game runs, as the publisher's own companion tools do (first Riot's local Riot Client API on `127.0.0.1` and Riot's game services for VALORANT); each such service is named with its hosts in `docs/games.md` (AC-04, AC-08). An add-on reads finished clip files from the disk like any file tool and never touches a game. By contract it opens no connection by itself while a game runs, or while the recorder gives it no answer: while a game runs, an add-on connects only to serve a clip the user opened in the app or an upload, a Bring back or a public link the user started by hand. When a game starts it closes every other connection within 5 s (our own bound).
- Why: a process that captures the screen and talks to a server on its own while a match runs is what a streaming cheat looks like from outside; what the add-ons start by themselves stays silent during a match, and what goes out then is what the user asked for: a clip opened, or an upload, a download back to this PC or a public link started by hand, as any browser or sync tool beside the game does. A game's own publisher API is the channel the publisher offers for this (AC-04).
- Enforced by: per add-on the game-gate test (`cloud-s3`: `crates/addon-cloud-s3/tests/shipped.rs`, `net_while_a_game_is_reported_only_the_owners_upload_and_stream_dial`, and `tests/process.rs`, `nothing_is_dialled_without_the_recorders_word_and_the_app_reads_why` and `a_bring_back_by_hand_dials_during_a_game_and_the_other_copy_actions_wait`; `share`: `crates/addon-share/tests/shipped.rs`, `net_while_a_game_is_reported_nothing_moves_and_after_it_the_clip_goes_proven`; `backspin-cloud`: `crates/addon-backspin-cloud/src/process_tests/upload_tests.rs`, `net_in_a_game_only_the_users_own_asks_connect` and `net_a_game_that_starts_closes_every_connection`, and `share_tests.rs`, `net_in_a_game_a_link_is_made_by_hand_alone`); review of each game integration's hosts against `docs/games.md`; rule `desktop`, Network.
