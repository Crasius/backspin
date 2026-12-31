# Product: Backspin

Backspin is a game recorder for Windows. It keeps a replay buffer of your game, saves clips by hotkey or by itself when something happens in the game, records long sessions, and gives you a clip library and a trim editor. It works without any network. An optional cloud module, off by default, moves old clips to your own storage or to storage you rent from us, and plays them from there.

## Principles
1. **The game comes first.** Recording must not cost the game frames you can feel (budgets: rule `pipeline`, PL-07).
2. **No frame lost.** At the chosen quality the recording drops nothing, and every drop is counted and shown.
3. **Anti-cheat safe.** No injection, no hooks, no game memory, no overlay (rule `anticheat`).
4. **Your data, your choice.** The app works without an account; only the optional Backspin Cloud needs one (Cloud). No telemetry, no update check, no social features. The cloud module connects only while you have it switched on, and then only to the storage you picked. A game integration may call its game publisher's own services (rule `desktop`, Network).
5. **Quiet.** It lives in the tray, starts with a game, and asks for nothing while one runs.

## Recording
- **Replay buffer (lookback).** While a game runs, the last seconds stay as encoded video and audio: 15 s to 20 min, 2 min by default. The buffer lies in a file on an SSD, which leaves the RAM to the game. On any other kind of drive, or when you choose it, it stays in RAM. A hotkey toggles it.
- **Clip hotkey.** Saves the buffer's last N seconds as a clip (default 120 s), without encoding again, within a second. A second hotkey saves a short clip (default 30 s). Feedback is a short sound, never an overlay. The clip, recording and bookmark hotkeys act only while the recorded game is in the foreground; in any other program their keys belong to that program. The replay buffer's hotkey acts everywhere.
- **Long recording.** A hotkey starts and stops a full-session recording to disk. It is crash-safe and comes from the same encoder (no second encode). The replay buffer keeps running alongside. A hold-to-record mode records while the key is held.
- **Bookmarks.** A hotkey drops a marker into the running recording or buffer. Every clip saved afterwards over that moment shows it; a bookmark never makes a clip of its own. Events from auto clipping also mark it. While a long recording runs, the game's events become markers of the recording at their moment and kind instead of auto clips; manual clips still save.
- **Quality.** AV1, HEVC or H.264 on the GPU's hardware encoder: NVIDIA, AMD or Intel. Any other GPU, or a driver that is too old, records nothing, and the settings say why. Native or scaled resolution, 30 to 240 fps at a constant rate, quality by preset, bitrate or level, with the size of an hour of play shown beside it. HDR is tone-mapped to SDR.
- **Audio.** Separate tracks: the game's own sound, always; everything else (voice chat, music, system sounds) and the microphone, both off by default. Where Windows cannot capture one program's sound alone, the game's track holds everything the PC plays, voice chat included, and the track for everything else stays closed. No virtual device and nothing to set up. Per-track volume and mute in the editor.
- **Sources.** The game's window by default, a monitor as fallback. Games record without setup; one the recorder does not find is added under Games, Add a game. "Don't record" in the tray turns a game off while it runs. A game without a profile gets everything but auto clips (`docs/games.md`, Games without a profile).
- **Health.** Black or stuck capture, encoder failure and audio device loss are detected, recovered and shown in the tray (rule `pipeline`, PL-09).

## Automatic clips
- **Sources.** An official local API where the game has one, the files or the log a game writes, its publisher's match data, or rules that read HUD signals in the frames the recorder already captures, without machine learning (rule `detect`). The games and how each one works: `docs/games.md`.
- **KovaaK's and Aim Lab.** A run that beats your best of its scenario or task, or is its first, becomes one clip from the countdown to the results screen, named by scenario and score (`VT FlyTS Advanced S5 - 541`).
- **Policy.** One clip per fight, not per kill: kills up to 1:30 apart become one clip, which then waits 30 s for more. In a game with rounds one clip holds a whole round. A fight becomes a clip when it hits a target you turned on: a multi-kill, a win, or every single kill if you want that. In a round the final kill count must match a chosen tier exactly (2K, 3K, 4K, Ace), so a round that climbs from 2K to 4K is one clip, made when 4K is selected. No clip is longer than the replay buffer holds. A cooldown and a limit per day keep the number down. No auto clip starts while a long recording runs (Bookmarks).
- **Per game.** Each game brings its own kinds of events and the targets they ship with. You can change them, copy one game's rules to another (the targets both have) and reset a game to what it ships with.
- **Your feedback.** Keeping, trimming or deleting an auto clip is recorded locally as a label. The labels measure the detectors and tune their thresholds (rule `detect`, DT-10).
- **Split into clips.** A long recording's menu cuts it into the clips its game's rules make of its moments, lossless and beside it, as if auto clips had run instead. The recording stays.

## Library
- Clips grouped by game and day, newest first or oldest first; filters for auto, manual and favourites; search by game, event, title and tag.
- Tags: your own short words on a clip (lower case, one spelling, at most 16 per clip), stored in its sidecar. The library suggests the tags already in use.
- Collections: your own folders of clips, nested to any depth. A clip belongs to any number of them, put there by hand or by a collection's saved filter. A collection shows its sub-collections' clips too.
- Hover preview of the clip's moments, instant playback, favourite, rename, delete (for good, after a question), copy the file itself to paste it elsewhere.
- Game tiles with the game's art from files on this PC, never fetched (`docs/games.md`, Steam artwork).
- Storage view: space per game and kind; retention rules (rule `desktop`, Clip library).

## Cloud
Optional and off by default (the design: `docs/architecture.md`, Cloud).
- **Your bucket.** One S3-compatible bucket: Amazon S3, Backblaze B2, Cloudflare R2, MinIO or any other by its endpoint. You enter endpoint, bucket and keys once and test the connection. On another PC, "Add to library" adds the clips your library is missing, with their pictures, titles and tags; the videos stay in the bucket.
- **Network share.** Old clips move to a folder on a NAS or another PC's share by the same rules and play from there. A copy is read back whole before the clip on this PC is deleted because of it.
- **Backspin Cloud.** For players without storage of their own: an account, a plan with a fixed amount of space, and clips on storage that we rent. It is in a closed test: an account needs an invitation or a gift, and plans are not sold yet. It comes with every download and is off until you sign in. Sign in on another PC and your library there fills with your clips. When the space is full, new clips stay on this PC. When your plan ends, your clips stay there for 7 days; we email you before they are deleted.
- **Links to clips.** If the plan includes it, "Share link" makes a public link that plays the clip in a browser, in original quality or as a smaller copy. The page shows the clip's title, game, map, mode and moments. "Stop sharing" ends the link and deletes what was made for it, never your clip.
- **Where clips go.** Settings, Storage asks: only on this PC, or to one of the installed places. A place that holds the only copy of a clip stays on when you pick another one, so the clip still plays.
- **Move clips.** Every storage page moves all its clips away: back to this PC, into any folder or to another storage add-on. Many go at once, and clips that are only online go right from one place to the other without filling your drive. The copies in the first place stay, or are deleted one by one, each only after the new place has a new copy whose bytes were checked. Of a clip that was trimmed in one place alone both versions stay, and Backspin says which clip that is. Clips that come back stay, whatever the space and age limits say. Backspin never overwrites a file in the folder. A move into a folder takes the clips out of the library when they are nowhere else, and Backspin says so before. A move goes on during a game and after you close Backspin, and continues after a restart. While another of your PCs moves clips at the same place, it waits. It works after a Backspin Cloud plan ended too, for as long as the clips are still there.
- **Automatic upload.** Clips older than an age you set, of the kinds you chose, upload by themselves with everything that belongs to them. What you change later follows without the video, and input data you remove from a clip is deleted there too. Any clip can be uploaded right away from its menu.
- **Only when it disturbs nothing.** An automatic upload never runs while a game runs; one started by hand does. It also waits for a quiet line, the hours you set and an unmetered connection, and keeps to a rate limit; of these a network share has only the rule about games.
- **Verified.** A clip counts as uploaded once the bucket reports it with the right size and checksum. Then the local file stays, or is deleted from this PC if you chose that for the target; staying is the default.
- **Seamless playback.** A clip that is only in the cloud stays in the library with its picture and plays like a local one, buffered from the bucket, also while a game runs. You can bring it back to the PC or remove a local copy by hand.
- **Visible.** The library marks where a clip is. The add-on's page says what uploads, what waits and why, and what failed, which one click tries again.

## Editor
- Trim in and out with keyboard and mouse, exact to the frame and always lossless: the export starts at the keyframe before the in point, with an edit list that hides the frames before it.
- Per-track audio volume and mute.
- Export presets for sharing: an encoded copy of a clip, a selection or Trim's kept part, written to one Exports folder. Shipped: Discord (fits 20 MB), YouTube (24 Mbit/s, 1440p60) and Compact (8 Mbit/s, 1080p60). A preset a clip is too long for is disabled and says why.
- Re-encode: old or very large clips encoded again smaller in their own place, also clips in a cloud storage. One question before it starts names what is replaced and what loses size or frame rate. A clip that would not get smaller stays as it is.
- Events of the clip shown on the timeline (kill markers), so trimming to the moment is one click.
- An input layer: the mouse's trail on a pad and the pressed keys, recorded beside the video while the game is in front. It shows over the clip as a layer you switch on per clip, place and style; it is never burned in at recording. Typed text is not stored: only the keys of a capture set are kept, and none while you type.
- Your own pictures: a PNG or JPEG, such as a logo, lies over a clip in one list with the input layer. You drag and size it on the clip and choose when it shows, for one clip, a game or all games. "Save with overlay" puts it into a new video; an upload does not take it along.

## Add-ons
Every game, input layer and storage is an add-on that runs in a sandbox and gets only what its manifest names (`docs/architecture.md`, Add-ons). The setup shows ours by group, all of them switched on, and leaves out what the user switches off; a game without its add-on is still recorded and clipped by hotkey. Settings, Add-ons switches each one on or off, uninstalls it, and opens the setup again to add or remove more. Ours change only with Backspin: there is no store and no download.

One that somebody else made is a file the user picks in Settings, Add-ons: Backspin says who made it, that it neither made nor checked it, and what it may do, and asks before it installs it.

## Settings
- **First start.** A few pages before the library: the language and the codec test, settings that suit the PC, the hotkeys, the sound and the clips folder, the games, what add-ons ask, and what the app does. Each page can be skipped, and Settings, General starts them again.
- **Per game.** Recording and Audio are the defaults for all games; a game follows them until you set a value for it. A change for the running game says what it does: it applies from the next use, applies now, or restarts the replay buffer, and then it waits for your Apply.

## Out of scope
- An account for anything but Backspin Cloud, feeds, comments, watermarks, telemetry, an update check.
- An in-game overlay (rule `anticheat`, AC-05).
- Live streaming to a platform.
- macOS and Linux.
