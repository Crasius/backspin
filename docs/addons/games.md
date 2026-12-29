# What a game knows

Everything below stands on the clip, so an add-on reads it long after the game was closed. The id is what `clip.game` holds and what `clips::find().game("cs2")` takes.

| Game | Id | `clip.session(..)` | Facts | `clip.moments_of(..)` |
|---|---|---|---|---|
| Aimlabs | `aimlab` | `scenario` | `Run` | `highscore` |
| Apex Legends | `apex-legends` | | | `assist` `kill` `knock` `squad_wipe` |
| Battlefield 6 | `battlefield-6` | | | `assist` `headshot` `kill` `multi_kill` |
| Counter-Strike 2 | `cs2` | `map` `mode` | `InMatch` | `death` `headshot` `kill` `match_win` `multi_kill` `one_tap` `round_win` |
| Deadlock | `deadlock` | | | `assist` `kill` `multi_kill` |
| Dota 2 | `dota-2` | | | `assist` `death` `kill` `match_win` `multi_kill` |
| KovaaK's | `kovaaks` | `scenario` | `Run` | `highscore` |
| League of Legends | `league-of-legends` | `mode` | `InMatch` | `assist` `death` `kill` `match_win` `multi_kill` |
| Overwatch | `overwatch` | | | `assist` `kill` `multi_kill` |
| THE FINALS | `the-finals` | | | `assist` `kill` `multi_kill` `revive` |
| VALORANT | `valorant` | `map` `mode` | | `assist` `clutch` `death` `first_blood` `flawless` `kill` `knife_kill` `match_win` `multi_kill` `spike_defuse` `spike_plant` `team_ace` `thrifty` |

A session's values are the game's own words: `clip.session("map")` is `de_dust2` in Counter-Strike 2 and `Ascent` in VALORANT. A headshot counts as a kill, so `moments_of("kill")` finds it too.

## Facts

A fact is a type both sides know. Name its package under `[dependencies]` in your `Cargo.toml`, `kit-runs.workspace = true` in this repository, and ask with the id of the game:

| Fact | Package | What is in it | How you read it |
|---|---|---|---|
| `Run` | `kit-runs` | `series: String`, `scenario: String`, `score: f64`; higher is better | `clip.fact_from::<Run>("kovaaks")` |
| `InMatch` | `kit-matches` | `of`, the match with its result and numbers; `cut`, how it stood when the clip was cut; `kills` | `clip.fact_from::<InMatch>("cs2")` |

Read the score from `Run`, not from the title: the title is rounded, and the user can rename the clip. Two scores compare only when their `series` are equal; `scenario` is the name the user reads. A clip that shows several runs carries the one it shows the longest part of.

A clip without the fact is normal: it was cut outside a match, or while the game's add-on was off.

In an add-on that brings a game of its own, new code is in at once after a reload; the rules of the game, what the recorder looks for, only when the recorder starts anew.
