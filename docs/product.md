# Product: Backspin

Backspin is a game recorder for Windows. It keeps a replay buffer of your game, saves clips by hotkey or by itself when something happens in the game, records long sessions, and gives you a clip library and a trim editor. It works without any network. An optional cloud module, off by default, moves old clips to your own storage and plays them from there.

## Principles
1. **The game comes first.** Recording must not cost the game frames you can feel (budgets: rule `pipeline`, PL-07).
2. **No frame lost.** At the chosen quality the recording drops nothing, and every drop is counted and shown.
3. **Anti-cheat safe.** No injection, no hooks, no game memory, no overlay (rule `anticheat`).
4. **Your data, your storage.** No account with us, no telemetry, no update check, no social features. The cloud module connects only while you have it switched on, and then only to the storage you named. A game integration may call its game publisher's own services (rule `desktop`, Network).
5. **Quiet.** It lives in the tray, starts with a game, and asks for nothing while one runs.

## Recording
- **Replay buffer (lookback).** While a game runs, the last N seconds stay as encoded video and audio. You set N from 15 s to 20 min; the default is 2 min. The buffer lives mostly in a file on an SSD, which leaves the RAM to the game, or in RAM (Settings, Recording, "Keep it in"). The SSD is the default and is offered only when that file's drive is an SSD. On a hard disk, a USB drive or a card drive the buffer stays in RAM. A hotkey toggles the buffer on and off.
- **Clip hotkey.** Saves the buffer's last N seconds as a clip (default 120 s), without re-encoding, within a second. A second hotkey saves a short clip (default 30 s). Feedback is a short sound, never an overlay. The clip, recording and bookmark hotkeys act only while the recorded game is in the foreground; in any other program their keys belong to that program. The replay buffer's hotkey acts everywhere.
- **Long recording.** A hotkey starts and stops a full-session recording to disk. It is crash-safe and comes from the same encoder (no second encode). The replay buffer keeps running alongside. A hold-to-record mode records while the key is held.
- **Bookmarks.** A hotkey drops a marker into the running recording or buffer. Every clip saved afterwards over that moment shows it; a bookmark never makes a clip of its own. Events from auto clipping also mark it. While a long recording runs, the game's events become markers of the recording at their moment and kind instead of auto clips; manual clips still save.
- **Quality.** AV1, HEVC or H.264 on the GPU's hardware encoder, whichever of them the GPU has. NVIDIA records through NVENC, AMD through AMF and Intel through oneVPL, each the vendor's own SDK and nothing else. A GPU of another vendor, or one whose vendor runtime is missing or too old, records nothing, and the settings' graphics card row says which SDK records or why none does. Resolution native or scaled; 30 to 240 fps at a constant frame rate. Rate control by preset (Balanced by default, or Near lossless; its bitrate follows the picture's size and frame rate), by your own bitrate or by a quality level, with the size an hour of play takes shown beside it. HDR capture is tone-mapped to SDR.
- **Audio.** Separate tracks: the game's own sound, always (process loopback of the game, no virtual device, nothing to set up; where Windows has no process loopback, the game track records the whole PC's sound and the next track stays closed); everything else (voice chat, music, system sounds); and the microphone. The last two are optional and off by default. Per-track volume and mute in the editor.
- **Sources.** The game's window by default, a monitor as fallback. Games record without setup: the built-in games by their executable, any other game by what its process does (`docs/games.md`, Games without a profile); a game the recorder does not find is added under Games, Add a game. The recorder remembers each game it found. While one runs, "Don't record" in the tray turns it off, and "Record" turns it back on. The settings list only the games with auto clips. Games without a profile get the replay buffer, the clip hotkeys, bookmarks and long recordings; auto clips need a profile (Automatic clips).
- **Health.** Black or stuck capture, encoder failure and audio device loss are detected, recovered and shown in the tray (rule `pipeline`, PL-09).

## Automatic clips
- **Sources.** Each supported game has its own event source: an official local API where the game has one (Valve's Game State Integration for CS2 and Dota 2, Riot's Live Client Data API for League of Legends), the files a game writes for the player (KovaaK's and Aim Lab runs), the game's own log and match data (VALORANT), or rules that read HUD signals in the frames the recorder already captures, without machine learning (rule `detect`). The games and how each one works: `docs/games.md`.
- **CS2** example: kills, headshots, one-taps, round wins and match wins become events, one event per moment, and a round's kills make its multi-kill (2K to Ace). The app writes the GSI config file into the game's `cfg` folder when you turn the integration on.
- **KovaaK's and Aim Lab.** A run that beats your best of its scenario or task, or is its first, becomes one clip from the countdown to the results screen, named by scenario and score (`VT FlyTS Advanced S5 - 541`).
- **Policy.** Per event kind: on or off, pre-roll and post-roll. One clip per fight, not per kill: kills up to 1:30 apart become one clip, which then waits 30 s for more. In CS2 one clip holds a whole round. A fight becomes a clip when it hits a target you turned on: a multi-kill, a win, or every single kill if you want that. A multi-kill is a fight with at least the number of kills you set (2 to 30). In a game with rounds it is a round of a chosen tier (2K, 3K, 4K, Ace, each on its own); the round's final kill count must match a tier exactly, so a round that climbs from 2K to 4K is one clip, made when 4K is selected. No clip is longer than the replay buffer holds. Then a cooldown and a limit of auto clips per day. No auto clip starts while a long recording runs (Bookmarks). Auto clips are marked as such in the library.
- **Per game.** Each game brings its own kinds of events and the targets they ship with (a headshot counts as a kill, so the Kill target clips it too). You can change a game's targets, tiers or least kills, seconds, fight span, cooldown and auto clips per day, copy one game's rules to another (the targets both games have), and reset a game to what it ships with.
- **Your feedback.** Keeping, trimming or deleting an auto clip is recorded locally as a label. The labels measure the detectors and tune their thresholds (rule `detect`, DT-10).
- **Split into clips.** A long recording's menu cuts it into the clips its game's rules make of its moments, lossless and beside it, as if auto clips had run instead. The recording stays.

## Library
- Clips grouped by game and day, newest first or oldest first; filters for auto, manual and favourites; search by game, event, title and tag.
- Tags: your own short words on a clip (lower case, one spelling, at most 16 per clip), stored in its sidecar. The library suggests the tags already in use.
- Collections: your own folders of clips, nested to any depth. A clip belongs to any number of them, put there by hand or by a collection's saved filter (game, events with a least count, tags, how it was saved, favourite, date, length, title, where it is). A collection shows its sub-collections' clips too. The library shows collections in a rail at the left (Ctrl+B). C adds the clip, the selection or the Viewer's clip through a popover that narrows as you type; tiles dropped on a rail row join it; a collection's rules are one editable sentence over its wall.
- Hover preview of the clip's moments (or the whole clip, or off), instant playback, favourite, rename, delete (for good, after a question), show in folder, copy path, copy the file itself to paste it elsewhere.
- Game tiles with the game's art from the Steam client's own cache when Steam has it (`docs/games.md`, Steam artwork); never fetched.
- Storage view: space per game and kind; retention rules (rule `desktop`, Clip library).

## Cloud
Optional and off by default (the design: `docs/architecture.md`, Cloud).
- **Target.** One S3-compatible bucket of yours: Amazon S3, Backblaze B2, Cloudflare R2, MinIO or any other by its endpoint. You enter the endpoint, bucket and keys once and test the connection. The keys go to Windows' Credential Manager.
- **Network share.** A second, separate add-on moves old clips to a folder on a NAS or another PC's share (`\\nas\clips`) by the same age, kinds and keep-or-remove rules, checks each copy by reading it back and plays the clips from there. It uses Windows' own sign-in, or a user name and password kept in the Credential Manager. The page's test says whether the folder answers, takes files and how much space is free.
- **Automatic upload.** Clips older than an age you set (days, weeks or months), of the kinds you chose (auto clips, manual clips, long recordings), upload by themselves with their sidecar and picture. A clip can also be uploaded right away from its menu.
- **Only when it disturbs nothing.** An automatic upload never runs while a game runs; one started by hand does. Only while this PC's line is quiet, within a rate limit, in hours you can set, and not on a metered connection unless allowed. An upload that stops continues where it stopped.
- **Verified.** A clip counts as uploaded once the bucket reports it with the right size and checksum. Then the local file stays, or is deleted from this PC if you chose that for the target; staying is the default.
- **Seamless playback.** A clip that is only in the cloud stays in the library with its picture and plays like a local one, buffered from the bucket, also while a game runs. You can bring it back to the PC or remove a local copy by hand.
- **Visible.** The library marks where a clip is (on this PC, uploading, in the cloud too, only in the cloud, failed). The settings show the state, what waits and why it waits.

## Editor
- Trim in and out with keyboard and mouse, exact to the frame and always lossless: the export starts at the keyframe before the in point, with an edit list that hides the frames before it.
- Per-track audio volume and mute.
- Export presets for sharing: a re-encoded copy of a clip, a selection or Trim's kept part, written to one Exports folder that Explorer opens when it is done. Shipped presets: Discord (fits 20 MB), YouTube (24 Mbit/s, 1440p60) and Compact (8 Mbit/s, 1080p60), edited under Settings, Export. Start an export from the clip menu's Export, from Export in the Viewer, Trim and full screen, or with X and a digit. A preset a clip is too long for is disabled and says why.
- Re-encode: old or very large clips encoded again smaller in their own place, one clip or a selection, also clips in cloud storage, which are fetched, re-encoded and uploaded again. Templates: the game's current recording settings, High, Balanced and Small. One question before it starts names what is replaced and any clip that goes below the picture size or frame rate it was recorded at. A clip that would not get smaller stays as it is.
- Events of the clip shown on the timeline (kill markers), so trimming to the moment is one click.
- An input layer: the mouse's trail on a pad and the pressed keys, recorded beside the video while the game is in front. It shows over the clip as a layer you switch on per clip, place and style; it is never burned in at recording. Typed text is not stored: only the keys of a capture set are kept, and none while you type.

## Settings
- Hotkeys (keyboard and mouse buttons), recording quality, buffer length, clip lengths, folders and budgets, audio devices and tracks, per-game profiles and auto clip rules, start with Windows, GPU selection, the cloud module (Cloud).
- **Per game.** The Recording and Audio pages are the defaults for all games. Under Games each game has its own Recording and Audio tabs: a value follows the default until you set it for that game. You add games there by hand, from the ones the recorder has seen or as a program file. A change for the game that runs right now says what it does: it applies from the next use, applies now (bitrate, quality level, buffer length, cursor), or restarts the replay buffer, and then it waits for your Apply.

## Out of scope
- An account with us, sharing links, feeds, comments, watermarks, telemetry, an update check. Storage of our own: the cloud module writes only to a bucket or share you own.
- An in-game overlay (rule `anticheat`, AC-05).
- Live streaming to a platform.
- macOS and Linux.
