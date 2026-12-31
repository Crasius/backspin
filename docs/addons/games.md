# What a game knows

Everything below stands on the clip, so an add-on reads it long after the game was closed. The id is what `clip.game` holds and what `clips::find().game("cs2")` takes.

| Game | Id | `clip.session(..)` | `clip.moments_of(..)` |
|---|---|---|---|
| Aimlabs | `aimlab` | `scenario` | `highscore` |
| Apex Legends | `apex-legends` | | `assist` `kill` `knock` `squad_wipe` |
| Battlefield 6 | `battlefield-6` | | `assist` `headshot` `kill` `multi_kill` |
| Counter-Strike 2 | `cs2` | `map` `mode` | `clutch` `death` `headshot` `kill` `match_win` `multi_kill` `one_tap` `round_win` |
| Deadlock | `deadlock` | | `assist` `kill` `multi_kill` |
| Dota 2 | `dota-2` | | `assist` `death` `kill` `match_win` `multi_kill` |
| KovaaK's | `kovaaks` | `scenario` | `highscore` |
| League of Legends | `league-of-legends` | `mode` | `assist` `death` `kill` `match_win` `multi_kill` |
| Overwatch | `overwatch` | | `assist` `kill` `multi_kill` |
| THE FINALS | `the-finals` | | `assist` `kill` `multi_kill` `revive` |
| VALORANT | `valorant` | `map` `mode` | `assist` `clutch` `death` `first_blood` `flawless` `kill` `knife_kill` `match_win` `multi_kill` `spike_defuse` `spike_plant` `team_ace` `thrifty` |

A session's values are the game's own words: `clip.session("map")` is `de_dust2` in Counter-Strike 2 and `Ascent` in VALORANT. A headshot counts as a kill, so `moments_of("kill")` finds it too.

## Who finds a moment

The recorder has the tools: it takes the picture of the game, opens its files and ports, and makes the clip. What to look for and what it means comes from the game's add-on, in one of two ways:

| | On the screen | In a file or on a port |
|---|---|---|
| **The add-on brings** | Rules: where to look, which colours, which word is which moment. No code | Code that gets the text and answers with moments |
| **It stands in** | `profile.json` and a small picture for each word | `src/lib.rs` |

`addons/the-finals` is a whole game made of rules: `game/hud/en/profile.json` holds them all. `addons/cs2` with `crates/game-cs2` turns the reports of Counter-Strike 2 into kills and rounds.

In an add-on that brings a game of its own, a reload counts at once, also while the game runs: the code, the kinds of moments and what the recorder looks for on the screen. The recorder changes its rules between two moments, a minute later at the latest, and the replay buffer goes on. Rules that do not load leave the ones before at work, and the app says why.
