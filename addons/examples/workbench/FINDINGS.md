# Workbench Findings

## Summary by feature

1. **Chat about clips** (`src/chat.rs`) — **built with a detour**
2. **Colour wheel** (`src/wheel.rs`) — **built with a detour**
3. **Welcome card for the first start** (`src/welcome.rs`) — **built as meant**
4. **Two pictures compared** (`src/compare.rs`) — **built as meant**
5. **Command palette** (`src/palette.rs`) — **built with a detour**
6. **Tree of folders** (`src/folders.rs`) — **built as meant**
7. **Export board (export queue + columns)** (`src/board.rs`) — **built with a detour**
8. **Trim plan over several tracks** (`src/trim.rs`) — **built with a detour**
9. **Controller drawn from shapes** (`src/controller.rs`) — **built with a detour**
10. **Montage builder** (`src/montage.rs`) — **built as meant**

Totals: **4 built as meant**, **6 built with a detour**, **0 not possible**.

---

## Findings (worst first)

### 1. `finder(...)` renders a completely blank body in `backspin shot` even while `TestApp` says its children are visible

- **What I wanted to write:**
  ```rust
  card(
      finder(&self.palette_query, body)
          .placeholder("Type a command...")
          .focused()
          .on_submit(Self::palette_submit)
          .on(Key::DOWN, Self::palette_next)
          .on(Key::UP, Self::palette_prev),
  )
  ```
- **What happened:** Every test assertion passed (`page.sees("RECORDING")`, `page.sees("No commands found")`), but opening `palette.png`, `palette-filtered.png`, and `palette-empty.png` revealed a huge empty dark box below the search input — none of `finder`'s children (`small`, `pressable`, `empty`) were drawn at all. `reference.md` and `widgets.rs` only say "`finder(value, lines)`: A field that follows a value, over what it finds: `lines`, best first", without saying whether `finder` only accepts `item(...)` children or clips non-item children.
- **What I did instead:** Replaced `finder(&self.palette_query, body)` with `column((field(&self.palette_query).icon(Icon::MAGNIFYING_GLASS).on(Key::DOWN, ..).on(Key::UP, ..), divider(), column(body)))`. All groups, highlighted matched letters, keycaps, active row, and empty state rendered cleanly (`addons/target/shots/workbench/palette.png`, `palette-filtered.png`, `palette-empty.png`).
- **What I would change:** Fix `Kind::Finder` in the renderer so any child `View` draws cleanly inside it (or enforce/document its child constraint), and add a short example of `finder` to `views.md` or `design.md`.

### 2. No way to photograph a card mid-drag in tests (`Shown` has no in-flight drag state)

- **What I wanted to write:**
  ```rust
  page.holding_drag("Overtime Clutch 1v4", Spot::Before, "Desert Mirage Ace")
      .shot("board-dragging");
  ```
- **What happened:** `design.md` shows a picture of two cards on their way into the next column (`pictures/drag.webp`) and says `page.drag("Ahri", Spot::Before, "Jinx")` tests drops, but `Shown` only performs the completed drop (`drag(...)`). Reading `crates/backspin/src/test/shown.rs` and `crates/backspin/src/test/seen.rs` confirmed `Eyes` / `Shot` only record `hovered`, `focused`, `size`, and `lives` — there is no mid-drag state, so `Dragged`, `DropOver`, `drags_as`, and displaced neighbours cannot be photographed or asserted mid-flight in `backspin shot`.
- **What I did instead:** Verified multi-select drag-and-drop and `Alt+arrows` behaviour via state assertions in `board::tests` and photographed the multi-selected state (`addons/target/shots/workbench/board-picked.png`).
- **What I would change:** Add `Shown::dragging(item: &str, spot: Spot, target: &str) -> &mut Self` (stored on `Shot`) so tests can both assert `DropOver`/`DropRefused` and capture `.shot("..")` with `drags_as` in flight.

### 3. No 2D app-side value or reactive `Color` for a zero-roundtrip colour sample

- **What I wanted to write:**
  ```rust
  let hue = value("hue", 217.0, 0.0..=360.0);
  let sv = point_value("sv", [0.76, 0.04], [0.0..=1.0, 0.0..=1.0]);
  column(()).size(56.0).fill(Color::hsv(&hue, sv.x(), sv.y()))
  ```
- **What happened:** `live.rs` only has `flag`, 1D `value`, `clock`, and `pointer`. `point(..)` has no standalone app-side value (`Reading`s for `x` and `y` only exist inside `point(..).face(|x, y| ..)`), and `Color` / `Fill` cannot follow a `Reading` or `Amount`. A separate sample swatch outside `point(..)` must wait for an add-on roundtrip. Also, `Turn` has no angular/circular mode (`Turn::Circle`) for dragging around a hue ring.
- **What I did instead:** Embedded a live sample bar inside `point(..).face(|sx, sy| ..)` made of three stacked layers (pure hue, white with `.opacity(sx.over(1.0, 0.0))`, black with `.opacity(sy.over(0.0, 1.0))`) so saturation and lightness follow instantly in the app, while hue uses `Turn::Drag(240.0)` and updates the RGB fill on change.
- **What I would change:** Add `value2(name, [x, y], [rx, ry])` (usable across colour pickers, XY pads, stick previews, and crop boxes) and `Turn::Circle` for ring/dial `range` controls. (A reactive `Color::hsv(..)` is mostly specific to colour pickers.)

### 4. `backspin new` inside `addons/examples/` emits `[workspace]` and breaks `cargo test -p <name>` in `addons/`

- **What I wanted to write:**
  ```sh
  cd addons/examples && ..\backspin.cmd new workbench page
  cd .. && cargo test -p workbench
  ```
- **What happened:** `backspin new` wrote `[workspace]` and an absolute `path = "D:/.../crates/backspin"` into `addons/examples/workbench/Cargo.toml`. Because `addons/Cargo.toml` has `members = ["*/src/..", "examples/*/src/.."]`, running `cargo test -p workbench` in `addons/` immediately failed with:
  `error: multiple workspace roots found in the same workspace: ...\addons\examples\workbench and ...\addons`.
  Also, `backspin.cmd new --help` built the whole tool first and then rejected `--help` as an add-on name (`error: '--help' is no name: small letters and digits, with '-' between words`).
- **What I did instead:** Removed `[workspace]` and `[profile.release]` from `addons/examples/workbench/Cargo.toml` and changed `backspin` to `backspin = { workspace = true }`.
- **What I would change:** Have `backspin new` detect an enclosing `Cargo.toml` workspace (and omit `[workspace]` / use `backspin = { workspace = true }`), and handle `--help` before name validation.

### 5. `Shown::types("...")` silently sends `Value::Text` to the first `range`/`slider`/`toggle` instead of the first text field

- **What I wanted to write:**
  ```rust
  page.types("#EF4444");
  assert!(page.sees("#EF4444"));
  ```
- **What happened:** `page.types("#EF4444")` did nothing and the assertion failed with no hint. In `crates/backspin/src/test/shown.rs`, `types` calls `self.change(On::Change, Value::Text(..))`, which dispatches to the **first node answering `On::Change`** — on `wheel`, that was `range("Hue ring", ..)` rather than `field(&self.wheel_hex)`!
- **What I did instead:** Added `.named("Hex colour")` on the field and called `page.does("Hex colour", On::Change, Value::Text("#EF4444".into()))`.
- **What I would change:** Make `Shown::types` look specifically for `Kind::Field` / `Kind::Finder` (and add `Shown::types_in(name: &str, text: &str)`).

### 6. `row((fixed_sidebar, horizontal_scroll))` stacks vertically on narrow 380px (`trim-narrow.png` drawing fault)

- **What I wanted to write:**
  ```rust
  card(row((track_names.width(96.0), scroll(wide_timeline).scrolls(Scrolls { way: Axis::Across, .. }).grow())))
  ```
- **What happened:** At 1100px (`addons/target/shots/workbench/trim.png`), the track labels sit cleanly to the left of the scrollable timeline. At 380px (`addons/target/shots/workbench/trim-narrow.png`), the `row` placed `track_names` *above* `scrollable_lanes` instead of keeping them side-by-side and scrolling the right pane horizontally — breaking the row-to-track alignment between the `Video`/`Game audio`/`Voice` labels and their coloured lanes!
- **What I did instead:** Kept `min_width(180.0).grow()` on the horizontal scroll and documented the narrow layout fault with `addons/target/shots/workbench/trim-narrow.png`.
- **What I would change:** Ensure a `scroll` with horizontal scrolling inside a `row` reports its constrained width (or `min_width`), not its inner content width (`720.0`), so the parent `row` does not wrap or collapse its sibling.

### 7. `.corners(6.0)` fails to compile despite `design.md` and `reference.md` showing `.corners(8.0)`

- **What I wanted to write:**
  ```rust
  own.rect(btn.pos, btn.size).corners(6.0)
  ```
- **What happened:** Compiler error:
  `error[E0277]: the trait bound Corners: From<{float}> is not satisfied`.
  Both `design.md` (`.corners(8.0)`) and `reference.md` (`.corners(8.0), .corners(Corners::Card)`) show a bare float literal! The compiler message did not suggest `Corners::Points([6.0; 4])`.
- **What I did instead:** Wrote `.corners(Corners::Points([6.0; 4]))` (learned from `kit/keycaps.rs`).
- **What I would change:** Implement `From<f32> for Corners` (mapping `r` to `Corners::Points([r; 4])`) so `.corners(8.0)` works as documented everywhere.

### 8. `Roomed` / `Style` has no `.align(..)` (unlike `View`), breaking responsive `column -> row` alignment

- **What I wanted to write:**
  ```rust
  column(cols)
      .gap(Space::Medium)
      .when(wide(760.0), |own| own.across().align(Align::Start))
  ```
- **What happened:** `error[E0599]: no method named 'align' found for struct 'Style' in the current scope`. Putting `.align(Align::Start)` outside `.when(wide(..), ..)` made the stacked narrow columns shrink to uneven widths instead of filling the 380px viewport (seen in the first `board-narrow.png` where `Done` was narrower than `Queued` and `Exporting`).
- **What I did instead:** Removed `.align(Align::Start)` from the container and used `.stands(Align::Start)` on individual wide children where needed.
- **What I would change:** Move `.align(Align)` onto `Roomed` so responsive `.when(wide(..), |own| own.across().align(Align::Start))` works naturally.

### 9. `page.hovers("Y")` does not highlight an `Area` inside a `Drawing` in `backspin shot`, and key events don't bubble from `Area` to `Drawing`

- **What I wanted to write:**
  ```rust
  page.hovers("Y").shot("controller");
  page.by_hand("X", Key::RIGHT);
  ```
- **What happened:** Two issues on `src/controller.rs`:
  1. `page.hovers("Y").shot("controller")` ran without error, but in `addons/target/shots/workbench/controller.png`, button `Y` is rendered in its unhovered state — `Shot.hovered` appears not to trigger `Hover` on `Shape::Part` (`Area`) inside a `Drawing`.
  2. Putting `.on(Key::RIGHT, Self::ctrl_walk.with(1))` on the parent `drawing` panicked with `nothing called 'X' answers Key("ArrowRight")` in `TestApp` (`seen.rs`), because `meets` checks the targeted `Area` alone without walking up to its enclosing `drawing`.
- **What I did instead:** Attached the arrow-key handlers directly to every button `Area` as well as the parent `drawing`, and added a `walk(Walk::Both, ..)` row of `pickable` chips below the controller for reliable Tab + arrow accessibility.
- **What I would change:** Have `Shot.hovered` / `Shot.focused` match `Shape::Part` keys/names inside `Drawing`, and have `TestApp::by_hand` bubble unhandled `Key` gestures from an `Area` to its enclosing `drawing` / ancestors as the real app does.

### 10. `stack`'s `.at(x, y)` semantics are easy to misread for overlays and timelines

- **What I wanted to write:**
  ```rust
  small(name).at(clip_start_share, 0.5)
  column(()).size(22.0).at(x.over(0.0, 1.0), y.over(0.0, 1.0)).shift(-11.0, -11.0)
  ```
- **What happened:** `.at(x, y)` places the child at `x * (parent_w - child_w)` (CSS `background-position` style: `0.0` = left-aligned, `0.5` = centered, `1.0` = right-aligned), NOT `x * parent_w`! Because `design.md` only says `.at(1.0, 0.0) is the top right` and `reference.md` says `0 at the start, 1 at the end, .at(0.5, 0.5) in the middle`, I added `.shift(-half, -half)` on stick thumbs and reticles (pushing them off-center to top-left in the first `controller.png` and cutting off the reticle in `wheel.png`), and clip labels in `trim.png` drifted away from their clip start times proportionally to their text width!
- **What I did instead:** Removed `.shift(-half, -half)` on stick thumbs and the colour reticle, and rendered clip block labels directly inside `Drawing::text` in `trim.rs`.
- **What I would change:** Clarify `.at(x, y)` in `design.md` and `reference.md` (explicitly noting that `.at(0.5, 0.5)` already centers the child and `.at(x, y)` interpolates inside `parent - child`), and consider a `.pin(x, y)` (or `Anchor`) when pinning a child's origin/center to an exact coordinate share on a timeline.

### 11. `Scrolls` fields, `Axis`, `Face`, `Pads` fields, and `Piece` methods are missing from `reference.md` / `prelude`

- **What I wanted to write:**
  ```rust
  .scrolls(Scrolls::Across)
  .pad(Pads { top: 8.0, bottom: 2.0, left: 10.0, right: 10.0 })
  Shape::Word { face: Face::Sans, .. }
  ```
- **What happened:**
  - `Scrolls` is a struct `{ way: Axis, snaps, follows_end }`, not an enum — and `Axis` is not re-exported in `backspin::prelude`, forcing `backspin::contract::view::Axis::Across`.
  - `Pads` fields are `Dist` (also not in `prelude`), so `Pads { top: 8.0, .. }` failed with a suggestion pointing at the internal path `backspin::backspin_contract::view::Dist::Points(8.0)`.
  - `Face` variants are undocumented in `reference.md`.
  - `Piece`'s methods (`.on_click`, `.fill`, `.underlined`, `.struck`, `.icon`, `.decimals`, `.in_minutes`) are completely absent from `reference.md` and `design.md`.
- **What I did instead:** Used `Scrolls { way: backspin::contract::view::Axis::Across, ..Scrolls::default() }`, `Pads { top: 8.0.into(), bottom: 2.0.into(), ..Pads::of(10.0, 0.0) }`, `Face::default()`, and read `crates/backspin/src/view/rich.rs` for `Piece`.
- **What I would change:** Add `Scrolls::across()`, `Scrolls::down()`, `Scrolls::both()`, `Pads::all`/`Pads::edges(top, right, bottom, left)`, re-export `Axis` in `prelude`, and auto-generate `reference.md` tables for `Piece`, `Ranging`, `Pointing`, `Key`, `Fill`, `Turn`, `Scrolls`, `Face`, and `Pads`.

### 12. Minor kit & test ergonomics: `kit::swatches` lacks `.on_change`, `Shown` lacks `.points(..)` and `.less_motion()`

- **What I wanted to write:**
  ```rust
  kit::swatches(&self.wheel_preset, presets).on_change(Self::wheel_pick_preset)
  page.points("Left stick", [0.65, -0.45]);
  page.less_motion().shot("welcome-calm");
  ```
- **What happened:**
  - `kit::swatches` returns `View` (not `View<usize>`), so clicking a swatch updates the bound `State<usize>` without allowing a side-effect handler to sync `wheel_hue`/`wheel_sv`/`wheel_hex`.
  - `Shown` has `.turns(name, f64)` for `range(..)`, but no `.points(name, [f64; 2])` for `point(..)` (had to write `page.does("Left stick", On::Change, Value::Point([0.65, -0.45]))` and import `On, Value` from `backspin::contract::view`).
  - `Shown` has no `.less_motion()` or `.light()` method to test `.when(LessMotion, ..)` or `.when(Light, ..)` in unit tests.
- **What I did instead:** Built the colour presets directly with `walk(Walk::Across, ..)` + `pickable` (copied from `kit/swatches.rs`), used `page.does(.., On::Change, Value::Point(..))` for `point` controls, and verified light mode via `backspin shot --light workbench`.
- **What I would change:** Return `View<usize>` from `kit::swatches` and `kit::tiles`, add `Shown::points(name, [x, y])`, and add `Shown::less_motion(bool)`.

---

## Lookups in `crates/backspin/src/` (rule 3 log)

Every file outside `docs/addons/` and `crates/backspin/src/view/kit/` that I had to read, what I was looking for, and which doc page should have answered it:

1. `crates/backspin/src/view/rich.rs` — Looked for `Piece` methods (`.on_click`, `.fill`, `.in_minutes`) needed for clickable chat mentions and highlighted command-palette matches. **Should be in:** `reference.md` (and `views.md`).
2. `crates/backspin/src/view/faces.rs` — Looked for `Pointing` / `Ranging` methods and the closure signature of `point(..).face(|x, y| ..)`. **Should be in:** `reference.md` and `design.md` ("Your own controls").
3. `crates/backspin/src/view/hands.rs` — Looked for `Key` constant names (`Key::UP`, `Key::DOWN`, `Key::ENTER`, `Key::F2`). **Should be in:** `reference.md` ("What a hand did" / new `Key` table).
4. `crates/backspin/src/test/shown.rs` & `crates/backspin/src/test/seen.rs` — Looked for whether `Shown` can photograph a card mid-drag, move a `point(..)`, or enable `LessMotion`, and why `page.types(..)` failed on `wheel`. **Should be in:** `reference.md` (`Shown` table) and `cookbook.md` (Tests).
5. `crates/backspin/src/view/live.rs` — Looked for whether a 2D live `value` exists for `point(..)` and what `Read` / `Pointer` support. **Should be in:** `design.md` ("Values in the app").
6. `crates/backspin/src/view/widgets.rs` — Looked for `finder` and `item` behaviour and parameters. **Should be in:** `reference.md` and `views.md`.
7. `crates/backspin/src/view/area.rs`, `style.rs`, `when.rs`, `lib.rs` — Looked for `Area` methods, `Style` vs `Paints` traits, `LessMotion`, and what `backspin::prelude::*` exports. **Should be in:** `reference.md`.

---

## Three things that were a joy

1. **Zero-effort light & dark themes:** Writing semantic colours (`Color::Surface`, `Color::GROUND`, `Color::Line`, `Color::CONTROL`, `Tone::*`) once produced crisp, high-contrast results in both dark and light modes on the very first render of `backspin shot --light` with zero theme branching.
2. **Composable primitives (`kit::*`, `Piece::on_click` / `Piece::fill`, `drags` + `takes_order` + `takes_items`, `qr`):** Complex features like the folder tree, montage builder with QR code, comparison wipe, and multi-column export board came together in ~150–250 clean lines each with real drag-and-drop, multi-select, inline rename, and responsive breakpoints.
3. **Fast feedback loop with `TestApp` + `backspin shot`:** Once `backspin-tool` was compiled, `cargo test -p workbench` ran all 10 interactive user-hand tests in <2 seconds, and `backspin shot` immediately exposed real visual issues (`finder` blank body, `.at(..)` + `.shift(..)` stick offsets, wheel overlap, narrow layout wrapping) that unit tests alone would never have caught.

## Three things that cost most time

1. **First-time `backspin-tool` build (~5 minutes) + `backspin new` workspace conflict:** Running `backspin.cmd new --help` triggered a full `--profile ship` build only to reject `--help` as an invalid add-on name, and `backspin new` inside `addons/examples/` emitted `[workspace]` that immediately broke `cargo test -p workbench` from `addons/`.
2. **Missing type/method docs in `reference.md` (`Piece`, `Pointing`, `Scrolls`, `Axis`, `Face`, `Corners`, `Key`):** Several core building blocks referenced by `design.md` had no API table in `reference.md`, requiring either compiler trial-and-error or inspecting `crates/backspin/src/`.
3. **Diagnosing `finder(...)` rendering blank and `stack`'s `.at(x, y)` positioning:** `finder` passed every `TestApp` assertion while rendering completely blank in PNGs, and `.at(x, y)`'s `parent - child` interpolation caused subtle misalignment across the controller sticks, colour reticle, and trim clip labels until caught in the rendered PNGs.
