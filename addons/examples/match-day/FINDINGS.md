# Match day, a first author's notes

I built ten pages with invented data and a panel beside the player. Four worked with the first choice of building blocks, six needed a detour, none had to be abandoned. The ten tests pass with `backspin test match-day`. I checked the pictures at 1100 and 380 points in both themes and also at 760 for the dashboard. The renderer and `TestApp` were the only hosts used. A named gesture verifies the handler, not hit testing on a running desktop.

| Feature | Result | What I could see and exercise |
| --- | --- | --- |
| Matches | built as meant | Hover reveals Play, Ctrl adds two picks, Enter opens both teams, Play takes the chosen match to the replay. Initials stand in for portraits. |
| Team gold | built with a detour | The plot owns its samples, pointer bands and arrow keys. Both values and the requested minute agree. The hover handler needed a separate test call. |
| Heat map | built as meant | The camera projects the map and cells together. Wheel zoom and drag move the view. Each cell has a hint. The shot does not show the hint. |
| Cup draw | built with a detour | A team's hover condition repeats all its rectangles. Clicking pins the team and opens the result. The pinned route is visible in the shot, the pointer route alone is not. |
| Round replay | built with a detour | Ten moving players are tiny round-ended sections of their trails. The render shows play, pause, dragging, hidden trails and resume. |
| Players | built with a detour | One shared row layout plus a separate header and a measured gutter align a virtual list of 5,000. Sort and selection work. Scrolling the actual viewport cannot be driven in this test. |
| Clip calendar | built with a detour | Seven explicit column shares keep the weekdays together. The test visits an empty day, walks by week and by day, then opens three clips. |
| Sound score | built as meant | The grid, note bodies and right handles are drawing areas. The test moves, snaps, stretches and deletes a note. |
| Audio routing | built with a detour | A transient curve follows the drag. I test the destination circle myself. Moving a box, linking ports, picking a cable and Delete are covered. |
| Dashboard | built as meant | Three, two and one column, a different selection in the player panel, folding and dragging before another card. The grid retains a folded card's row height. |

## Pictures

Paths below are relative to `addons/target/shots/` in this checkout. `match-day/` contains the final dark pictures. `match-day-evidence/light/` holds the corresponding light pictures, kept separately because both commands write the same names. `match-day-evidence/initial/` and `match-day-evidence/initial-two/` hold earlier failures. These are local build outputs. Each test hands over its own views. Run `backspin shot match-day --light` and `backspin shot match-day` separately to reproduce the final ones.

## Findings, most costly first

### 1. The generated example could not join the workspace

- Wanted `backspin new match-day page` from the examples folder, then `backspin test match-day` from its parent.
- Got `error: multiple workspace roots found in the same workspace`, listing the example and the add-ons folder. The message located both roots precisely. The generated file contained a second `[workspace]`, a release profile and an absolute machine-specific dependency path. The README's five-minute path does not mention this case.
- I removed the nested workspace and profile and used `backspin = { path = "../../../crates/backspin" }`. Cargo then added this package to the outer lock on the first run. The brief only permits changes inside the example, so the generated lock entry is outside the commit.
- Wish for the same `backspin new match-day page` to detect the enclosing workspace's member glob, inherit it and emit a relative path. The README could show one in-repo example invocation.

### 2. A circle following a clock left its own drawing

- Wanted `area.circle([0., 0.], 8.).shift(time.along(xs), time.along(ys))`. The curve, the circle and the points were all in one 540 by 300 drawing.
- The trail scaled and the shift stayed in screen points. At 380 two players were below the map, over and past the time control. At 1100 the two teams were far from the ends of their trails. See [narrow](../../target/shots/match-day-evidence/initial/radar-narrow.png) and [wide](../../target/shots/match-day-evidence/initial/running.png). A general shift in points makes sense for a view. The missing distinction is how to move in a drawing's units.
- I draw the same path twice and use `.trim(time.over(0., 0.998), time.over(0.002, 1.)).round_ends()` with a thick edge for a moving dot. Compare [fixed](../../target/shots/match-day/radar-narrow.png), [running](../../target/shots/match-day/running.png), [paused](../../target/shots/match-day/paused.png) and [resumed](../../target/shots/match-day/resumed.png).
- Wish for `area.shift_in_units(x, y)`, or `area.follow(&route, time.over(0., 1.))` using the same distance as trim. This also helps moving labels and handles. Explain the two spaces in design.md under Drawings.

### 3. Seven columns did not mean a week

- Wanted `grid(7, (weekdays, days)).gap(5.)`.
- At 1100 the calendar had five columns. Saturday and Sunday landed on the next line. At 380 it had two, and the last week and the clip list fell outside the picture. The labels and the keyboard arithmetic still said seven. See [wide](../../target/shots/match-day-evidence/initial/calendar.png) and [narrow](../../target/shots/match-day-evidence/initial/calendar-narrow.png).
- I added `.columns((0..7).map(|_| Column::Share(1.0)))`. The [same narrow month](../../target/shots/match-day/calendar-narrow.png) now has all thirty days and its clips.
- Wish for `grid(7, days)` to hold seven columns, with adaptive counts requested by `.cells_from(160.)`. If adaptation is intentional, show `grid(7, days).fixed_columns()` in the reference.

### 4. A test can deliver the wrong type for the right gesture

- Wanted `plot.on(PointerOver, Self::inspect)` with `fn inspect(&self, hand: HandAt)`. After fixing the type I wanted `page.by_hand("minute12", PointerOver)`.
- The first error was good, `this is not a handler for a value of type bool`. The Hands section says a handler gets a HandAt when it wants one. It omits this exception. I changed to one boolean entry handler per sample. The test then found the area and returned normally, but `assert!(p.sees("Tide   24k"))` failed. In `test/seen.rs` I found that `by_hand_at` sends `Value::Hand(at)` for that reaction too. This is a test finding. I could not establish the running host's behaviour from a shot.
- I kept the typed handler and used `p.hovers("Minute 12").outside(|app| app.addon(|a| a.hover_gold(6, true)))` to exercise entry separately. Click, Left and Right use the regular test gestures. See [gold](../../target/shots/match-day/gold-narrow.png).
- Wish for `page.hovers("minute12")` to deliver the matching enter and leave booleans. Document the payload of each gesture in design.md and one hover test in cookbook.md.

### 5. Named hover cannot place a pointer inside a plot or area

- Wanted `page.hovers("Harbour Tide 2").shot("cup-hover")` and `page.by_hand_at("Gold plot", Click, at(0.74))` with `pointer("timeline").steps(13)`.
- The ordinary match card reveals Play correctly. The [cup hover](../../target/shots/match-day/cup-hover.png) shows no lit path. The [first chart](../../target/shots/match-day-evidence/initial/gold.png) says to jump to minute 18 while the pointer's tip stays on minute 0. The cell hint also cannot be seen in [harbour](../../target/shots/match-day/harbour.png). The pictures do not prove whether desktop hover works. I checked `test/seen.rs` for coordinate support and found no way to set a live pointer reading there.
- I kept the bracket's hover rules and pinned the clicked team so its [whole route](../../target/shots/match-day/cup.png) can be checked. For gold I moved the cursor to shared state and drew thirteen hit bands. The click, both keys and cell entry now use the same sample.
- Wish for `page.hovers_at("cup", [0.52, 0.46]).shot("route")` and `page.key(Key::RIGHT)` to drive the built-in pointer and focus behaviour. Mention which states are simulated in the README's preview section and reference.md.

### 6. The documented radius did not compile

- Wanted `.corners(8.0)`, straight from design.md and reference.md.
- Got E0277, `the trait bound backspin::prelude::Corners: From<{float}> is not satisfied`. Twelve diagnostics in the first build included eleven copies of this problem. The compiler points to the right method, but offers no working numeric form.
- I chose `Corners::Control`, `Corners::Card` or `Corners::Round`. On the heat map, Round turned a grid into [discs](../../target/shots/match-day-evidence/initial/harbour.png), so I chose [Control](../../target/shots/match-day/heat.png).
- Wish for the advertised `.corners(8.0)` to compile in an external example, with the docs' snippets built against the same prelude.

### 7. A chart cannot hand over the selected sample

- Wanted `kit::chart("Gold").names(minutes).line("Tide", tide).line("Kiln", kiln).on_pick(Self::jump)`.
- The ready-made chart does the steps, tip, keys and legend very well. Its public builder has no pick method. Adding Click after `.into_view()` measures the entire result including the axis and legend. Only the inner plot knows the exact step.
- I made a new plot with `drawing(...).spread_out()` and a separately aligned axis. That also let me show both numbers in the test. See [gold](../../target/shots/match-day/gold.png).
- Wish for a general `pointer("plot").steps(n).on_pick(Self::jump)` and, for this component, `chart.on_pick(Self::jump)`. The chart's builder methods and events belong in reference.md alongside the chart constructor.

### 8. Long lists and shared columns do not meet

- Wanted `list(5000, 40., row_at).head(header).columns(widths)`.
- The reference gives shared columns to a grid or a table. A list builds only the visible children. My first header and rows used exactly the same widths, yet the sortable controls added padding and the body's scroll gutter moved the last three columns. See [before](../../target/shots/match-day-evidence/initial/players.png).
- I put a sticky line above the virtual body, used one row function, zeroed the inner interactive padding and left eight points for the measured gutter. Compare [wide](../../target/shots/match-day/players.png) and [narrow](../../target/shots/match-day/players-narrow.png). This last measurement could drift with the host's scrollbar. The test changes order both ways and keeps a player picked.
- Wish for `list(5000, 40., row_at).head(header)` to allocate both with the same width, and `page.scroll_to_row("list", 4999)` to check the pinned header, final row and selection. A short example belongs in views.md under Long lists.

### 9. A dragged port needs both the moving end and the destination

- Wanted `output.drags(id).drags_as(cable).on(Drag, Self::stretch)` with `input.takes_items("Connect", Self::join)`.
- The drag image follows the hand as one object. I could not find a way to leave one end on the source, preview the other end in the same drawing and still ask which area is under it. The docs describe carrying and free dragging separately. I did not assume they could both own the same drag.
- I used `.on(Drag, ...)` on the source and a dashed curve to `hand.at`, then checked the distance to the input in drawing units at `Phase::End`. The curve's own `.found_within(9.)` made selecting and deleting it easy. See [in flight](../../target/shots/match-day/wiring.png) and [connected](../../target/shots/match-day/routing.png).
- Wish for `hand.over_area()` on free drags, returning a key in the same drawing. A worked example of the origin and units for a nested area in design.md would help more than a node-specific component.

### 10. Highlighting one team's route repeats geometry

- Wanted `line.when(over("Tide"), |v| v.edge(3., BLUE))` on a connector and each matching result.
- `within("Tide", Hover)` finds an ancestor. Separate rectangles in different rounds are siblings. Grouping by round and grouping by team need different trees.
- I combined `pointer("cup").x().between(...)` and the corresponding y ranges. The same coordinates occur in both these conditions and the actual drawing. Click holds the team while the result is open. See [cup](../../target/shots/match-day/cup-narrow.png).
- Wish for `area.group("Tide")` and `.when(any_in("Tide", Hover), ...)` scoped to the current view. The same operation would link legends to series.

### 11. Scrubbing an existing clock

- Wanted `scrubber.on(Drag, time.set(hand.part[0]))` or `range("Time", &time, 0.0..=1.0)`.
- `Clock::set` takes a literal at view construction. A hand arrives later. The reference shows no binding from a gesture's position to a running clock. A scrubber with its own number would also have to follow the clock during playback.
- I alternate two names for the clock and pass the new fraction through `.starts_at(position).runs(playing)`. Every seek gets a fresh start, including a return to the last target after more playback. The clock drives the trails and thumb locally. The [return shot](../../target/shots/match-day/revisited.png) is byte-for-byte identical to the earlier paused view with trails off in each theme. See [scrubbed](../../target/shots/match-day/radar.png) and [without trails](../../target/shots/match-day/no-trails.png).
- Wish for `.on(Drag, time.seek_from_x())`, or a general `time.bind_position(&position)`. Explain re-declaration of a running clock in reference.md.

### 12. Folding a grid card leaves its full background

- Wanted `card(...).when(folded, |v| v.max_height(60.))`.
- Its contents and caret changed correctly, but its surface still reached the foot of the taller neighbour. See [the folded card](../../target/shots/match-day/dashboard-medium.png). Trying `.stands(Align::Start)` reduced the width and kept the height in [the second attempt](../../target/shots/match-day-evidence/initial-two/dashboard-medium.png). Another layout surprise was E0599, `no method named align found for struct Style`, for `.when(wide(760.), |v| v.across().align(Align::Start))`.
- I kept the dashboard's columns even, removed the content on fold, and accepted the remaining space. In the calendar, setting `.stands(Align::Start)` on the detail itself worked. See the [wide](../../target/shots/match-day/dashboard.png) and [player](../../target/shots/match-day/dashboard-panel.png) layouts.
- Wish for `.stands_y(Align::Start)` on one cell, or for a grid to honour `.max_height(60.)` while the row still reserves its tallest child's height. Add an example distinguishing group and cell alignment in design.md.

### 13. Small pictures and light output

- Wanted `icon(item).size(16.).pad(5.)` for a 16-point item with space around it. The [first six icons](../../target/shots/match-day-evidence/initial/matches.png) were barely legible because padding consumed their own size. I used `.size(26.).pad(4.)` for the [final slots](../../target/shots/match-day/matches-narrow.png). Document whether the size includes padding, or expose `icon(item).ink_size(16.).pad(5.)`.
- Wanted `backspin shot match-day --light` to leave the dark pictures alongside them. Both commands produced the same names. I copied the light files before running dark. Wish for `backspin shot match-day --themes dark,light` to add a theme suffix, or an example of separate output directories in README.md.
- Wanted `cmd /c backspin.cmd ...` using the supplied Git Bash invocation. I got a command prompt or a missing batch file, even though the directory and file existed. An absolute path and `MSYS_NO_PATHCONV=1` inside the guarded shell worked. This issue concerns the launch environment. A Git Bash example beside the PowerShell one would help.

## When I had to open SDK source

The first reading was before the updated reference. These are lookup notes, including gaps the update closed. The kit examples themselves were the advertised starting points.

| What I looked up outside the component examples | Where I expected it | Status on this checkout |
| --- | --- | --- |
| Test gestures, focus, advancing time, drag and named areas in `test/seen.rs` and `test/shown.rs` | cookbook.md, Tests and reference.md | The new Shown section lists these. The difference between direct dispatch and moving the actual pointer is still unclear. |
| Whether shot records dimensions and live values in `test/shown.rs` | README.md, tool and preview | The new README covers this. Sizes, ordinary hover and time worked in my pictures. Pointer placement in drawings remains open. |
| Clock control and numeric interpolation in `view/live.rs` | reference.md, Clock and Read | Now listed. Seek binding and clock identity remain open. |
| Path handles, curves, hints and nesting in `view/area.rs` | reference.md, Area and Path | Now listed. The units of transforms still need an example. |
| Drag payload in `action.rs`, key names and gesture types in `view/hands.rs` | design.md, Hands and reference.md | Carried and HandAt are now described. A list of keys and the bool exception would still help. |
| Public names, fixed columns, sticky headers, virtual rows and test controls in `lib.rs`, `view/style.rs`, `view/widgets.rs` and `test/shown.rs` | views.md, Long lists and reference.md | Roomed and Shown now cover most names. There is no example combining sticky columns with a virtual list. |
| After the update, looked again in `test/seen.rs` for a way to place a live pointer, then for the value sent by `by_hand_at` | reference.md, Shown and cookbook.md, Tests | Findings 4 and 5 give the reproduction and proposed test calls. |

## Three joys

1. `.when(within(hero, Hover | FocusWithin), Painted::shown)` and `.on(Click.ctrl(), ...)` gave me the match list's two hardest interactions without coordinating separate buttons.
2. `path(...).curve(...).found_within(9.)` made an editable wire with a generous hit target while leaving the line thin.
3. `.drags(title).takes_order("Move here", ...)` and `page.drag(..., Spot::Before, ...)` made the dashboard's move and its test read almost alike.

## Three things that took the most time

1. Getting a generated project into the enclosing workspace and through the Windows launcher.
2. Working out which parts of pointer state a test actually exercises and replacing the plot's pointer-only cursor.
3. Finding visual errors that passed every text assertion, especially the radar transform, calendar column count and list/header gutter.
