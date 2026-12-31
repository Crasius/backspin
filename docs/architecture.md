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
 └──────────────▲─────────────────── named pipes (bsp-ipc) ───────────────▲────────────────┘
                │ status, commands          what a game said, what it means│ is a game running
 ┌──────────────┴─ Backspin.exe (on demand) ─┐   named pipes  ┌───────────┴─ Backspin Host.exe (on demand) ─┐
 │ library, player, editor, settings,        │◄──────────────►│ every add-on in a sandbox of its own        │
 │ places for add-ons                        │ views, answers │ files, internet, secrets; the storages      │──► the user's storage
 └───────────────────────────────────────────┘                └─────────────────────────────────────────────┘
```

- **The recorder** holds everything that must never stop. It has no UI toolkit and links no add-on code; idle, it is a tray icon and a game watcher (PL-07). Its threads: `crates/bsp-recorder/src/lib.rs`.
- **The app** reads the clips folder directly and sends commands to the recorder. Closing it changes nothing in the recorder. No `ui-*` crate links the engine (RL005, RL006).
- **The host** is the one program that runs add-ons (Add-ons). The app and the recorder start it when an add-on has something to do; with every add-on off there is none.
- **An export** that encodes again runs in a process of its own, `Backspin Recorder.exe --worker`, so a fault in it cannot end the replay buffer (`bsp_engine::export`). A queue gives its next export to the same worker, which saves the start of a process and of the graphics card's driver.
- **Who connects.** The host opens every connection of an add-on; the recorder may ask a game's publisher for data (rule `desktop`, Network).

## Recording pipeline (`bsp-engine`)
Rule `pipeline` holds the rules for this path.

1. **Game watcher (`bsp-capture`).** Every 1.5 s it finds the running games and their windows. Games in the catalog and games the user added count at once. Any other program counts only on evidence of its own process: it draws with the GPU, decodes no video, presents frames continuously and is played. There is no list of programs to exclude. What it reads and why that is safe beside an anti-cheat: `docs/games.md`, Games without a profile.
2. **Capture (`bsp-capture`).** Windows Graphics Capture of the game's window, or of its monitor when the window cannot be captured. The callback hands on the surface itself with its QPC time, and the surface goes back to Windows once the card has read it: a copy would be one more piece of work for the engine the game draws with (`bsp_engine` module `frame::capture`). Windows 11 draws a yellow border around the captured game until the user allows borderless capture; the border is on the screen only, never in the recording. An HDR display is captured as FP16 and read again only when Windows reports a change (`bsp_capture` module `display`).
3. **Pacer.** Turns irregular arrivals into the constant rate of the settings by duplicating or dropping (PL-05).
4. **GPU convert (`bsp-gpu`).** One compute pass to NV12, or to 4:4:4 where the session records it. HDR is tone-mapped to SDR here: clips are always SDR. While a detector runs, a pass of its own reduces the HUD regions to a few KB (Detection); no picture leaves the GPU for it.
5. **Encode (`bsp-encode`).** The hardware encoder of the GPU that captures, through its vendor's own SDK: NVENC, AMF or oneVPL, chosen by the adapter's vendor alone. There is no fallback to another API or to the CPU, so a missing or outdated vendor runtime records nothing and says so. A codec the GPU lacks does fall back (AV1, HEVC, H.264). 4:4:4 is recorded only where the same card also plays it, else 4:2:0. The session names both. Every GOP is closed and 1 s long, because a clip can start only on a keyframe.
6. **Audio (`bsp-audio`).** Up to three tracks: the game's process tree, always; everything else and the microphone, each only when the user turned it on. Where Windows has no process loopback, the game's track holds the whole PC sound and the second one stays closed.
7. **Replay ring (`bsp-ring`).** The encoded packets under a byte budget, evicted in whole GOPs, in RAM or mostly in a file on an SSD. No file I/O runs under the ring's lock or on an encoder thread. A slow or failing disk keeps its blocks in RAM, at most 256 MB for all rings together (our own). Past that the ring gives up its oldest waiting GOPs, says how much is missing, and refuses a clip that would take the RAM it needs to go on (module `spill`).
8. **Writers (`bsp-media`).** A clip is a snapshot of the ring, remuxed to MP4 without encoding again. A long recording is a second reader of the same packets into fragmented MP4, one fragment per GOP, so a crash loses at most the last one (PL-08).
9. **Health and statistics.** Counters per stage, conversion time, encoder latency, stuck or single-colour frames and device loss reach the app and the tray icon (PL-09).

On a CPU with 3D V-Cache on one CCD the threads run on the other one, which leaves the cache to the game (PL-07). The host and the export worker follow the same rule (`bsp-process`).

### Several games at once
Every running game has a replay buffer, but the stages above run only for the one in front, so the cost stays that of one game. Code: `bsp_engine` control modules `run`, `run::front`, `live`, `effects`.

- **A run** is everything the control thread holds for one running game: session, effective settings, trigger policy, recent events and ring. At most two exist (`MAX_RUNS`, our own). A third game ends the run that held the capture least recently, never the one that holds it.
- **The holder** is the run whose stages run. It changes when another running game has been in front for 500 ms (`FOCUS_HOLD`, our own). The desktop, the Alt+Tab switcher and launchers change nothing. A long recording pins the holder, so its file has no hole.
- **Park and resume.** A run that loses the capture gives back the encoder and the audio captures, and keeps its ring, its device and its capture session. The session stays because Windows Graphics Capture grows the process's GPU memory with every session that starts and stops (measured: 29 MB on a monitor, 1 MB on a window) and never gives it back (`bsp_capture::session`, Park). The price is that the compositor keeps copying the parked game's frames into its pool.
- **Stretches.** A parked ring has a hole in time, and so has one that gave up blocks. A clip is cut inside one stretch, never across a hole (`bsp_ring`, Stretches). A manual clip just after a switch also saves the previous game's part of the window when it is at least 5 s long.
- **Events go to the run of the game their source names**, never to the holder by inference, so a parked game's events still make clips from its ring. The HUD detector sees only the game in front.
- **Settings.** Each run has its game's own values. A change that restarts a replay buffer, the holder's or a parked one, waits until the user applies it.

## Game integrations (`addons/<id>`, `crates/game-*`, `bsp-games`, `bsp-integration`)
A game with auto clips is an add-on. Its package says what the game is; the recorder reads that and listens to the game; the game's code, where it has any, runs in the add-on and says what was heard. No machinery names a game.

- **The package** (`addons/<id>`) holds the game's facts as data (names, executables, match modes, event kinds, event sources) and in `game/` its HUD profiles and pictures. A game read from the screen alone is data without code.
- **The game's crate** (`crates/game-<id>`) is where those facts and the code are written: one `GAME`, on `bsp-model` and `bsp-integration` only. It opens no file, socket or thread, so it builds for the sandbox as it is. The contract is the module docs of `bsp-integration`; `addons/kit-game` makes an add-on of a crate.
- **Event kinds** are declared per game (`src/events.rs`), with their words, their mark on the timeline, their shipped clip seconds and what they count as (a headshot counts as a kill). No list of all kinds exists, so the policy, the settings page, titles and the library work from the declarations.
- **The registry (`bsp-games`)** links no game. The recorder and the app read the packages at their start and whenever one is switched or changed. A game whose add-on is off or not installed keeps its name: it is recorded and clipped by hotkey, and its earlier clips still read right. A game from elsewhere may bring screen rules only: the recorder and the app open files, ports and connections for our own games alone (`bsp_integration::Description`).
- **Who does what.** The recorder keeps everything that touches a game (the listener, the requests, the files, the frames), because it must be there when the kill happens. What it heard goes as a question to the add-on, and the answer brings the moments. A step that needs a request says so in its answer; the recorder checks it against what the game declared and makes it.
- **Nothing hangs on the host's life.** A game's code keeps nothing between two questions: what it has to know goes back to the recorder with each answer (`bsp_integration::Memory`). So the next host gets the question again as it was, and no moment is lost. A late answer still counts at the time the game said it, and the game's auto clips wait for it as long as the replay buffer holds their start (`bsp_engine` modules `holds` and `control::late`).
- **Without the host** the recorder goes on: capture, the replay buffer, hotkey clips and screen rules need none. The recorder starts one beside a game whose add-on has code, for an add-on that works in the background and when somebody listens to what happened. A host that ends is replaced at once, one that did not live 20 s at most every 20 s (`bsp_recorder::host`).
- **Adding a game:** the steps are in the crate doc of `crates/bsp-games/src/lib.rs`; besides the crate, the package and the registry it needs its section in `docs/games.md` and a row in `docs/addons/games.md`. The `addon.json` of a game without code is written from the crate by the test in `bsp-games` module `crates`, run with `BACKSPIN_WRITE=1`. Adding a HUD language: a folder `addons/<id>/game/hud/<code>/` and its code in the crate's `HudDef::languages`.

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
| Numbers on the screen | The detector reads two numbers the game's payloads lack; its code makes the event of both | CS2 (clutch) |
| Hotkeys | Bookmarks and manual clips; a bookmark only marks and makes no clip | every game |

- **Match facts** (`control::run::facts`) are how one source helps another: the log states the mode and the rounds; the mode gate and the trigger policy use them for the events of every source.
- **A match report comes minutes after the moments**, so the ring holds the length of a match while that source runs with an SSD buffer. The report's clock is placed on ours by the median over the round ends that both time. Without a report the match gets no auto clips and one notice says why.
- **Trigger policy** (`bsp_policy`, `policy::rules`; DT-02) is pure. Events close in time form a group, and in a game with rounds the round does. A group makes one clip, however many targets it meets, when one of its moments has its target on or a streak's condition is met; otherwise its events stay markers. It is final before its start leaves the replay buffer.
- **Settings hold only what the user changed** from the values a game's kinds ship with. There is no global level, and an unknown id stays in the file and is ignored.
- **A clip describes itself.** Its sidecar stores the words, mark and meaning of every kind its markers use, so a clip keeps its words when the game later renames or drops a kind (`bsp_model::clip`, which also holds the history of the format).

## Detection (`bsp-detect`, `addons/*/game/hud/`, `tools/detect-eval/`)
Rule `detect` holds the rules. The detectors run in the recorder on the profiles of the games' packages; no add-on's code takes part. They are hand-written rules over colours, layout, text masks and shapes; there is no machine learning.

1. **GPU:** at most ten times a second each cell of the profile's HUD regions gets class bits: colour ranges, or local contrast where text stands on a changing ground.
2. **CPU:** rules read the finished masks: a banner's word and name with the word's text mask (DT-04), a kill marker, a kill feed, an emblem ring, a badge disc, two numbers. Which game uses which: `docs/games.md`.
3. **Fusion:** hysteresis turns readings into events (DT-05), a second source raises the confidence, and the dead state drops what the HUD shows of a teammate the dead player watches (`bsp_detect::dead`).

`tools/detect-eval` runs the same code on recorded clips and compares its events with labels; a kind is scored together with the kinds that count as it. The dataset folder lies outside the repository: `clips/` (links to source videos), `labels/` (one JSON per clip, from the review in the editor or a reviewed run), `runs/` (evaluation output and contact sheets).

## App (`bsp-app`, `ui-*`)
- **Shell:** the window and its painter are our own, on Direct3D 11 (`ui-shell`), so a large video is a layer of its own and a new picture needs no frame of the interface. Each page draws from the window's top, and its 56 px head is the window's title bar (`ui_base::platform::title_bar`). The clip stage (viewer and trim) lies over the library, which keeps its place behind it.
- **Theme and widgets:** `ui-theme` holds the design roles, `ui-widgets` the controls, shown together in its gallery. Rule `ui` says how to use them.
- **Overlays:** what add-ons draw over a picture and the user's own pictures are one list per clip, game or all games. The clip editor and the settings edit it with the same crate, `ui-overlay`, so the two never drift.
- **Library:** the sidecars are the only durable record of a clip. The catalogue (`bsp_store::library::catalogue`) is a cache of them that every program of Backspin shares, so none reads the clip folders to learn what another one did. A clip's collections are ids in its sidecar, so they survive a rename, a move and a copy to a storage; the names and filters are in one file.
- **Video decode (`bsp-decode`):** always on the graphics card, through Windows' D3D11 video interface, one way for every vendor, never on the CPU, not even in tests (RL020). A clip decodes on the card that draws the window and, where that one refuses it, on the one that records. What neither decodes, and a driver known to crash or to draw wrong pictures, fails with a sentence and nothing stands in.
- **Player:** the audio output is the clock, and the UI thread never decodes. A thread of its own shows each picture when it is due (`ui_shell::film`).
- **Editor:** a trim is a lossless remux from the keyframe before the in point, with an edit list that hides the frames before it. "Save with overlay", the export presets and re-encodes run in the worker process.

## Add-ons
Most of what Backspin shows beyond recording, the wall of clips and the player is an add-on, ours too: every game, collections and tags, the input overlays, the storages. How to write one: `docs/addons/README.md`. The boundary is rule `desktop`, Network, and the layer table in rule `crates`; repo-lint RL018 and RL019 check it.

- **An add-on is a folder** with `addon.json`, `addon.wasm` and its pictures. `addon.json` says what it adds and what it may do before any of its code runs; the tool writes it from the add-on's `setup`, so there is no second list. A theme and a game that only brings HUD profiles have no code.
- **One contract (`backspin-contract`)** is plain data compiled into the host, the app, the recorder and every add-on. `contract.txt` shows all of it on one page and a test compares it, so no change of the wire goes unseen.
- **A view is data.** An add-on says what it shows as a tree of the app's own widgets, and the app draws it. So an add-on never draws a pixel of the window, never holds up a frame and looks like the rest. `bsp-view` alone decides where each part stands, for every painter: the app (`ui-view`) and a picture without a window (`bsp-draw`).
- **Places.** An add-on adds to the app's places and to places other add-ons open. The app asks who added something and names no add-on anywhere.
- **The wall is the game's.** The core knows clips and what an add-on said about them, no match and no score. A game's add-on says how its clips are grouped and what a group's heading says.
- **What it may do.** An add-on has no file, no socket and no environment. It asks for each kind of access with a reason the user reads; `bsp_host::permission` is the one place that decides. A secret goes into a request without the add-on seeing it. Once an add-on has heard a clip's sound or seen the player's keys, everything it sends needs the user's yes, also when it got them from another add-on.
- **What it can break:** its own instance. Memory, processor time and stack are bounded (`bsp-wasm`). Machine code is made by our own compiler only, in a process of its own (`bsp-addon-compile`), so no program that stays holds a compiler; a compiled file in a package the user installed is never loaded.
- **Whose it is.** Ours lie beside the programs, come with the setup and change with it alone: nothing downloads or updates an add-on. Any other one the user installs in Settings, Add-ons, from the one file `backspin pack` makes of it or from its folder. A new one takes a yes first, to who made it and to all it wants to do, and so does what a new version wants beyond the one before (`bsp_host`, `install`). Settings and secrets hang on an add-on's id, so an id of ours is nobody else's (`bsp_store::packages::is_reserved`).
- **Whom it needs.** While an add-on it cannot work without is off, missing or of the wrong version, an add-on rests and its row says why. One function answers that for the host, the app and the recorder (`bsp_store::packages::needs`).
- **At rest** an add-on has no instance. Videos an add-on makes (`bsp-studio`) go through the export worker, and those nobody asked for with a click wait while a game runs.

## Cloud (`bsp-cloud`, `bsp-storage`, the storages)
Three add-ons keep copies of clips outside this PC: `s3-storage` (a bucket of the user's), `network-share` (a folder on a network share) and `backspin-cloud` (our own service). `bsp-cloud` holds what every place shares: targets, plan, gates, transfer, verification, streaming. `bsp-storage` is the engine, the loop over it. Every number here is our own unless a source is named.

### Who does what
- **The add-on** says where the clips go and which ones, as plain data, and brings its settings page. It never gets a byte of a clip or a key.
- **The host** sends and reads, one engine for each storage. It is a process of its own for a reason: in the recorder, gigabytes of file reads would sit beside the game and a fault would end the replay buffer; in the app, nothing would upload while the window is closed.
- **The app** plays a clip from files the engine fills, and sends the user's actions on a clip as commands.
- **The recorder** starts the host while a storage that works in the background is on, and answers whether a game runs.
- **Clips go only where the user said yes to**, once per add-on and place; another bucket or other keys are another place.
- **Pipes.** An engine reads the recorder's status on the recorder's pipe and serves a pipe of its own to the app. No message carries a key or a byte of a clip.
- **Before 0.8.0** each storage was a program of its own. The host takes over its settings, keys and sign-in once (`bsp_host::takeover`). The sidecars, journals and folders keep the old ids `cloud-s3`, `share` and `backspin-cloud` (`bsp_store::packages::name_in_sidecars`).

### The crate
Only the host links `bsp-cloud` and `bsp-storage` (RL005, RL019). What the app and the recorder need to know of copies is plain data in `bsp-model` and `bsp-ipc`. `gate`, `plan` and `verify` are pure; `platform` holds what Windows is asked.

### A folder in the network (`network-share`)
Leaner than a bucket: one clip at a time, no speed test, quiet line or hours, and no speed limit of its own; one set for another storage slows it too. A file is written under a temp name past this PC's cache and renamed when it is complete, never over another file. Its checksum is made of the bytes as they go; before a video leaves this PC because of the copy, the copy is read back whole and has to agree (`bsp_cloud::target::share`). Access is Windows' own, or a login the user saved in the Credential Manager.

### Addresses somebody else signs (`backspin-cloud`)
It keeps clips in the storage service that belongs to Backspin, for a user who signed in and has a plan. There is no address and no key to set up.

- **Signing in** is the authorization code flow with PKCE in the user's browser, run by the host for any add-on that asks. The refresh token lives in the Credential Manager alone, and the add-on sees no token. A new one is stored before its access token is used, because a refresh token that is spent twice ends the sign-in.
- **The bytes go straight to the storage**, at addresses the service signs for minutes (`bsp_storage::storage`, module `signed`). An address counts only when it is `https` on a host the add-on may reach. The service names each object, so the sidecar records its id, and a copy belongs to one account.
- **A full plan** lets no further upload start; those on their way have their space and end.
- **A library on another PC.** Clips the account holds and this PC never knew join the library by themselves, as clips only in the cloud. A clip that was deleted here stays away until the user picks "Add to library" (module `missing`).
- **When a plan ended** nothing goes up, and the clips play until the service deletes them.
- **Links to clips** (module `links`): a browser plays one sound track, no fragments and no 4:4:4, so such a clip gets a second file made for its link. That file is written down before anything else happens to it, so a crash leaves none in the user's space for good. Before a copy is deleted on the user's word, every link to the clip ends.

### The target contract
The engine, the gates and the journal know only the trait `bsp_cloud::target::Target`. What the settings offer hangs on `TargetTraits`, never on a target's name: removing the local file is offered only for a target that proves an unchanged copy and reads ranges, and only from such a target does a clip play.

### What uploads
- **No stored queue.** What is due is computed from the library each round (`plan`): clips of the chosen kinds, older than the user's age, without a verified copy of the video as it is now, oldest first. A file changed in the last 10 minutes waits.
- **Objects** lie under `<prefix>/<game folder>/<file name>`. The sidecar goes last, so a sidecar in the bucket means the clip beside it is whole.
- **Names in a bucket are given once** (`bsp_cloud::target`): the clip's name with 64 random bits behind it, which the app does not show. So two PCs, a delayed request and an earlier build never meet under one name, and no upload has to look for a free one. On a share people look into the folder, so there a clip keeps its name or takes the next free one, `clip (2).mp4`.
- **A new version of a video** goes up as a clip of its own. The copy before it stays whole until the new one is proven and recorded.
- **Everything of a clip** (`bsp_cloud::beside`). The copy records what the place holds of the picture, the input track and the sidecar; what changes here goes up again without the video. Input data the user removed is deleted at every place too, and nothing brings it back.
- **Back into a library.** "Add to library" adds the bucket's clips this library lacks, on the user's click only. A folder in the network cannot list them.
- **By hand.** An action the user started on a clip (upload, bring back, remove, delete) does not wait for the game, the hours or the quiet line, and a game that starts does not stop it. The pause, the connection and the speed limit still hold for an upload.

### The gates
An automatic upload runs only while every gate is open; they are checked before a clip and once a second while it runs. The first closed one is the reason the settings show.

| Gate | Open when | Default |
|---|---|---|
| Place | the add-on is on, its place is set up, its last test passed | off |
| Pause | the user did not pause | |
| Hours | the time lies in one of the user's windows | always |
| Connection | Windows reports internet; a metered line only when the user allowed it | metered: no |
| Game | the recorder has reported no game for 60 s; no answer counts as closed | |
| Quiet line | this PC's other traffic stayed under the threshold for 30 s | 20 % of the line's upload speed |
| Rate | always; everything that goes up is held at the user's limit | no limit |

- **Game.** When a game starts, the automatic uploads drop their connections at once: at most 5 s from the start of the game to the last byte (rule `desktop`). Parts in flight are sent again later.
- **Quiet line.** Read from the counters of the interface that routes to the target, less our own bytes. Other traffic above the threshold for 10 s closes the gate; counters that cannot be read close it too. It sees only this PC; other devices in the house are protected by the rate limit alone, and the settings say so.
- **Rate.** One count for the whole host, so the limit holds for the sum of clips, links, the speed test and an add-on's own requests. Of several storages' limits the lowest holds (`bsp_cloud::limit`).
- **Measuring the line.** The threshold comes from the speed the user typed, else from the speed test, else from an assumed 100 Mbit/s. The test (`bsp_cloud::measure`) runs after the first passing connection test, when the user asks and when the interface changes, never during a game and not beside an upload. Each of its connections sends for at most 8 s or 64 MiB. It does not wait for the quiet line, whose threshold it sets, and never sets the rate limit.
- **Retries.** A failure that may pass waits 0.3 s, doubling up to 5 minutes; after 10 tries in a row the clip waits and later resumes. The first wait is short because most such failures are over at once, and a part keeps its lane while it waits. Refused credentials stop the target until the user tests the connection again. A clip the target will not take is skipped for 24 hours. An upload that lands no part in 3 rounds starts over.

### The upload, safe against a crash
- **Side by side.** 8 automatic clips at once, with room for 8 more the user asked for; parts of 16 MiB. 16 connections at first for the whole storage (`transfer::lanes`): one carried 121 Mbit/s on a 1.25 Gbit/s line in a measurement, so 9 fill 1 Gbit/s; with one packet in 10,000 lost at 20 ms a connection carries about 71 Mbit/s by Mathis' formula, so 14 would. A faster line needs more, and on a slow one more only make a stop dearer: the next clip begins with as many as one that went whole in one go showed the line to carry, 16 to 48, and a longer transfer goes on by what the line carries, 8 to 96, for itself alone (`bsp_storage::uploads`, module `count`). A clip that comes back has a count of its own, a move begins with 48, and a network share keeps its 16. The files beside a video go once it is there, to a bucket the picture and the input track together, the sidecar last. A file of more than 10,000 such parts gets larger ones, because S3 takes no more; all but the last have the same size, because R2 requires it.
- **Memory.** No part is ever whole in memory: it goes from the disk into the buffer its connection encrypts it from, so the lanes bound the memory whatever the size of the parts. An SSD is read without the system's cache, so an upload pushes no file of a game out of it; a hard disk is read in larger blocks, because each part read beside another costs it a seek (`transfer`, module `file`).
- **A slow connection** holds nobody up: at the end of a file its part goes a second time over a faster one, but only where the target proves which of the two it kept (`transfer::upload`).
- **The journal** is one file per running upload (`journal`), written after every part and deleted once the copy is in the sidecar.
- **Resume.** When the file is unchanged and the target still lists the journal's parts, only the missing parts are sent. The parts that are up are read once more here and held against their sums, because a file of the same length and time may still be another one. Otherwise, and when the journal is older than 6 days, the upload is aborted at the target and starts over.
- **Leftovers.** At its start and once a day the engine aborts unfinished uploads under its prefix, because they cost storage until then. Another PC of the user may be uploading to the same place, so one goes only when nobody can resume it: this PC began it and its journal is older than 6 days, it began more than 7 days ago, or it is a speed test's.
- **A whole object is never deleted** when an upload is given up, not even one it made itself: another PC may have taken it for its copy since.

### Verify, then keep or remove
1. After the last part the target is asked what it holds. The copy is **verified** when the size agrees and so does the target's own CRC64NVME of the object, where it keeps one, or else the ETag we compute from what was sent.
2. A target that answers with another kind of ETag and no checksum gives an **unverified** copy: recorded and shown as such, never a reason to remove anything, neither the video here nor the copy it replaces.
3. The copy goes into the clip's sidecar (`copies`); the journal goes.
4. **Keep** is the default. **Remove**, the user's choice per target, asks the target again, checks that the local file is still the one that was sent, and then deletes the video and only the video.

**Deleting a copy** takes only what is the copy's; what nobody can tell stays, and the user hears it (`bsp_storage::deletes`). While the clip's video is on this PC, its sidecar first says that the copy stands for nothing, because the program can end between the two steps. A copy that another one replaced goes by itself only when this library sent it under a name given once, and only while the new one is there: any other may be the only copy another PC has.

### The library's view
- A clip is on this PC, on this PC and in the cloud, or only in the cloud: sidecar and picture here, a verified copy, no video. Such a clip keeps its title, tags and collections without a network and takes nothing of the storage budgets.
- Retention never deletes an object. A clip it would remove that has a usable copy loses only its video.
- **Bring back** moves the clip: after a download proven against the copy, the copy is deleted, unless a file that lies beside the video there did not come too. A download that was cut goes on where it was. Retention and the automatic upload then leave the clip alone until the user sends it away again (`brought_back`).
- **Moving clips from one place to another** (`bsp_storage::carry`) is the host's work: the app orders it, and it goes on without the app and after a restart. A clip that is not on this PC goes from place to place through memory alone. A copy in the first place is deleted only behind one that this PC made itself in the second, held against the sums of its bytes and looked at again right before the delete. So one whole copy is always left, whatever other PCs do meanwhile. Two versions of one clip, as after a cut at one place alone, both stay and the user hears it. A small file at both places makes a second PC wait with its move; no delete rests on it.

### Playing from the bucket
- **A byte source instead of a file.** `bsp_media::read::ByteSource` stands for a local file and for a clip on its way alike; `ui-player` never names `bsp-cloud`. The engine reads the clip in ranges, each bound to the copy's ETag, so a replaced object is an error and never a mixed picture. It writes them into files and tells the app which parts are there (`bsp_media::held`); no byte of a clip crosses a pipe.
- **What comes first** is what the player waits for, then the whole clip behind it. A read brings many blocks in one request, because a storage refused a clip that cost it hundreds of them (`bsp_cloud::source`).
- **Cache.** Fetched blocks stay on the disk while the engine runs, so a second viewing reads them there; the folder is emptied at its start and end. When they exceed the user's budget (4 GiB by default), the clip viewed longest ago goes first, and a clip larger than the budget keeps the blocks around the reader (`bsp_cloud::source::cache`).
- **Clips and long recordings.** A clip has its index at the start. A long recording is fragmented, and opening it would walk every fragment over the line, so the engine stores the result of that walk as a layout object beside it.
- **What does not stream.** Trim previews on the stream, but its save needs the video here. The app has it fetched, cuts it, uploads the result and removes the video again as one job (`app::addons::trim`).
- **While a game runs** a clip still plays: the fetch threads stay on the recorder's processors (PL-07), and only the user's limit for downloads slows them.

### Credentials and settings
- **Keys** are in Windows' Credential Manager, written and read by the host only (`bsp_host`, module `keep`).
- **Settings** are the add-on's own, kept by the host like those of every add-on. What the engine learns itself (the last test, the line's speed, a pause) is its `storage.json`.
- **Connection test.** It writes, reads and deletes a small object under the prefix and learns which checksum the target stores. A key that may not delete passes; then only the local delete is offered. A test holds for the place and the secrets it was made with.

## Setup (`bsp-setup`)
`Backspin Setup.exe` installs per user and, run again, changes, updates or uninstalls. The user picks the add-ons: the first install has all of them, an update keeps what the user left out or uninstalled and adds what no setup offered before (`bsp_setup::plan`). The installed copy carries every package, so "Add or remove" on the app's Add-ons page opens it and nothing is downloaded. It links no program it installs: the CI builds it once and appends the programs and the add-ons as an archive (`ci/pack-setup.sh`). It ends a running Backspin through the Restart Manager, never through a handle to another process (RL016). The design is the crate doc of `bsp_setup`.

## Files on disk
Clips, sidecars, settings, logs and caches: rule `desktop`, Clip library and Data folders. Beside those:

- `<stem>.bspinput` beside a clip recorded with input: its mouse movement and the presses of the capture set. It is no part of the video. It follows the clip to a storage, but never into a shared link; an export has it drawn in.
- `<stem>.film-<id>` beside a clip: a picture or a video the user laid over it (`bsp_store::library::films`). It follows the clip on this PC and into a folder. No storage takes it yet.
- `%LOCALAPPDATA%\Backspin\replay-buffer\`: the ring files of the SSD mode, deleted when their last handle closes. What a power loss left goes at the next session's start.
- `%LOCALAPPDATA%\Backspin\fallback-clips\`: clips whose clips folder could not be made. A long recording never goes there and fails at its start instead.
- `%LOCALAPPDATA%\Backspin\addons\<id>\`: what an add-on keeps; for a storage, under its id in the sidecars, the upload journals, the downloads that go on and the stream cache.
- `%LOCALAPPDATA%\Backspin\clip-move.json`: a move of clips between places, so that it goes on after a restart.
- `%APPDATA%\Backspin\collections.json`: the names, order and filters of the collections.
