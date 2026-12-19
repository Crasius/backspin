# League of Legends Live Client Data fixtures

Written from the sources `docs/games.md` (League of Legends, Payload sources) cites, not captured from a
real League match. No real response of the API has been checked against them.

- `riot_sample_events.json` is Riot's sample event list, the file Riot's developer docs link
  (`liveclientdata_events.json`), as published: every event Riot documents once, each with
  `EventID` 0 and `EventTime` 0.0. Only its shape is a source; its ids and times are Riot's
  placeholders.
- `activeplayername.json` is the answer Riot's docs show for `/liveclientdata/activeplayername`:
  the whole Riot ID, `"Riot Tuxedo#TXC1"`.
- Made up here in the documented shape, not checked against the game: every id, time and order
  in `match.json`, the values in `gamestats.json` (its field names are Riot's), the extra fields
  and event names in `unknown_fields.json`, and the `FirstBlood` event's `Recipient`.
- `GameEnd` with `Result` `Win` or `Lose` is in no Riot sample; it comes from the third-party
  description `docs/games.md` cites [docs, third party].
- Players: the player is `Riot Tuxedo` (Riot ID `Riot Tuxedo#TXC1`), teammate `Player 1`,
  opponents `Riot Gene` and `Player 2`. Events name players by game name, the Riot ID without
  its tag, as Riot's sample does.

| File | Holds |
|---|---|
| `riot_sample_events.json` | Riot's sample: every documented event name and field |
| `activeplayername.json` | The player's Riot ID |
| `gamestats.json` | The match clock at 141 s, with the documented fields |
| `match.json` | One match in order: start, the player's kill (id 2), first blood, an assist (4), a death (5), a turret, two kills (7, 8) and the game's double kill (9), a dragon, the won end (11) |
| `unknown_fields.json` | Fields and event names a newer game version may send: an unknown event, extra fields on known ones, a top-level field next to `Events` |
| `malformed_types.json` | `EventID` as a string: not a valid event list |

Tests build snapshots from `match.json` by taking its first events and choosing the game time
(`tests/lol_tracker.rs`, `upto`).
