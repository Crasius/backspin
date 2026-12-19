# Aim Lab replay file fixtures

Made from one real replay file (`%USERPROFILE%\AppData\LocalLow\
Statespace\aimlab_tb\Users\<id>\Replay`, app version v1.39.0.2) by a script
that loads the JSON, replaces what names the player and writes it back with two spaces of indent.
The real files end their lines with CRLF and their last line with none; these are stored with LF
like every text file here (`.gitattributes`), and the tests read them both ways.

- Kept as the game wrote them: every top-level key in its order, the task (`taskId`, `taskName`),
  `modeId`, `score`, `startedAt`, `endedAt`, `duration`, `playDuration`, the app and analytics
  versions, `playCosmetics` (the game's defaults), `weaponName` and `weaponType` (the task's).
- Made up or emptied: `steamId` (zeros), `deviceId`, `studyId`, `weaponId`, `weaponSkin`, every
  number of `performanceData`, and `userSettings` and `userSkills`, which are cut down to a few
  made-up values. No sensitivity, DPI, crosshair, key binding or skill rating of the player's.
- The play id in the tests' file name is made up.

| File | Holds |
|---|---|
| `run.json` | A whole run of `VT MiniTS VALORANT` in mode 42 with 123 points, 60.004 s long |
| `run_cut.json` | The same file cut off before `playDuration`, as a file the game is still writing |
