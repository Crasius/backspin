---
paths:
  - "crates/bsp-store/**"
  - "crates/bsp-ipc/**"
  - "crates/bsp-events/**"
  - "crates/bsp-recorder/**"
  - "crates/bsp-cloud/**"
  - "crates/bsp-storage/**"
  - "crates/bsp-host/**"
  - "crates/bsp-app/src/main.rs"
  - "crates/*/src/platform/**"
---

# Desktop app: data folders, clip library, network, processes

## Data folders
- Every file the app keeps has its path in `bsp_store::AppPaths`: the config folder `%APPDATA%\Backspin` (settings, game profiles the user changed), the local folder `%LOCALAPPDATA%\Backspin` (logs, the library's catalogue, the thumbnail cache for clips whose folder takes no picture file, the timeline cache, crash-safe recording state, the clips no add-on had heard of when the recorder ended, the fallback clips folder `fallback-clips` for clips whose clips folder cannot be made, and the data folders of the add-ons `addons\<id>`, written only by the host: what an add-on keeps, and for a storage, under its id in the sidecars such as `cloud-s3`, the journals of running uploads and the cache of clips read from there) and the clips folder (default `%USERPROFILE%\Videos\Backspin`, user-configurable, one subfolder per game). Add a new file there; never build a data path elsewhere.
- Never write next to the executable, into the repository or into a machine-wide folder. The one exception is a game's documented integration file (rule `anticheat`, AC-04), written only after the user turned the integration on, and removed when they turn it off.
- Tests pass their own folders (`AppPaths::new`), so they never touch the user's data.

## Clip library
- A clip is a video file plus a sidecar JSON next to it (game, events with their times, source, trim, favourite, the user's feedback labels), plus its picture `<stem>.jpg` (`bsp_store::library::picture`): made at save, stamped with the moment it shows and the video's size, made again when stale; a rename takes it along, a delete deletes it with the clip. A clip recorded with input also has its companion `<stem>.bspinput` beside the picture (`bsp_input::file`): the input layer's track. It follows the clip through rename, delete, cut and recovery like the picture, to a storage's place and back (`bsp_storage::beside`), and a companion alone is no clip. A picture alone is no clip. The library's catalogue under the local folder (`bsp_store::library::catalogue`) is a cache of the sidecars that every program of Backspin shares; losing it loses nothing. Every change of a clip's files goes through `bsp_store::library`, whose writers step into it, so no program reads the clip folders to know what another one did.
- File names: `<game> <yyyy-mm-dd hh-mm-ss> <what happens>.mp4`, where "what happens" is the clip's event title ("Clutch 1v3, 3 kills", "Headshot", `bsp_model::clip::event_title`), else the kind's label ("Clip", "Auto clip", "Edit"). A long recording is named when it starts, before its events, so it keeps "Recording". A file is named once and never renamed afterwards, except by the user's own rename in the editor, which sets the title and the file name to it (`bsp_store::library::rename`).
- Retention: a storage budget per kind (auto clips, manual clips, long recordings) and an age limit, both user-set; favourites and manual clips are never removed automatically. Every delete of the app, the user's and retention's alike, deletes the files for good, never through the Recycle Bin.
- Copies: a clip's sidecar names each copy a storage made (the storage, a label, the size and time of the video it is of, whether it stands for the video, whether it plays, and the storage's own detail), and a storage changes only its own entry, under the clip's lock. A clip whose video is gone from the disk but has a copy that stands for it is a clip in the cloud, not a broken one: its sidecar and picture stay on the disk and the library shows it. Only such a copy lets its storage remove a local video, and it removes nothing but the video. Retention never deletes an object in a bucket; only the user's own delete does.
- Writes go through an atomic write (temp file next to the target, then a rename). A crash never leaves half a sidecar.
- A missing file means defaults. A corrupt file must not stop the app: start with defaults and tell the user when that loses real data.
- Caches have a size limit and an eviction rule stated in their module doc.

## Network
The design is `docs/architecture.md`, Cloud and Add-ons.
- **Internet access is allowed**. Any crate may link a network client, the recorder and the app included. The recorder may call a game publisher's own services for that game's integration, also while the game runs: first Riot's local Riot Client API on `127.0.0.1` and Riot's game services for VALORANT. Each such call is a documented or publisher-run service of that game, named with its hosts in `docs/games.md` (rule `anticheat`, AC-04).
- **What never connects:** no telemetry, no crash upload, no update check, no download of anything the app runs (`docs/product.md`). The app works without an account: only the optional Backspin Cloud add-on has a sign-in, and the base never asks for one. Game profiles ship with the app (rule `detect`, DT-08).
- **Listeners stay on loopback.** The listeners for official game APIs (CS2 and Dota 2 GSI) bind `127.0.0.1` on a fixed port the user can change, never `0.0.0.0`.
- **An add-on opens no connection.** The host opens it, only while the user has the add-on switched on, and only to the hosts its package asks for and the user allows, or to an address the user typed into its settings (`bsp_host::permission`). An endpoint is `https`; plain `http` only when its host is loopback (a test server). A clip goes only to a place the user said yes to, once per add-on and place.
- **Only automatic uploads wait for a game.** An upload a storage starts by itself, with the speed test and the sweep that belong to it, waits while a game runs; it takes "no game" from the recorder's status and nothing else, no answer means no such upload, and when a game starts its connections close within 5 s (our own bound). Everything else runs at once, with or without a game and without a wait of its own: every question to a service (account, plan, space, links), a connection test, and all the user asks for. Reading for the app runs on threads below normal priority, so the game keeps its CPU (rule `pipeline`, PL-07). Proven by the game-gate tests (rule `anticheat`, AC-09, names each). A game integration's calls to its publisher are no add-on work and pass no such gate.
- **Credentials live in Windows' Credential Manager only**, written and read by the host: the secrets of an add-on's settings and the refresh token of a sign-in, while the access token stays in memory. The user types a key into the app's masked field; the app hands it to the host in one message and keeps nothing. An add-on names a secret and never gets it: the host puts it into the request or the target. Never in a log line, an error text or a file (the settings file, a sidecar, an upload journal, a test fixture, the repository), and no message of a storage's pipe has a field for one. A type that holds a secret has no `Debug` or `Display` that prints it. Agents never ask for, read, print or store a key; the user types it in the app.
- **The Riot Client's lockfile password and the session tokens it hands out are credentials**: the recorder reads them for one attempt at a match report and sends them only to `127.0.0.1` and Riot's `pd` host. Where they are meanwhile: `AGENTS.md`, Secrets. Never stored, never logged, on no pipe but the recorder's line to the add-on host. No agent opens the lockfile or reads a token.
- **Logs** name a target by its id and a clip by its id or file name; never a key, a signature, a signed URL, the address of a public link or a response header that carries one.
- **Enforced by** review, the tests of the host's permissions and the game-gate tests; no lint limits where a connection comes from (repo-lint RL017 is retired).
- Why: internet access is not forbidden, because game integrations such as VALORANT's need the publisher's services, and a ban for every crate cost more than it protected. What never changes: nothing reports on the user, nothing updates itself, and nothing but the optional Backspin Cloud needs an account.

## Processes and rights
- Backspin is three processes (names: `bsp_model::exe`): `Backspin Recorder.exe` (tray, hotkeys, capture, replay buffer, auto clipping), `Backspin.exe` (library and editor) and `Backspin Host.exe`, one for all add-ons, which runs only while one is needed. Each is single-instance; they are joined by named pipes that only the same user can open (`bsp-ipc`). The UI starts the recorder if it is not running; closing the UI never stops a recording or an upload. The recorder and the app start the host, the recorder also at its own start while an add-on that works in the background is on. Neither ever loads, links or calls add-on code (RL018, RL019); what an add-on may do is decided in one place (`bsp_host::permission`). A crashed host is a closed pipe, never a stopped recording or a closed app.
- All run as the user (`asInvoker` manifest) and never ask for admin rights. A game that runs elevated cannot be reached by hotkeys from a non-elevated process (UIPI); the UI says so for that game instead of asking for elevation.
- Autostart is the per-user `Run` key, off by default, set only from the settings page.
- Child processes (an FFmpeg CLI fallback, if ever needed) start without a console window (`CREATE_NO_WINDOW` in a `platform/` module), with a timeout, and are killed when the parent exits.
- The release builds are GUI programs (`windows_subsystem = "windows"`): problems show in the UI, the tray state or the log file under the local folder.
- Logs never hold a path outside the app's folders and the clips folder, and never a window title of a non-game window.

## The maintainer's desktop
- Tests and probes start their own instance with a temp data root (`AppPaths::new`), in the background, without taking focus. They never drive, close or screenshot the maintainer's running instance (`.agents/rules/execution.md`).
