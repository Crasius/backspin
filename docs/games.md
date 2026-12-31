# Games

One entry per supported game: its anti-cheat, where its events come from and why no other source serves, what the recorder reads, how reliable the result is and what it cannot do (rule `anticheat`, AC-08; rule `detect`, DT-01 and DT-06). How a tracker, a line reader or a HUD profile works is in the crate doc of `crates/game-<id>/src/lib.rs` and its modules; the event kinds with their defaults are in its `src/events.rs`; the HUD profiles are in the game's add-on, `addons/<id>/game/hud/`.

**The same for every game:**

- It is an add-on the user can switch off. The game is then still recorded and clipped by hotkey, without auto clips.
- The recorder makes every read and request itself. Where a game has code, it runs in the add-on's sandbox and gets only what the recorder heard (`docs/architecture.md`, Game integrations).
- It is captured with Windows.Graphics.Capture of its window, or of the whole monitor when the user chose that or the window cannot be captured (AC-01). No process is opened beyond the watcher's image-path lookup, no memory, module or input is touched, and nothing is drawn over the game (AC-05).
- Event providers that run inside the game's process (overlay frameworks) are ruled out by rule `anticheat`, whatever they would offer.
- A HUD game's detector looks at a few regions of the captured frames, at up to 10 Hz. It reads no game file and no memory. The page of a game whose HUD must be in one language reads that language from Steam's app manifest of the game, or from the game's own settings file (`HudDef::needs` in its crate).
- A push game makes auto clips after the user installed its integration; every other source runs until the user switches the game off, except VALORANT's match report, which is off until switched on.

**Reliability** of a HUD game is precision and recall as `tools/detect-eval` measured them at 10 Hz, events matched within 1.5 s, on public videos the profile was not tuned on. The targets of DT-06 are 90 % precision and 95 % recall. Multi-kills are counted by the trigger policy from the kills and are not measured. The other sources state each event themselves.

## Counter-Strike 2
- Anti-cheat: VAC (Valve). `cs2.exe`, Steam app 730.
- Events: Valve's Game State Integration, for the components `provider`, `map`, `round`, `player_id`, `player_state` and `player_weapons`. CS2 reads the config file at its next start. A clutch also needs how many players are alive, which only the picture tells (Who is alive).
- AC review: the recorder reads what CS2 posts to the listener on `127.0.0.1`, after the user pressed Install, and one region at the top middle of the frames. It writes one text file into the game's `cfg` folder and deletes it on Remove (AC-04).
- Clips: one per round. The round's kills, its win and a clutch form one group.
- Clutch: the player is the last one alive of their side with an enemy alive, their side wins, and as the last one they made a kill or defused the bomb. What does not count, and why, is in `crates/game-cs2/src/clutch.rs`.
- One-tap: Valve's GSI page names the `player_weapons` component without its fields; field names and weapon types follow the open-source `csgo-gsi` crate.
- Modes: the values of `map.mode` are the internal names of Valve's "Game mode" page (<https://developer.valvesoftware.com/wiki/Game_mode>). No field tells Premier from Competitive or a community server from Valve's, so they share a switch. Retakes may come as `casual`, because Valve runs it as a skirmish on Casual.
- Facets: mode and map, from the match's first payload on.
- Who is alive: no other source states it to a player.

  | Source | Why not |
  |---|---|
  | Game State Integration, `allplayers_*` | The game sends it only to observers and GOTV |
  | The game's console log | Nothing we found shows that it states kills or deaths of a match on the player's side |
  | Match demos through Steam's share codes | They need an access key the user would have to fetch, and a Steam login or a bot account |
  | `backup_round*.txt` | Files of the computer that hosts the match |
  | Demos in the `replays` folder | Only there after the user downloaded the match by hand |

  The detector reads two numbers, how many of each side are alive, and no avatar. It looks only while a payload says that the player lives in a round that is played, in a mode whose auto clips are on. It finds the row by itself, whatever the player set in the game: avatars shown or hidden, Large Player Count, HUD scale from 0.9 to 1.1, HUD edges, HUD colour (`bsp_detect::counts`).
- Limits of the clutch: the row is found after about 15 s of play. Pictures of 16:9, 16:10, 4:3, 5:4, 3:2 and 21:9 are read, stretched ones too, 32:9 is not. Without a sure number there is no clutch: a flash or a bright wall behind the digits reads as nothing. The recorder logs one line per decided round, so a missed clutch can be traced.
- Reliability: Valve's integration states every other kind. The clutch was measured on 80 own recordings (2560 by 1440, 16:9, HUD scale 1), held out from the 58 the rule was made on. Both clutches in them were found and none was said wrongly, but two are too few for a rate. So every labelled moment was also played as if the player's side won there with a kill of theirs:

  | Moment | Said to be a clutch | 95 % range |
  |---|---|---|
  | The last one alive | 52 of 55 (94.5 %) | 85 to 99 % |
  | Not the last one alive | 0 of 594 | 0 to 0.6 % |

  Moments of one round look alike, so the true ranges are wider. On 0.5 % of the labelled frames one number was read wrong, which changes nothing here: only a 1 on the player's side makes a clutch. The three missed ones lay within 0.3 s after the last teammate fell, before a number holds. On 4 public videos in 4:3 stretched to 16:9 no number was read wrong. The large digits were read on 70 % of the frames and the small ones on 0 to 6 %, because the video's compression takes their few pixels.

## Dota 2
- Anti-cheat: VAC (Valve). `dota2.exe`, Steam app 570.
- Events: Valve's Game State Integration, for the components `provider`, `map` and `player`. Dota 2 posts only when started with the Steam launch option `-gamestateintegration`. Valve publishes no schema for it: field names and values follow two open-source clients, antonpup/Dota2GSI (<https://github.com/antonpup/Dota2GSI>) and tomasfarias/dota-gsi (<https://github.com/tomasfarias/dota-gsi>).
- AC review: as for CS2. The recorder also creates the folder `cfg\gamestate_integration` when a fresh install lacks it, and leaves it there on Remove.
- Clips: Dota 2 has no rounds, so kills group by time.
- Facets: none; no component asked for holds a mode.

## League of Legends
- Anti-cheat: Riot Vanguard, a kernel driver. `League of Legends.exe` is the match; the client `LeagueClientUx.exe` is not the game. Not on Steam.
- Events: Riot's Live Client Data API, which the game serves during a match over HTTPS on `127.0.0.1:2999` (<https://developer.riotgames.com/docs/lol#game-client-api_live-client-data-api>). Nothing is installed. Before a match loads the API refuses connections, which is normal.
- TLS: the certificate is checked against the root Riot offers for it, <https://static.developer.riotgames.com/docs/lol/riotgames.pem>, shipped as `crates/game-league/src/riotgames.pem` with its digest pinned by a test.
- Payload sources: Riot's page above and its sample event list (<https://static.developer.riotgames.com/docs/lol/liveclientdata_events.json>).
- AC review: Riot documents this API for programs beside the game. The recorder connects only to `127.0.0.1:2999`, sends GET requests and reads JSON. The League Client API (LCU), which Riot does not support for third-party apps, is not used.
- Facets: the match's mode, as the API names it (`CLASSIC`, `ARAM`).

## THE FINALS
- Anti-cheat: Easy Anti-Cheat and Embark's own systems. Embark warns that overlays and tools can be flagged. `Discovery-d.exe` or `Discovery-e.exe`, Steam app 2073850.
- Events: the game has no official API, so the HUD: the event banner below the crosshair, timed by the kill marker around it, because the game shows its banners one after another and a banner can come seconds after its kill.
- AC review: the regions are the banner, the crosshair and the elements that show only while the player is dead.
- Needs: the English HUD and the default colour mode, at the default HUD scale.
- Not read: headshots (the banner's word is the same for every kill), mode, map and contestant class, so no facets.
- Reliability: no held-out set of public videos exists, so no number is stated.

## Battlefield 6
- Anti-cheat: EA Javelin, kernel level, with Secure Boot required (<https://www.ea.com/games/battlefield/battlefield-6/news/battlefield-6-anticheat-update-season-1>). `bf6.exe`, Steam app 2807960, also through the EA app.
- Events: the game has no official local API, so the HUD: the score tags left of the crosshair.
- AC review: one region of the frames.
- Needs: the English HUD. Any colour mode works. An install from the EA app does not tell its language, so its page only lists the supported one.
- Limits: REDSEC (Battle Royale) is not supported, and the page says so. The recorder does not tell the modes apart, so the rule still runs there and miscounts: `KILL CONFIRMED` reads as a second kill. An assist tag beside a living kill tag is not reported by design, which costs assist recall.
- Reliability: 4 public videos (two PC, Xbox, PlayStation), 5,412 s, scored against labels corrected on the frames after the run.

  | Kind | Precision | Recall |
  |---|---|---|
  | Kill, headshots included | 96.6 % | 95.5 % |
  | Assist | 92.0 % | 79.3 % |

## VALORANT
- Anti-cheat: Riot Vanguard, a kernel driver that starts with Windows. `VALORANT-Win64-Shipping.exe`; `VALORANT.exe` only starts it. Not on Steam.
- Events: Riot has no official local live API for VALORANT (<https://developer.riotgames.com/docs/valorant>), and its public API needs a production key and answers only after the match. So three sources, each for what it states best:
  - **The game's log** `%LOCALAPPDATA%\VALORANT\Saved\Logs\ShooterGame.log` states the match, its mode and map, its rounds and its end, but no kills. It has no line for a round's start; we take 7 s after the last round's end (our own). An event passes only inside a match whose mode the user keeps on. A log that stops opens that gate again.
  - **The kill feed on the HUD** states the player's kills and deaths live. The profile reads no word, so one serves every language.
  - **The match report** of Riot's `pd` service states kills, round results and ceremonies after the match. It is off by default, and while it is on the detector rests, so no round is clipped twice. A report that fails leaves that match without auto clips.
- The match report is a reviewed exception to AC-04: its endpoints are not documented by Riot for third-party use and are called with the player's own session. The steps follow the community documentation (<https://valapidocs.techchrism.me/endpoint/entitlements-token>, <https://valapidocs.techchrism.me/endpoint/match-details>). While it is off, nothing of Riot is read. Only the five `pd` hosts in `game_valorant::riot::HOSTS` are ever asked. No other player's id, name or moment leaves the parser. Password, tokens and player id live for one attempt only: in the recorder's memory, which makes every request, and in the sandbox of the VALORANT add-on, which works out the next one and can neither read files nor reach the internet. Between the two they pass over a pipe that only programs of the same Windows user can open. Nothing of the session is written to a file, a log or the settings.
- AC review: the HUD regions are the kill feed, the kill banner's ring and the spectator prompt. Of the game's files the recorder reads its log alone, shared and read only; no line of it is copied anywhere. With the match report on, after a match it reads the Riot Client's lockfile, asks the client's local API on `127.0.0.1` for the session's tokens and Riot's host for the finished match. It opens no other file and asks no other host than the game's package names.
- Not checked: whether the Riot Client's local API chains to the pinned root (League's). If it does not, the report fails with a sentence that says so.
- Facets: mode and map. Competitive, Unrated and Premier share one path in the log and so one switch.
- Limits: a native 16:9 picture only, not 4:3 stretched to 16:9; the default colour mode only. A stream overlay over the feed's right end hides tiles, a tile wider than the region is not read, nor is a death by the player's own ability. Match details state a kill's finishing damage and not where it hit, so there is no headshot.
- Reliability: 16 public Twitch sections (6 Team Deathmatch, 10 in round modes; HUDs in 8 languages), 14,224 s.

  | Kind, by the detector | Precision | Recall |
  |---|---|---|
  | Kill | 96.0 % | 97.3 % |
  | Death | 96.8 % | 96.8 % |

## Overwatch
- Anti-cheat: Blizzard's own (Defense Matrix). `Overwatch.exe`, Steam app 2357570, also through Battle.net.
- Events: no official API with the events of a match and no match log (`Documents\Overwatch\Logs\Overwatch.log` is the voice-chat log), so the HUD: the elimination notice below the crosshair.
- AC review: one region below the crosshair and two small ones at the top corners.
- Needs: the English HUD, the default colours and a 16:9 picture. A Battle.net install does not tell its language.
- Limits: a Play of the Game can fire as an elimination, and the page says so ("POTG clips"). The recorder does not tell the modes apart. Quick Play, Competitive, 6v6, Stadium and Mystery Madness were measured; other modes show the same notice.
- Reliability per kind: 6 public videos (Competitive, open queue Push, 6v6, Stadium), 4,205 s, scored against labels corrected on the frames after the run. One of them, which its uploader dimmed, holds most missed kills: without it, elimination recall is 92.2 %. The assist threshold was set after this run, so its numbers are not blind.

  | Kind | Precision | Recall |
  |---|---|---|
  | Elimination | 85.5 % | 72.6 % |
  | Assist | 82.6 % | 90.5 % |

## Deadlock
- Anti-cheat: Valve's own. `deadlock.exe`, Steam app 1422450, on Steam only.
- Events: no Game State Integration and no log with kill lines. The game sets markers in Steam's Timeline, but no documented interface lets another program read them. So the HUD: the kill and assist badges at the top centre.
- AC review: three regions of the frames.
- Needs: the default colours. The badge words are not translated on a German HUD; other languages are not checked.
- Limits: the recorder does not tell the modes apart, and the Sandbox's target dummies make kill events. Not read: deaths (the `Respawn in:` label moves into the shop when it opens), objectives (the HUD does not say who took one) and the result of a Street Brawl round (the score names no winner).
- Reliability: 3 public videos (Standard, Ranked, Street Brawl), 4,500 s, labelled before the first tuning run. The four misses are badges shown while the player was dead and spectating, which are held back by design.

  | Kind | Precision | Recall |
  |---|---|---|
  | Kill | 100 % | 96.7 % |
  | Assist | 100 % | 92.1 % |

## Apex Legends
- Anti-cheat: EA Javelin on PC, in place of Easy Anti-Cheat. `r5apex_dx12.exe`, or `r5apex.exe` for DirectX 11; Steam app 1172470, also through the EA app.
- Events: Respawn's LiveAPI sends events only in custom matches, and there is no log and no match file. So the HUD: the notice under the crosshair.
- AC review: the notice's region and a strip at the foot of the picture.
- Needs: the English HUD. An EA app install does not tell its language.
- Colour mode: any. Only Control's kill lines and the kill leader's line need the red enemy name, because white point lines imitate their short words.
- A knock is a kind of its own and no kill: the game credits the elimination to the player who knocked, and both fall into one fight clip.
- Limits: the recorder does not tell the modes apart. Not read: deaths, because a knock can still end in a revive, and the match win. An assist whose white name starts with a clan tag is lost; a notice on a bright or red-tinted ground is read late or not at all.
- Reliability: 9 public battle royale videos, 8,841 s, scored against labels corrected on the frames after the one run, so the precision is an upper bound.

  | Kind | Precision | Recall |
  |---|---|---|
  | Knock | 100 % | 98.5 % |
  | Elimination | 97.2 % | 97.2 % |
  | Squad wipe | 93.9 % | 70.5 % |
  | Assist | 100 % | 73.7 % |

## KovaaK's
- Anti-cheat: the install ships Anybrain's SDK. `FPSAimTrainer-Win64-Shipping.exe`, Steam app 824270.
- Events: the stats file the game writes after each finished run into `FPSAimTrainer\stats` of its install. A run that beats the best earlier one of its scenario is a highscore, and so is a scenario's first run. Its clip holds the whole run, so a run longer than the replay buffer makes none.
- AC review: the recorder asks Windows for change notifications on that one folder, lists it and reads the CSV files there, opened so that the game's own writes never wait. It reads no other game file.
- Facets: the scenario, known only once the run is over, so a clip of an abandoned run or of the menu has none.

## Aim Lab
- Anti-cheat: none known. `AimLab_tb.exe`, Steam app 714010, shown as "Aimlabs", its name in Steam.
- Events: the replay file the game writes after each finished run below `%USERPROFILE%\AppData\LocalLow\Statespace\aimlab_tb\Users\<id>\Replay`. That folder keeps only the latest 50 runs, so the best earlier run also comes from the game's own database of every run, `LocalDB\Klutch.bytes` (SQLite). Highscores work as for KovaaK's, per task and mode.
- AC review: folder and JSON files as for KovaaK's. Once per task played in a session the recorder opens the database read-only through the system's SQLite for one `SELECT`, which holds a shared lock for about a millisecond, and closes it; it writes nothing. It never reads `WindowsPlayer_AuthSettingsData.json`, `prefs.bin` or `SaveFile.es3`. A replay file also holds the player's Steam id and settings, which the reader skips.
- Facets: the task, as KovaaK's scenario.

## Recorded input (every game)
- What: relative mouse movement, mouse buttons and wheel, and the presses of the keys in the capture set, for the input overlay. They come from the Raw Input reports of the recorder's own hidden window, the registration the mouse hotkeys use. No cursor position, no key state poll, no text.
- When: only while a session records input for its game, and only what came in while a window of that game was in front all the time. The recorder looks after every read of its queue and every 100 ms; two looks more than 250 ms apart prove nothing about the time between them, so what came then is dropped (`crates/bsp-recorder/src/input/front.rs`). So nothing typed into another program is kept, and up to 100 ms after a switch back are lost. A key outside the capture set is never stored, and nothing is stored while the typing guard holds. The guard has limits, stated in `bsp_input::guard`: a chat opened with another key than Enter is noticed only from the second foreign key on.
- Where it goes: into memory, then into `<stem>.bspinput` beside the clip, never into the video. It leaves this PC only with its clip, to the storage the user chose; a shared link never holds it. The log gets counts and times only.
- Anti-cheat (AC-03): Raw Input is the operating system's own delivery of the user's devices to any program that registers, and takes nothing from the game. No hook, no synthesised input, no handle to the game. repo-lint RL016 checks the recorder for the banned calls.

## Press depth of a keyboard with analog keys (every game)
- What: how far each key of the capture set is pressed, on keyboards that send this by themselves: Wooting, the Razer Huntsman analog boards (only while Razer Synapse runs) and NuPhy HE. The recorder reads the vendor's own HID collection, the one the maker's configurator reads. Boards that give their depth only when a program keeps asking (DrunkDeer, Keychron and Lemokey HE, Madlions, Redragon K709HE) are named in the settings and never read.
- **Nothing is ever sent to a keyboard.** A write would go through the channel a configurator uses for actuation points, rapid trigger, remaps and macros. So no code for it exists: the handle is opened for reading only, and repo-lint RL016 denies the HID write calls.
- When: a handle that can read is open only while a session records the depth. To find the keyboard, the recorder opens each HID collection with no access right for its ids and closes it at once. A depth is kept under the same conditions as a key, and goes the same way.
- Anti-cheat (AC-01 to AC-03): reading a vendor's HID collection is no hook and no injection, and the handle is to a device interface, never to the game.

## Steam artwork
A game's picture is looked up in this order (`crates/ui-settings/src/ui/art.rs`): the user's own, the Steam client's from `<Steam>\appcache\librarycache\`, the art its add-on brings, the icon of its program file, none. All are files on this disk. Nothing is fetched, no Steam API is called and no process is touched.

An add-on brings art only for a game that also installs without Steam (`addons/<id>/game/header.jpg`, `hero.jpg`). The files were fetched once and resized; the game's `Game::art_credit` is the notice shown with them. Their sources:

- League of Legends: Riot's splash art of Ahri (classic skin), <https://ddragon.leagueoflegends.com/cdn/img/champion/splash/Ahri_0.jpg>, under Riot's "Legal Jibber Jabber" policy.
- VALORANT: Riot's loading-screen art of the map Ascent, under the same policy.
- Battlefield 6: Steam's store header (`header_image` of <https://store.steampowered.com/api/appdetails?appids=2807960>) and library hero (<https://cdn.cloudflare.steamstatic.com/steam/apps/2807960/library_hero.jpg>).
- Overwatch: Steam's store header (Season 5) and library hero.
- Apex Legends: Steam's library header and library hero.

## Games without a profile
Every other game records too, with the replay buffer, hotkeys, bookmarks and long recordings, but without auto clips, which need a source.

- **How a game is found.** The catalog and the games the user added count by their executable. A program in a store's install folder, or one Windows' own game list names, is a candidate; so is any program whose window in front is full screen. A candidate records once its own process passed the evidence rule: it draws with the GPU, decodes no video, presents frames continuously, and somebody plays it. No list of program names decides anything. The rule with its numbers: the module docs of `crates/bsp-capture/src/evidence/mod.rs` and `discovery.rs`. Each ended attempt is a line in the discovery log.
- **Remembering.** The recorder keeps each found or added game in `games.json`; the tray's "Don't record" switches one off. A found game whose process fails the check in three sessions in a row is forgotten.
- **When Windows' GPU counters cannot be read**, a remembered game still records and an unknown program is never taken for a game; the user can add it.
- **What is read** (AC-02, AC-03; `tools/ac-proof` runs these reads against a process to prove them):
  - Per process: its image path from the kernel's process table, which opens no process. Only where that fails, a `PROCESS_QUERY_LIMITED_INFORMATION` handle is opened, read and closed at once.
  - Per window: what `EnumWindows` gives, its style and menu, and its rectangle. A title only through `GetWindowTextW`, which for another process's window copies the caption the system holds and sends the game no message.
  - Which window is in front: `GetForegroundWindow` and `GetWindowThreadProcessId`, polled, with no hook.
  - For the evidence, only while an attempt runs: the `GPU Engine` performance counters of the process, which open no process; the paths under `HKCU\System\GameConfigStore\Children`; the session's idle time and whether a controller's reading changed; and one 3 s capture session that counts frames and reads none.
  - Of a program file the user picked: its version resource, from the file on disk.
- **AC review:** all of it is read from outside the process. Per-game anti-cheat entries are not kept for these games.
