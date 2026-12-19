# CS2 GSI payload fixtures

Written by hand from the documented format, not captured from a real CS2 session.

- Shape: Valve Developer Community, "Counter-Strike: Global Offensive Game State Integration"
  (the components `provider`, `map`, `round`, `player_id`, `player_state`, the `previously` and
  `added` delta blocks and the `auth` block), with field names and values as in the community
  type definitions that page links (`csgo-gsi-types`, `index.d.ts`): map phases `warmup`, `live`,
  `intermission`, `gameover`; round phases `freezetime`, `live`, `over`; teams `CT` and `T`.
- Weapons (`live_weapons_ready.json`, `live_one_tap.json`): the component `player_weapons`, which
  Valve's page names without its fields; the shape is the community type definitions'
  (`csgo-gsi` 0.3, `src/update/player.rs`): `player.weapons.weapon_N` with `name`, `paintkit`,
  `type` (none for the Zeus), `state`, `ammo_clip`, `ammo_clip_max`, `ammo_reserve`. Synthetic:
  no real CS2 payload with weapons has been seen here; the delta of `weapons` in `previously` is
  made up in the same shape.
- Accounts: the player is `76561198000000001`, a teammate `76561198000000002`, a bot
  `76561197960265730`, a player of a match the player only watches `76561198000000099`. Bot ids
  in real payloads are not checked; the tracker only compares them with the provider's id.
- Token: `0123456789abcdef0123456789abcdef`.

| File | Holds |
|---|---|
| `menu.json` | The player in the main menu: no `map` block |
| `warmup_kill.json` | A headshot kill during warm-up |
| `live_freezetime.json` | A live round in freeze time, no kills yet |
| `live_kill.json` | The player's first kill of the round |
| `live_double_kill_headshot.json` | The second kill, a headshot |
| `live_four_kills.json` | Two more kills in one payload, one of them a headshot |
| `live_death.json` | The player dies with two kills |
| `spectating_teammate.json` | The dead player watches a teammate with three kills |
| `spectating_bot.json` | The dead player watches a bot with five kills |
| `round_over_ct_win.json` | The round ends with a CT win while the player (CT) watches |
| `round_over_t_win.json` | The round ends with a T win; the player is CT and alive |
| `gameover_ct_win.json` | The match ends 13 to 9 for CT with the player's last kill |
| `observer_other_match.json` | The player watches another match (GOTV) at a round end |
| `unknown_fields.json` | Blocks and values a newer version may send: unknown phases, `SPECTATOR`, weapons |
| `malformed_types.json` | `round_kills` as a string: not a valid payload |
| `live_weapons_ready.json` | A live round with the `player_weapons` component: a Desert Eagle in hand (7 of 7), a knife, a Zeus and a flashbang holstered |
| `live_one_tap.json` | The next payload: one bullet fired (6 of 7) and a headshot kill, a one-tap |

Once the integration has been checked in a real session (`docs/games.md`, Counter-Strike 2), captured
payloads replace or join these, each with a line here saying so.
