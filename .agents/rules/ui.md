---
paths:
  - "crates/ui-*/**"
  - "crates/bsp-app/**"
---

# UI: egui, theme, player and editor, UX acceptance

The app is egui, but it must feel like a fluid modern media app, not like a "native Rust" tool. The library opens instantly, a clip plays the moment it is clicked, and trimming needs no more than a few keys. The core flows are in `docs/product.md`; social features are out of scope.

## Design order
1. Direction: the harness design skills (direction, build, review, in that order). Do not skip them for small changes.
2. Build with the theme and the shared widgets. Keep the existing design system; extend it, replace it only when the maintainer asks.
3. Look at the result (Acceptance below).

## Theme and widgets
- Colours, sizes, spacing, motion and fonts come from `ui-theme`'s theme. Features never use raw colours, sizes or font names. A missing token goes into the theme first.
- Both palettes (light and dark) get every new colour. Text contrast is at least 4.5:1 on its fill. Dark is the default.
- Fonts: Inter (variable, OFL, weights 400 to 700) embedded with a derived tabular-figures face in front of every family, since the design sets tabular figures everywhere (`crates/ui-theme/assets/fonts/build.py`), plus egui's monochrome emoji faces. No system fonts, so layout and tests are the same on every machine.
- Icons are the app's own set: solid glyphs on a 24 by 24 grid, one SVG per icon under `assets/ui-icons/` drawn by `assets/ui-icons/build.py`, embedded and rasterised once per size and scale (`ui_theme::theme::icons`, with the action map). A new icon is drawn in the same style and added to the script and the table. No icon font, no emoji and no Unicode symbol ("×", "+", arrows) as an icon; key caps draw the arrow keys as icons (`ui_widgets::controls::key_face`).
- Direction: the theme's tokens (`ui-theme`) are the spec: near-black neutral surfaces (#121214 and its steps), light text, one blue accent (#4f8cff) for switches, sliders and the focus ring of fields, a light inverse fill (#f1f1f3) for primary buttons and the chosen segment, ready green, red only for errors and destructive actions. The clips' own pictures carry the colour. Event ticks on the filmstrip are the event kinds' coloured shapes, as on the library's pictures (`ui_widgets::markers`); the Moments list is plain text.
- Reuse `ui-widgets` before you write a new one. A pattern used twice becomes a widget.
- New code uses the shared blocks: every page head is `ui_widgets::layout::panel::page_head` or `page_head_in` with `head_title`, and its icon buttons `dropdown::HeadButton` or `Button::head`; control heights follow the ladder (head `HEAD_CONTROL` 34, row `ROW_CONTROL` 32, bar `BAR_CONTROL` 36); a settings row's control takes its kind's width (`PANEL_DROPDOWN_WIDTH`, `ROW_STEPPER_WIDTH`, `field::row_text_field`); every dialog is `ui_widgets::layout::dialog` (title, text, foot); a destructive confirmation is `Button::danger` without an icon; a clip's favourite is `buttons::favourite`; a word that acts beside a line is `buttons::inline_action`; a line under a card's rows is `panel::message`. A board that draws another size changes the token, not the call site.
- Motion respects the system's reduced-motion setting and never forces continuous repaints (rule `crates`, RS-PERF-03).

## Player and editor
- The player decodes on its own thread and shows each picture from a second one when it is due; the audio output is the clock. The UI thread never decodes.
- Scrubbing shows the nearest keyframe at once and the exact frame when the pointer rests.
- Keys (the map is `ui_editor::logic::keys`): Space and a click on the picture play and pause; J and L go to the previous and next moment; Left and Right the previous and next clip, Shift with them seconds (5 in the Viewer, 1 in Trim); "," and "." one frame; Up, Down and M the listening volume, "<" and ">" the speed; F the favourite; T the input overlay; X the Export list; in the Viewer E opens Trim, F2 the Name field, and Delete removes the clip after a confirmation that names it; in Trim I and O set in and out and Enter saves the kept part as a new clip; "Trim this clip" cuts the clip's own file after a confirmation. "?" opens the keys sheet in full screen (Escape, "?" or its close button close it); in full screen E, I and O go to Trim and stay in full screen, I and O also set their point; Escape steps back: the delete question, the sheet, a popup or preview, a drag, Trim to the Viewer, full screen, then the Viewer to the library, as its Close and a click on its scrim do. Every key shows in the tooltip of its button.
- Trimming is exact to the frame and lossless: the export starts at the keyframe before the in point with an edit list that hides the frames before it, and ends after the out frame. A re-encoding export (the smaller share preset) says so before it runs.
- In Trim each audio track (game, microphone) has a keep switch for both saves; the listening volume and mute per track live in the viewer.

## Messages and states
- No dead ends. Every hint, error and empty state carries the direct action: Retry, "Open folder" with the exact path, or the setup step that fixes it (choose a GPU, allow microphone access, enable GSI for CS2).
- Loading shows the final layout (skeletons) so nothing jumps when data arrives.
- No word a user reads stands in the code: it is a message in the crate's `locales/en.json`, `de.json` and `es.json`, said with `t!` or `text!` (`docs/localization.md`). A layout holds the German and Spanish words too, which run longer.
- The same rule holds for reports to the maintainer: give the exact path.

## Settings pages
- A value that follows a default shows the default's value and no label. Only a value of its own is marked: a dot, one line, Reset. Why: a label on every following row made a game's page a shouting copy of the default page.
- A state of a tile or a row goes into the line it already has ("Running now, own settings"), never into a new badge.
- One saving model: a change saves at once. A change that costs the user something that does not come back (the replay buffer of the running game) waits for Apply in the one bar at the page's foot, with Undo, and its row says what it does. The look of a layer beside the clip has no Done and no Cancel either: every change applies at once and is saved when the pointer comes up; Escape goes one step back and never discards.
- A row's inline action carries the row's label in its accessible name ("Reset Frame rate"), so two rows never offer the same name.

## Acceptance
- What must hold for every screen: both palettes, the smallest window and a large one (text elides, nothing clips or overlaps), keyboard reach with a visible focus, zoom other than 100 %, no repaints at idle and while playing only the video and the playhead.
- Behaviour: a kittest walkthrough that asserts the new state. A green build is not proof.
- Look: whenever a claim is visual (alignment, size, spacing, a new screen), look at your own render before you report: offscreen PNGs of kittest harnesses (`ui_theme::test_support::shots`, `BSP_SHOTS=<folder>`) or real-window PNGs of a shot start (`scripts/capture-window.ps1`, never on the user's data), next to the current screens (`docs/media/`) or the design the maintainer accepted for a new one. Shots stay in `tmp/`. The maintainer judges the shipped build; tell them what changed and where to find it.

## Lessons from earlier egui apps
Every rule below comes from a problem met in an earlier egui app. The bracket names the check.

Layout:
- UL-01: A multi-line block in a row is centred by its own measured height; never `ui.vertical` inside a centred horizontal row. [kittest: top inset equals bottom inset]
- UL-02: Never draw into already-allocated space with `Ui::scope_builder` or `Ui::put` (egui 0.37 moves the cursor back); use a `within` helper. [clippy `disallowed-methods`]
- UL-03: Popups, menus and overlays size from this frame's content, never from their `Area`'s last-frame size or egui's 600 pt default, and their labels never wrap per glyph. [kittest: menu width equals its widest item plus padding]
- UL-04: Content that appears in a known place (a new marker card, a posted rename) is laid out in a discardable pass and painted in its final place from its first frame; height hand-offs ease, never jump. [kittest: rect of the next row stable in every frame]
- UL-05: Rows lay out trailing parts (duration, badges, buttons) first and elide the leading text into the rest; a notice places its buttons first and wraps its text beside them. [clip audit]
- UL-06: Scrolling pages reserve a stable scroll-bar gutter, so nothing shifts when the bar appears; the library's 72 px date rail takes the gutter's place there. [kittest: content rect equal with and without overflow]
- UL-07: Every skeleton comes from the same metrics as the content it stands for, including reserved lines for text that arrives later (description, event list). [kittest: first row's rect equal before and after load]
- UL-08: Controls that may be inactive stay visible and disabled (carousel arrows, Export while nothing is selected, a busy button keeps its icon slot). [kittest: control present in every load state]
- UL-09: Grids fill the width with a whole number of cards; no card is cut at the right edge at rest. [kittest at three widths]
- UL-10: An overlay (the Viewer over the library) keeps the room of everything docked behind it; the page behind never reflows while it opens, stands or closes, and under the Viewer it stays drawn but takes no pointer and no key. [kittest: page rects equal in every frame of the motion]
- UL-11: The player frame takes the clip's own aspect ("contain"); no letterbox bars in any layout; the frame's place comes from the viewport, never from the media. [kittest: frame aspect equals clip aspect]
- UL-12: Breakpoints change the layout in one step; there is no in-between layout, and every column keeps a usable minimum (clamped splitters). [kittest sweep of widths at 10 pt steps]
- UL-13: Never centre content in "all remaining height" (`with_layout(.., Center)` in a tall region); a notice or state is as tall as its content. [kittest: notice height bounded]
- UL-14: Toasts and transient bubbles are drawn in a free rect the caller passes; they never cover the timeline, the transport or the title row. [kittest: toast rect disjoint from transport rects]
- UL-15: Tooltips of tall or wide targets (splitters, the timeline) open at the pointer; tooltip text never wraps per character near the window edge. [kittest]
- UL-16: Icons are centred on their slot by their grid (each drawing sits centred on its 24 by 24 box) and drawn on the physical pixel grid; text in pills centres optically on its capitals. [unit test per icon: drawn inside its box]
- UL-17: What stands under a page's head starts directly under it; no fixed band between them.
- UL-18: The top row is the Windows caption: each page's 56 px head is the title bar, its free space drags the window, its widgets are holes in the drag area, and the app's own caption buttons stand at its right end (`ui_base::platform::title_bar`: `WM_NCHITTEST` from the rects published last frame, native frame kept, Snap Layouts on maximize). [unit tests of the pure hit test]
- UL-19: Clip cards have one shape (16:9 in the library) and keep their geometry on hover; only the thumbnail zooms, the hover preview plays inside the frame, or the hover overlay grows over the wall without moving the card's rect. [kittest: card rect equal hovered and not]
- UL-20: Auto-hiding chrome never moves a control: it only fades. In windowed views it returns only after a dwell at its edge; in the full-screen player any pointer move over the stage brings it back.
- UL-21: When the maintainer asks to move a whole panel (side, position), build a persisted option with an in-place toggle and keep the old default; a small placement fix of one control is a plain change.
- UL-22: The library's head is the window's caption and keeps `ui_library::HEAD_DRAG_ROOM` (220 px, our own number) free to drag the window at every window width; a new way to narrow the wall goes into the filter popover as a field, never into the head row as another control, and the recorder's state is cut or left out before it takes that room. [kittest: bsp-app `head_room_tests`, the widest drag stretch at the minimum width and at 1280 px]

Speed:
- US-01: Prefetch on rest only: the pointer must have moved onto the item and rested (about 80 ms for links, longer for heavy work); a pointer passing over rows starts nothing. [kittest: fly-over sends no request]
- US-02: The hovered card's clip opens ahead of the click; the neighbours of the open clip (next and previous in the library order) load once the stage shows it, not before. Both are released when the user moves away.
- US-03: The first frame of a view is complete: wait up to a small stated budget (such as 150 ms) for the parts that make it whole (first thumbnails, first timeline strip) so they land together; what comes later fades in, never flashes. [kittest: no frame shows the clip without its first frame]
- US-04: The app opens on the last run's library state from disk; a fresh scan never moves what is on screen and new clips join without shifting the rows above the viewport. [kittest: scroll anchor stable while clips are added]
- US-05: A texture cache never evicts what the last frame drew, never swaps a shown thumbnail for its placeholder while a better size loads, and loads in drawing order with a few just-off-screen extras only while nothing on screen waits.
- US-06: A slow side job (counting, peaks, detector labels) never gates visible content; it streams partial results and every wait on it has a stated bound.
- US-07: CPU-heavy derived data (timeline strips, waveform peaks) is split across a bounded pool, first visible part first.
- US-08: The editor's audio output runs on a realtime callback with an adaptive ring that grows after an underrun, so parallel builds on the same machine never make it drop out. [underrun numbers in the change]
- US-09: Cache and view keys name the item's own content (clip id plus file size and mtime, track index, in/out), never a container that changes for other reasons; a change elsewhere reloads nothing on screen. [unit test of the key]

Memory:
- UM-01: Every cache states revisit frequency, miss cost, byte budget and eviction in one policy table, and the frame stats overlay shows its bytes.
- UM-02: Leaving a view (a clip closed in the editor, the window minimized) releases what loads again: decoded frames, GL objects, off-screen thumbnails; minimized, the app trims to what the last frame drew. [memory walkthrough: heap back to its baseline]
- UM-03: Nothing stored in egui temp data holds a strong `Context`; use `Weak`. [memory walkthrough after closing the app's context]
- UM-04: Decoded pixels move into the texture; no `ColorImage` or frame buffer is kept after upload.

States and wording:
- UW-01: Error toasts take a non-empty `WaysOut` (Retry, Open folder with the path, Copy path, the setup step); the same error replaces the one shown. [compile-time]
- UW-02: Only the user's own actions toast; background events (a failed thumbnail, a recorder reconnect) go to an activity log in Settings; at most two toasts stand at once.
- UW-03: Transport errors, HTML bodies, escaped entities and internal codes are mapped to plain sentences that name the real reason (missing file, locked file, unsupported codec) before they reach the screen.
- UW-04: An absent item is a state, not an error ("This clip has no microphone track"), drawn greyed with no failure wording.
- UW-05: A read that started before the user's own write never undoes it (write epoch, reads stamped at their start). [unit test: rename then stale refresh keeps the new name]
- UW-06: Retry uses the current input, never the copy taken before the failure. Only a delete's Retry keeps the clip as the user saw it when they said yes: another file in its place is not what they gave up.
- UW-07: Navigating away or opening an incoming clip while the editor has unsaved in/out points asks first or keeps them; nothing typed or set is lost silently.
- UW-08: A clip that cannot play (file missing, codec unsupported, still being written) is greyed with the reason in its tooltip and its direct action.

Interaction:
- UI-01: Single-key shortcuts (Space, J, L, I, O, Delete) fire only with no modifier held (`consume_plain`) and only while no text field (including custom editors that register a `TextEditState`) has focus. [kittest: typing "j" in rename changes nothing]
- UI-02: Space presses a focused button; with nothing focused it plays and pauses.
- UI-03: Hover prefetch never counts as a choice; only click or Enter picks.
- UI-04: A field created by a click is drawn and focused from the next frame, so its first keystroke lands.
- UI-05: Hover effects that change geometry or reveal detail (timeline thumbnail strip, enlarged scrub handle) need proximity and a dwell; a pointer flying over changes nothing.
- UI-06: Disabled controls still take their own clicks; nested links (game name, event marker) are registered after their row and never trigger the row.
- UI-07: Draggable things (in/out handles, the playhead, splitters) show the plain pointer at rest and a resize or grab cursor only on hover or drag; Escape cancels a drag before it closes anything.
- UI-08: A wheel notch scrolls the Windows lines-per-notch distance (100 pt at the default 3) with an eased glide; Ctrl+wheel over the timeline zooms the timeline, elsewhere the app.
- UI-09: Each history entry keeps its own scroll offset, restored until the content shows it; a newly opened item starts at the top; back and forward move no keyboard focus. [kittest]
- UI-10: App-wide gestures (middle-click autoscroll, sideways scroll, back/forward swipe) skip controls that act on them and consume the delta they use.
- UI-11: Neither the app nor the recorder ever takes the foreground on its own: windows open with `with_active(false)`, first show behind the foreground window, and nothing activates while a game is the foreground process; a window saved maximized is maximized after its first show without activation. [start script `stole_focus=False`, also with a maximized saved placement; ui-base `a_maximized_restore_never_activates_the_window`; AC rules]
- UI-12: Highlights the user must notice (the event a marker jumps to, a saved clip in the library) stay about 2.8 s with 0.7 s at full strength.
- UI-13: Every navigation closes the full player; a menu or dialog above it stays clickable at every window size.
- UI-14: An `Area` drawn over a scrolling page that takes the pointer (the wall's hover overlay) passes the wheel on to that page: egui's `ScrollArea` scrolls only while its own layer is the top one under the pointer. The pattern is `ui_library::ui::hover::overlay::wheel`; the overlay then closes or moves with its card (UL-19). [kittest: the wall's scroll offset changes with the overlay open]
- UI-15: A popup (a menu, a popover, a listening field) closes on the press outside it, not on the finished click, on a press on the window's frame and when the window loses the focus, and it asks `ui_theme::pointer::closes_popup` for all three; never `Response::clicked_elsewhere`, which waits for a click egui itself saw: the head's free part is the window's drag area and egui gets no pointer event there. A press on the control that toggles the popup does not close it, and the press still acts on what is under it. Modal dialogs over a scrim are not popups: they wait for an answer. [kittest: a press without its release, `press_caption` and `RawInput::focused = false` each close it]

Rendering and repaint:
- UR-01: Every cache that keeps galleys across frames drops them when egui rebuilds the font atlas (probe-galley check). [kittest: glyph test before and after an atlas rebuild]
- UR-02: Text that repeats every frame goes through a galley cache keyed by a hash of the borrowed text; no `String` is allocated per text per frame.
- UR-03: Looping animations (skeleton sweep, loading plate, recording indicator) are bounded in time, still under reduced motion and still while the window is unfocused. [repaint-cause assertion]
- UR-04: Repaints follow `Presence`: focused, the player and playhead at their rate; unfocused, playing video still runs but loops rest; minimized, no frame is requested and background work runs in `App::logic`. [`ctx.repaint_causes()` and `ctx.run_logic` walkthrough]
- UR-05: A background job stores its result before it wakes the UI, so the woken frame finds it.
- UR-06: Fonts include egui's `monochrome_emoji_fonts` and the game names' scripts; no replacement boxes in game or clip names.

Tests and process:
- UT-01: A walkthrough for a reported bug reproduces the reporter's path with pointer events, not a pushed action.
- UT-02: A clip audit walks every screen with long data (game names, 10,000 clips, a 20 min recording) at three widths, 1x and 2x, a minimum window above 100 % zoom: no cut text without ellipsis, no overlap, no control off-window, every ellipsis with a tooltip (no GPU).
- UT-03: A per-frame accessibility check fails any frame whose accesskit tree names a node with an empty text or an icon glyph.
- UT-04: Walkthroughs assert repaint causes by source file and the shape count of long lists, and wait for stable rects with a `settle` step before clicking a popup.
- UP-01: A closed reported bug is reopened only on a new report, never from a trace line alone.
- UP-02: A question about the current state is answered from the code; a build follows only for a problem actually shown.
- UP-03: Design direction: the theme's tokens and the designs the maintainer accepted, exactly; character from the clips' own imagery and the typography; never playful; the same caption buttons in every state.

## Maintainer preferences
The maintainer's standing UI preferences. They apply without being asked again.

Speed:
- Responsiveness beats features. The app must feel instant. Target 90 to 120 fps on high-refresh displays; every frame stays within that budget.
- Show what is on screen first and fill the rest in the background. Never make visible content wait on a slower side job, such as decoding thumbnails off screen.
- Prefetch on hover and focus into a short-TTL memory cache, so a click renders at once (the first frames of a hovered clip).
- Cache in two tiers: hot data in memory, cold data on disk (thumbnails, timeline strips, waveform peaks). Size each cache by its gain.
- Memory goes back after use. Growth over an hour of use is a bug.
- Virtualise long lists; build only the rows in view.
- A user action (favourite, rename, delete) updates the shown state at once. A pending write shows dimmed until it succeeds, and reverts with a notice if it fails.

Layout:
- Be generous with space: padding at every edge and clear gaps between rows and sections.
- Layouts fill the window. There is no fixed page width that leaves an empty band.
- Splitters and panels resize freely (up to about 95 % of the window); the handle stays reachable. The app remembers their sizes and visibility, the window size and position, and filter choices across restarts.
- No UI shifts. Buttons and toolbars do not hide and reappear while data loads. Skeletons have the final geometry.
- No clipping and no wrong wrapping. Elide with a tooltip that shows the full text.
- A background refresh never moves the scroll position or flickers what is open.
- Remove clutter. A note that tells the user nothing actionable goes away.

Interaction:
- As few mouse moves as possible for every action; everything within direct reach.
- Ctrl+mouse wheel zooms, as do Ctrl+Plus and Ctrl+Minus; Ctrl+0 resets. The zoom level persists.
- Mouse buttons 4 and 5 go back and forward, like Alt+Left and Alt+Right.
- Popups and menus open where the pointer is, at their final position, inside the window.
- Clickable things look clickable: hover and pressed states and a pointer cursor. Hover text explains icon-only buttons. Shortcuts show in menus and tooltips.
- Background work never steals keyboard focus, and the app never steals focus from a running game.
- Context menus offer "Copy path" and "Show in folder" for clips.

States and wording:
- Every message carries its action or a direct path. Raw internal diagnostics never reach the user.
- A partial failure (one thumbnail, one clip) never blanks the whole view.
- Use real names: the game's name, never an executable or an id.
- Clean vector icons from the app's own set. Red only for errors and destructive actions.

Process:
- Ship early and often to `dist/`. Say plainly whether the shipped build holds every merged change.
- A reported problem counts as fixed only when its symptom is gone in the real app.
- For a new UI feature with open design questions, show 3 to 5 variants as an artifact first, and build the one the maintainer picks in full. Bug-level UX fixes go straight in.
- Proactive UX ideas are welcome. Put them in the report.
