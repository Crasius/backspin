# KovaaK's stats file fixtures

Written by hand in the layout of real stats files (`<Steam library>\steamapps\common\
FPSAimTrainer\FPSAimTrainer\stats`, game versions 3.8 and 3.9): the kill
rows, the weapon row, the summary block with `Score:`, `Scenario:`, `Hash:`, `Game Version:` and
`Challenge Start:`, and the settings block, in that order. The real files end their lines with
CRLF; these are stored with LF like every text file here (`.gitattributes`), and the tests read
them both ways.

- Made up here: every number, the hash, the bot and weapon names, the settings and the
  version's commit. `clicking_run.csv` takes its score (541.600037) and its `Challenge Start`
  (22:30:14.469) from a real FlyTS highscore run, the numbers the reader was checked on.
- Not from real files: no sensitivity, DPI or crosshair of a player.

| File | Holds |
|---|---|
| `clicking_run.csv` | A whole run of `VT FlyTS Advanced S5` with three kill rows |
| `tracking_run_cut.csv` | A tracking run cut off after its `Score:` line, as a file the game is still writing |
