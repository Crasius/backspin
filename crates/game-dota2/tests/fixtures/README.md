# Dota 2 GSI payload fixtures

Written by hand from the sources `docs/games.md` (Dota 2, Events) cites, not captured from a
real Dota 2 session. Valve publishes no schema for Dota 2's Game State Integration.

- Shape: the payload in the tests of tomasfarias/dota-gsi (a hero demo: `provider` with
  `appid` 570, `map` with `matchid` `"0"`, `game_state` `DOTA_GAMERULES_STATE_GAME_IN_PROGRESS`,
  `win_team` `"none"`, `player` with `steamid`, `activity` `"playing"`, `kills`, `deaths`,
  `assists`, `kill_list` and `team_name` `"radiant"`), with field names and values as in the
  node types of antonpup/Dota2GSI (`Nodes/Map.cs`, `Nodes/Provider.cs`,
  `Nodes/PlayerProvider/PlayerDetails.cs`): `win_team` `none`, `radiant` or `dire`; the
  spectator layout `player.team2.player0` ... `player.team3.player9`.
- Made up here, not checked against the game: the match ids, the numbers, the dashboard
  payload without `map` (`menu.json`; the tracker only needs `map` to be absent between
  matches), the `POST_GAME` state with `win_team` set, and the spectator payload's top level
  without the player's numbers.
- Accounts: the player is `76561198000000001`, players of a match the player only watches
  `76561198000000098` and `76561198000000099`.
- Token: `0123456789abcdef0123456789abcdef`, the same as the CS2 fixtures'.

| File | Holds |
|---|---|
| `menu.json` | The player on the dashboard: no `map` block |
| `playing_start.json` | The player on Radiant early in match `7000000001`, no kills yet |
| `playing_kill.json` | The player's first kill |
| `playing_assist_death.json` | One assist and one death after the kill |
| `post_game_radiant_win.json` | The match ends with a Radiant win |
| `spectating.json` | The player watches another match that Radiant won: every player under `team2` and `team3` |
| `unknown_fields.json` | Blocks and values a newer version or a larger config may send: an unknown `game_state` and `win_team`, `hero`, `abilities`, `items`, `buildings`, `previously`, `added`, `matchid` as a number |
| `malformed_types.json` | `kills` as a string: not a valid payload |

Tests build further payloads from these by changing `player.kills`, `assists`, `deaths` and
`map.matchid` (`tests/dota2_tracker.rs`, `with`). Once the integration has been checked in a
real session (`docs/games.md`, Dota 2), captured payloads replace or join these, each with a line
here saying so.
