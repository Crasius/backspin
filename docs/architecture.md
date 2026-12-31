# Architecture

How the parts of Backspin work together, and why they are cut this way. What one module does and why it is shaped as it is stands in its own doc comment (`//!`); this file names the module to read. Crates and their dependencies: rule `crates`. Numbers called "our own" are choices, not outside limits.

## Processes

```text
 ┌──────────────────────── Backspin Recorder.exe (tray, always on) ────────────────────────┐
 │ game watcher ─► capture (WGC) ─► pacer ─► GPU convert ─► GPU encoder ─────┐             │
 │                                     └─► HUD regions ─► detector ─┐        ▼             │
 │ audio (WASAPI: game, rest, mic) ─► audio encoder ───────────────┼─► replay ring ─► clip writer ─► clips folder
 │ hotkeys, push APIs, poll APIs, stats files, game logs ─► events ◄┘        └─► long recording writer
 │ events ─► trigger policy ─► clip requests                                               │
 │ Raw Input, analog keyboard ─► typing guard ─► input log ─► <stem>.bspinput beside a clip│
 └──────────────▲──────────────────── named pipe (bsp-ipc) ───────────────▲────────────────┘
                │ status, commands                                        │ is a game running
 ┌──────────────┴─ Backspin.exe (on demand) ─┐   named pipe   ┌───────────┴─ add-ons (one program each) ─┐
 │ library, player, editor, settings,        │◄──────────────►│ upload, stream, settings page            │──► the user's storage
 │ add-on host                               │                │                                          │
 └───────────────────────────────────────────┘                └──────────────────────────────────────────┘
```

- **The recorder** holds everything that must never stop. It has no UI toolkit and links no add-on code; idle, it is a tray icon and a game watcher (PL-07). Its threads: `crates/bsp-recorder/src/lib.rs`.
- **The app** reads the clips folder directly and sends commands to the recorder. Closing it changes nothing in the recorder. No `ui-*` crate links the engine (RL005, RL006).
- **An export** that encodes again runs in a third process, `Backspin Recorder.exe --export <job file>`, so a fault in it cannot end the replay buffer (`bsp_engine::export`).
- **An add-on** is a program of its own that runs only while the user has it switched on. Add-ons are the only programs that upload clips; a game integration in the recorder may ask its game's publisher for data (rule `desktop`, Network).

## Recording pipeline (`bsp-engine`)
Rule `pipeline` holds the rules for this path.

1. **Game watcher (`bsp-capture`).** Every 1.5 s it finds the running games and their windows. Games in the catalog and games the user added count at once. Any other program counts only on evidence of its own process: it draws with the GPU, decodes no video, presents frames continuously and is played. There is no list of programs to exclude. What it reads and why that is safe beside an anti-cheat: `docs/games.md`, Games without a profile.
2. **Capture (`bsp-capture`).** Windows Graphics Capture of the game's window, or of its monitor when the window cannot be captured. The callback copies the frame, stamps it with its QPC time and gives it back; nothing else runs there. Windows 11 draws a yellow border around the captured game until the user allows borderless capture; the border is on the screen only, never in the recording. An HDR display is captured as FP16 and read again only when Windows reports a change (`bsp_capture` module `display`).
3. **Pacer.** Turns irregular arrivals into the constant rate of the settings by duplicating or dropping (PL-05).
4. **GPU convert (`bsp-gpu`).** One compute pass to NV12, or to 4:4:4 where the session records it. HDR is tone-mapped to SDR here: clips are always SDR. While a detector runs, a pass of its own reduces the HUD regions to a few KB (Detection); no picture leaves the GPU for it.
5. **Encode (`bsp-encode`).** The hardware encoder of the GPU that captures, through its vendor's own SDK: NVENC, AMF or oneVPL, chosen by the adapter's vendor alone. There is no fallback to another API or to the CPU, so a missing or outdated vendor runtime records nothing and says so. A codec the GPU lacks does fall back (AV1, HEVC, H.264), and 4:4:4 falls back to 4:2:0; the session names both. Every GOP is closed and 1 s long, because a clip can start only on a keyframe.
6. **Audio (`bsp-audio`).** Up to three tracks: the game's process tree, always; everything else and the microphone, each only when the user turned it on. Where Windows has no process loopback, the game's track holds the whole PC sound and the second one stays closed.
7. **Replay ring (`bsp-ring`).** The encoded packets under a byte budget, evicted in whole GOPs, in RAM or mostly in a file on an SSD. No file I/O runs under the ring's lock or on an encoder thread; a slow or failing disk keeps its blocks in RAM within the budget (module `spill`).
8. **Writers (`bsp-media`).** A clip is a snapshot of the ring, remuxed to MP4 without encoding again. A long recording is a second reader of the same packets into fragmented MP4, one fragment per GOP, so a crash loses at most the last one (PL-08).
9. **Health and statistics.** Counters per stage, conversion time, encoder latency, stuck or single-colour frames and device loss reach the app and the tray icon (PL-09).

On a CPU with 3D V-Cache on one CCD the threads run on the other one, which leaves the cache to the game (PL-07).

### Several games at once
Every running game has a replay buffer, but the stages above run only for the one in front, so the cost stays that of one game. Code: `bsp_engine` control modules `run`, `run::front`, `live`, `effects`.

- **A run** is everything the control thread holds for one running game: session, effective settings, trigger policy, recent events and ring. At most two exist (`MAX_RUNS`, our own). A third game ends the run that held the capture least recently, never the one that holds it.
- **The holder** is the run whose stages run. It changes when another running game has been in front for 500 ms (`FOCUS_HOLD`, our own). The desktop, the Alt+Tab switcher and launchers change nothing. A long recording pins the holder, so its file has no hole.
- **Park and resume.** A run that loses the capture gives back the encoder and the audio captures, and keeps its ring, its device and its capture session. The session stays because Windows Graphics Capture grows the process's GPU memory with every session that starts and stops (measured: 29 MB on a monitor, 1 MB on a window) and never gives it back (`bsp_capture::session`, Park). The price is that the compositor keeps copying the parked game's frames into its pool.
- **Stretches.** A parked ring has a hole in time. A clip is cut inside one stretch, never across a hole (`bsp_ring`, Stretches). A manual clip just after a switch also saves the previous game's part of the window when it is at least 5 s long.
- **Events go to the run of the game their source names**, never to the holder by inference, so a parked game's events still make clips from its ring. The HUD detector sees only the game in front.
- **Settings.** Each run has its game's own values. A change that restarts a replay buffer, the holder's or a parked one, waits until the user applies it.

## Game integrations (`bsp-integration`, `crates/game-*`, `bsp-games`)
Everything the app knows about one game sits in its own crate, and nothing outside that crate and the registry `bsp-games` names a game.

- A game crate exports one `GAME`: names, executables, match modes, event kinds, event sources, HUD profiles. It depends on `bsp-model` and `bsp-integration` only. The contract is the module docs of `bsp-integration`.
- **Event kinds** are declared per game (`src/events.rs`), with their words, their mark on the timeline, their shipped clip seconds and what they count as (a headshot counts as a kill). No list of all kinds exists, so the policy, the settings page, titles and the library work from the declarations.
- **Adding a game:** the steps are in the crate doc of `crates/bsp-games/src/lib.rs`; besides the crate and the registry it needs its section in `docs/games.md`. Adding a HUD language: a folder `hud/<code>/` in the game's crate and one `hud_language!` line.

## Events and auto clips (`bsp-events`, `bsp-policy`)
Every source ends in one call on the control thread (`bsp_engine` control module `clips`, `on_source_event`), which hands the event to the trigger policy, to the recent events and to the markers of a running recording. One game moment is one event: a headshot kill is one `headshot`, never a `kill` beside it, and a streak is counted by the policy, never sent.

| Source | What it is | Used by |
|---|---|---|
| Push API | The game posts to our listener on `127.0.0.1`; its config file is there only while the user has the integration installed | CS2, Dota 2 |
| Poll API | We read the game's own loopback API once a second | League of Legends |
| Stats files | We read the file the game writes after a run | KovaaK's, Aim Lab |
| Game log | We follow the log the game writes; it yields facts of the match (mode, rounds, end), no events | VALORANT |
| Match report | The publisher states the player's moments after the match; the clips are cut then | VALORANT |
| Screen rules | The HUD detector (Detection) | the HUD games |
| Hotkeys | Bookmarks and manual clips; a bookmark only marks and makes no clip | every game |

- **Match facts** (`control::run::facts`) are how one source helps another: the log states the mode and the rounds; the mode gate and the trigger policy use them for the events of every source.
- **A match report comes minutes after the moments**, so the ring holds the length of a match while that source runs with an SSD buffer. The report's clock is placed on ours by the median over the round ends that both time. Without a report the match gets no auto clips and one notice says why.
- **Trigger policy** (`bsp_policy`, `policy::rules`; DT-02) is pure. Events close in time form a group, and in a game with rounds the round does. A group makes one clip, however many targets it meets, when one of its moments has its target on or a streak's condition is met; otherwise its events stay markers. It is final before its start leaves the replay buffer.
- **Settings hold only what the user changed** from the values a game's kinds ship with. There is no global level, and an unknown id stays in the file and is ignored.
- **A clip describes itself.** Its sidecar stores the words, mark and meaning of every kind its markers use, so a clip keeps its words when the game later renames or drops a kind (`bsp_model::clip`, which also holds the history of the format).

## Detection (`bsp-detect`, `crates/game-*/hud/`, `tools/detect-eval/`)
Rule `detect` holds the rules. The detectors are hand-written rules over colours, layout, text masks and shapes; there is no machine learning.

1. **GPU:** at most ten times a second each cell of the profile's HUD regions gets class bits: colour ranges, or local contrast where text stands on a changing ground.
2. **CPU:** rules read the finished masks: a banner's word and name with the word's text mask (DT-04), a kill marker, a kill feed, an emblem ring, a badge disc. Which game uses which: `docs/games.md`.
3. **Fusion:** hysteresis turns readings into events (DT-05), a second source raises the confidence, and the dead state drops what the HUD shows of a teammate the dead player watches (`bsp_detect::dead`).

`tools/detect-eval` runs the same code on recorded clips and compares its events with labels; a kind is scored together with the kinds that count as it. The dataset folder lies outside the repository: `clips/` (links to source videos), `labels/` (one JSON per clip, from the review in the editor or a reviewed run), `runs/` (evaluation output and contact sheets).

## App (`bsp-app`, `ui-*`)
- **Shell:** each page draws from the window's top, and its 56 px head is the window's title bar (`ui_base::platform::title_bar`). The clip stage (viewer and trim) lies over the library, which keeps its place behind it.
- **Theme and widgets:** `ui-theme` holds the design roles, `ui-widgets` the controls, shown together in its gallery. Rule `ui` says how to use them.
- **Input overlay:** the clip editor and the settings edit it with the same crate, `ui-overlay`, so the two never drift.
- **Library:** the sidecars are the only durable record of a clip; the library index is a cache built from them. A clip's collections are ids in its sidecar, so they survive a rename, a move and a copy to a storage; the names and filters are in one file.
- **Video decode (`bsp-decode`):** always on the graphics card through its vendor's SDK, on the adapter that records, never on the CPU, not even in tests (RL020). What the GPU does not decode fails with a sentence and nothing stands in.
- **Player:** the audio output is the clock, and the UI thread never decodes.
- **Editor:** a trim is a lossless remux from the keyframe before the in point, with an edit list that hides the frames before it. Every other export encodes again in the worker process.

## Add-ons
The boundary is rule `desktop`, Network, and the layer table in rule `crates`; repo-lint RL018 and RL019 check it.

- **An add-on is a folder in `addons\`** with a manifest and at most one program. Its page in the app is drawn by that program and shown by the app as a picture, so the base loads no add-on code. With an empty `addons\` folder the product starts no third process.
- **The contract** (`bsp-addon`) is plain data compiled into both sides. `bsp-addon-kit` is the SDK: process frame, view runner, upload loop.
- **The player stays the app's**, for a file and for a clip in a storage; an add-on hands it bytes. The app never waits for an add-on's view.
- **The app draws storage add-ons from contract data**, none by its id: "Where clips go" in the settings, the storage row of the quick settings, the used space in the page's head.

## Cloud (`bsp-cloud`, the storage add-ons)
Three add-ons keep copies of clips outside this PC: `cloud-s3` (a bucket of the user's), `share` (a folder on a network share) and `backspin-cloud` (our own service). `bsp-cloud` holds what they share: targets, plan, gates, transfer, verification, streaming. Every number here is our own unless a source is named.

### Who does what
- **The add-on** sends and reads. It is a process of its own for a reason: in the recorder, gigabytes of file reads would sit beside the game and a fault would end the replay buffer; in the app, nothing would upload while the window is closed.
- **The app** plays a clip through a byte source the add-on serves, and sends the user's actions on a clip as commands.
- **The recorder** starts the enabled add-ons and answers whether a game runs.
- **Pipes.** An add-on reads the recorder's status on the recorder's pipe and serves a pipe of its own to the app. No message carries a key.

### The crate
Only add-ons link `bsp-cloud` (RL005). What the base needs to know of copies is plain data in `bsp-model`, `bsp-ipc` and `bsp-addon`. `gate`, `plan` and `verify` are pure; `platform` holds what Windows is asked.

### The network share add-on (`share`)
Leaner than `cloud-s3`: one clip at a time, no speed test, quiet line, hours or speed limit. A file is written under a temp name and renamed when it is complete, and the proof is a read-back past Windows' cache (`bsp_cloud::target::share`). Access is Windows' own, or a login the user saved in the Credential Manager.

### The Backspin Cloud add-on (`backspin-cloud`)
It keeps clips in the storage service that belongs to Backspin, for a user who signed in and has a plan. There is no address and no key to set up.

- **The loop is the kit's** (`bsp_addon_kit::copies`), shared with `share`. `cloud-s3` keeps a loop of its own, because its setup and connection test have no counterpart here; both use the same parts (`bsp_addon_kit::uploads`).
- **Signing in** is the authorization code flow with PKCE in the user's browser, with the redirect to a free port of 127.0.0.1. The refresh token lives in the Credential Manager alone. A new one is stored before its access token is used, because a refresh token that is spent twice ends the sign-in.
- **The bytes go straight to the storage**, at addresses the service signs for minutes. The add-on takes such an address only when it is `https` on a host its manifest names. The service names each object, so the sidecar records its id, and a copy belongs to one account.
- **A full plan** lets no further upload start; those on their way have their space and end.
- **A library on another PC.** Clips the account holds and this PC never knew join the library by themselves, as clips only in the cloud. A clip that was deleted here stays away until the user picks "Add to library" (`src/restore/`).
- **When a plan ended** nothing goes up, and the clips play until the service deletes them. Copies leave the sidecars only after a list that was read, never after a failed call.
- **Links to clips** (`src/share/`): a browser plays one sound track, no fragments and no 4:4:4, so such a clip gets a second file made for its link. That file is written down before the link is asked for, so a crash leaves none in the user's space for good.

### The target contract
The upload engine, the gates and the journal know only the trait `bsp_cloud::target::Target`. What the settings offer hangs on `TargetTraits`, never on a target's name: removing the local file is offered only for a target that proves an unchanged copy and reads ranges, and only from such a target does a clip play.

### What uploads
- **No stored queue.** What is due is computed from the library each round (`plan`): clips of the chosen kinds, older than the user's age, without a verified copy of the video as it is now, oldest first. A file changed in the last 10 minutes waits.
- **Objects** have the names of the clips folder: `<prefix>/<game folder>/<file name>`. The sidecar goes last, so a sidecar in the bucket means the clip beside it is whole.
- **Everything of a clip** (`bsp_cloud::beside`). The copy records what the place holds of the picture, the input track and the sidecar; what changes here goes up again without the video. Input data the user removed is deleted at every place too, and nothing brings it back.
- **Back into a library.** "Add to library" adds the bucket's clips this library lacks, on the user's click only.
- **By hand.** An action the user started on a clip (upload, bring back, remove, delete) does not wait for the game, the hours or the quiet line, and a game that starts does not stop it. The pause, the connection and the speed limit still hold for an upload.

### The gates
An automatic upload runs only while every gate is open; they are checked before a clip and once a second while it runs. The first closed one is the reason the settings show.

| Gate | Open when | Default |
|---|---|---|
| Module | on, a target set up, its last connection test passed | off |
| Pause | the user did not pause | |
| Hours | the time lies in one of the user's windows | always |
| Connection | Windows reports internet; a metered line only when the user allowed it | metered: no |
| Game | the recorder has reported no game for 60 s; no answer counts as closed | |
| Quiet line | this PC's other traffic stayed under the threshold for 30 s | 20 % of the line's upload speed |
| Rate | always; a token bucket holds the user's limit | no limit |

- **Game.** When a game starts, the automatic uploads drop their connections at once: at most 5 s from the start of the game to the last byte (rule `desktop`). Parts in flight are sent again later.
- **Quiet line.** Read from the counters of the interface that routes to the target, less our own bytes. Other traffic above the threshold for 10 s closes the gate; counters that cannot be read close it too. It sees only this PC; other devices in the house are protected by the rate limit alone, and the settings say so.
- **Measuring the line.** The threshold comes from the speed the user typed, else from the speed test, else from an assumed 100 Mbit/s. The test (`bsp_cloud::measure`) runs after the first passing connection test, on "Test speed" and when the interface changes, never during a game and not beside an upload. It does not wait for the quiet line, whose threshold it sets, and never sets the rate limit.
- **Retries.** A failure that may pass waits 5 s, doubling up to 5 minutes; after 6 tries the clip waits and later resumes. Refused credentials stop the target until the user tests the connection again. A clip the target will not take is skipped for 24 hours. An upload that lands no part in 3 rounds starts over.

### The upload, safe against a crash
- **Side by side.** At most 16 connections for the whole add-on (`transfer::lanes`) and 8 automatic clips at once, with parts of 16 MiB. One connection carried 121 Mbit/s on a 1.25 Gbit/s line in a measurement, so 9 fill 1 Gbit/s; with one packet in 10,000 lost at 20 ms a connection carries about 71 Mbit/s by Mathis' formula, so 14 would. A part is read only by a thread that holds a lane, so the uploads hold at most 16 parts in memory, 256 MiB at that size. A file of more than 10,000 such parts gets larger ones, because S3 takes no more, and the bound grows with them; all but the last have the same size, because R2 requires it.
- **The journal** is one file per running upload (`journal`), written after every part and deleted once the copy is in the sidecar.
- **Resume.** When the file is unchanged and the target still lists the journal's parts, only the missing parts are sent. Otherwise, and when the journal is older than 6 days, the upload is aborted at the target and starts over.
- **Leftovers.** At its start and once a day the add-on aborts the unfinished uploads under its prefix that no journal names, because they cost storage until then. The list does not say who began an upload, so two PCs on one bucket need a prefix each.

### Verify, then keep or remove
1. After the last part the target is asked what it holds. The copy is **verified** when the size and the ETag we compute from what was sent agree, and the CRC64NVME too where the target stores one.
2. A target that answers with another kind of ETag and no checksum gives an **unverified** copy: recorded and shown as such, never a reason to remove anything.
3. The copy goes into the clip's sidecar (`copies`); the journal goes.
4. **Keep** is the default. **Remove**, the user's choice per target, asks the target again, checks that the local file is still the one that was sent, and then deletes the video and only the video.

### The library's view
- A clip is on this PC, on this PC and in the cloud, or only in the cloud: sidecar and picture here, a verified copy, no video. Such a clip keeps its title, tags and collections without a network and takes nothing of the storage budgets.
- Retention never deletes an object. A clip it would remove that has a usable copy loses only its video.
- **Bring back** moves the clip: after a download proven against the copy, the copy is deleted. Retention and the automatic upload then leave the clip alone until the user sends it away again (`brought_back`).
- **Moving clips from one place to another** is a job of the app over two add-ons that do not know each other (`app::addons::moving`). A sidecar is no proof of a copy, because the folder, bucket or account behind it may have changed. So directly before each delete the second place is asked whether it holds the clip; without an answer the move waits.

### Playing from the bucket
- **A byte source instead of a file.** `bsp_media::read::ByteSource` stands for a local file and for the add-on's stream alike; `ui-player` never names `bsp-cloud`. A remote clip is read in ranges, each bound to the copy's ETag, so a replaced object is an error and never a mixed picture.
- **Cache.** Fetched blocks lie on the disk only while the clip is open; a second viewing fetches again. A clip larger than the user's cache budget (4 GiB by default) keeps the blocks around the reader (`bsp_cloud::source::cache`).
- **Clips and long recordings.** A clip has its index at the start. A long recording is fragmented, and opening it would walk every fragment over the line, so the add-on stores the result of that walk as a layout object beside it.
- **What does not stream.** Trim previews on the stream, but its save needs the video here. The app fetches it, cuts it, uploads the result and removes the video again as one job (`app::addons::trim`).
- **While a game runs** a clip still plays: the fetch threads stay on the recorder's processors (PL-07), and the read-ahead takes at most 1.5 times the clip's bitrate from the line.

### Credentials and settings
- **Keys** are in Windows' Credential Manager, written and read by the add-on's program only.
- **Settings** are in the add-on's own data folder (`bsp_cloud::settings`).
- **Connection test.** It writes, reads and deletes a small object under the prefix and learns which checksum the target stores. A key that may not delete passes; the add-on then offers only the local delete.

## Setup (`bsp-setup`)
`Backspin Setup.exe` installs per user and, run again, changes, updates or uninstalls. It links no program it installs: the CI builds it once and appends the base and the add-ons as an archive (`ci/pack-setup.sh`). It ends a running Backspin through the Restart Manager, never through a handle to another process (RL016). The design is the crate doc of `bsp_setup`.

## Files on disk
Clips, sidecars, settings, logs and caches: rule `desktop`, Clip library and Data folders. Beside those:

- `<stem>.bspinput` beside a clip recorded with input: its mouse movement and the presses of the capture set. It is no part of the video. It follows the clip to a storage, but never into a shared link; an export has it drawn in.
- `%LOCALAPPDATA%\Backspin\replay-buffer\`: the ring files of the SSD mode, deleted when their last handle closes. What a power loss left goes at the next session's start.
- `%LOCALAPPDATA%\Backspin\fallback-clips\`: clips whose clips folder could not be made. A long recording never goes there and fails at its start instead.
- `%LOCALAPPDATA%\Backspin\addons\<id>\`: an add-on's settings, upload journals and stream cache.
- `%APPDATA%\Backspin\collections.json`: the names, order and filters of the collections.
