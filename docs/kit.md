# The kit: how it is extended

Add-ons describe their views with the functions of `crates/backspin/src/view`. This page is for whoever looks after those: where something new goes, and what tells you when a part is missing. How the kit is used is in `docs/addons/views.md` and `docs/addons/design.md`.

```
add-on          crates/backspin           functions, `kit::` components
   |  a tree of plain data
contract        crates/backspin-contract  what a view can say: Node, Kind, Look, Cond, Gesture
   |
core            crates/bsp-view           how large, where, in which state, whom a hand is for
   |  trait Stage
painters        crates/ui-view            the app's windows (egui)
                crates/bsp-draw           pictures without a window
                crates/bsp-view/tests/painter   the smallest there can be
```

Only `ui-view` knows egui. `repo-lint` refuses a UI crate in the core, the contract and the SDK, so the framework under the app can be exchanged without a word of an add-on changing.

## Where something new goes

Take the first line that fits. Most wishes end at the first.

| You want to add | It goes into | The rest follows |
|---|---|---|
| A building block: a gauge, a badge, a calendar | One file in `crates/backspin/src/view/kit` with the function and its words, and a specimen of it in the example add-on `gallery` | `backspin preview`, reference, the documentation's pictures, and the tests that a screen reader can name it and the keyboard can use it |
| A word for a look: a blur, a second shadow | `Paint` or `Room` in the contract's `view/style.rs`, a method in the SDK's `style.rs`, its meaning in the core's `paint/` | Every state, `within`, easing and areas of a drawing have it at once. A painter is touched only for pixels it cannot make yet |
| A state | `State` in the contract's `view/when.rs`, a line in `states!`, its answer in the core's `alive.rs` | The compiler names the last two |
| A gesture | `Gesture` in the contract's `view/hands.rs`, a word in the SDK's `hands.rs`, how it is told apart in the core's `hands/gestures.rs` | Both painters, as they only bring the pointer and the keys |
| A value that lives in the app | `LiveValue` in the contract's `view/live.rs`, a function in the SDK's `live.rs`, its run in the contract's `view/lives.rs`, which the app and an add-on's tests share | Looks, words and conditions follow it |
| A kind of node the others cannot be made of | `Kind` in the contract, a function in the SDK's `widgets.rs`, one module in the core's `kind/` | Until its size, its drawing and what a still picture shows of it are answered, the core does not compile |
| A control only the framework has: a text field, a menu above everything | As a kind, plus `Stage::own` in the painters | |

Two questions before the second half of the table: can a building block of the kit do it? And is it a word that helps in many places, or a wish of one add-on?

## A building block of the kit

```
crates/backspin/src/view/kit/ring.rs
    /// How far something is, from 0 to 1, as a ring around its number: `ring("Uploaded", 0.72)`.
    pub fn ring(name: impl Into<String>, part: f32) -> View { .. }

addons/examples/gallery/src/kit.rs
    specimen!(ring, "Ring"),

    fn ring(&self) -> View {
        kit::ring("Uploaded", 0.72)
    }
```

- The name comes first when nothing in it can be read aloud.
- What the user changes is `&impl Bind<T>`, so a `State`, a `Saved` and a plain value all fit.
- It is a function as long as whoever uses it can say everything it shows. Only what remembers something by itself, has handlers of its own or tells more than one thing is a `#[component]`: `docs/addons/design.md`, Reuse. `chart` is one, as it works out which step was clicked before it tells. The function in front of it keeps the call as short as the others: `kit::chart("Kills").line(..).on_pick(..)`.
- Everything the pointer shows is a `when`. A handler is for what the add-on has to know.
- A specimen is the shortest code that makes its picture, with words somebody could have written. Its states (hover, pressed, focus, not usable) are drawn by themselves; what a hand opens or drags is a line in `POSED` of the gallery's tests.

## The catalogue

`addons/examples/gallery` has one specimen for every building block, not only for the kit: a function whose body is the code the documentation shows. `backspin preview gallery` shows them all, and

```
python scripts/catalog.py <folder> --released <tag> [--sheet <folder>]
```

draws each in both themes and every state, puts the code beside it and writes `catalog.json`, which the documentation is built from. Run it again after a change of the SDK. `--check` alone names what the SDK has and no specimen shows.

## What a change must not break

- **An older add-on.** A field of the contract is new with a default, and nothing that is there changes its meaning, so an app runs the add-ons of every generation from `OLDEST` to `CONTRACT`. What takes something away raises both. A test compares the contract with `contract.txt` and prints what changed; when it is meant, `BACKSPIN_WRITE_CONTRACT=1` writes it.
- **An older app.** A package names the contract its code was built with, and an app that is older says "It needs a newer Backspin" in place of starting it. A new kind raises `CONTRACT`; a new state or gesture reads as `Newer` and holds never.
- **What ships.** Without a new word a view looks as it did, to the pixel.
- **The frame.** The core works out a view in every frame it is drawn in. `cargo test -p ui-view --release measure -- --ignored --nocapture` says what one costs.
- **The hand.** What the pointer or the keyboard changes never moves anything. The types of the SDK see to that: a `when(Hover, ..)` has no word for a size.

## A new painter

A painter answers the trait `Stage`: letters, surfaces, groups, scrolling, the hand, the keys, and the app's own controls. Sizes, places, states, motion and whose click it is come from the core.

1. Start from `crates/bsp-view/tests/painter/mod.rs`, which answers everything in the plainest way.
2. Write `bsp_view_walks::walks!(MyScreen);` in its tests. That is one test for each walk of a hand through a real add-on: clicks told apart, drags, the wheel, the keys and Tab, popups, what nobody sees.
3. Drag and drop: hold a `bsp_view::Carried` while the hand has something and give it to the core (`Stage::carried`). When the view is drawn, ask `View::lands(..)` and show the mark and the words of the answer; then draw what is in the hand, `View::in_hand()` or the node itself, under the pointer. `scrolls_at(..)` says how fast a room goes on near its edge. Who takes what, before or after, the neighbours that make room and the keyboard are the core's.
4. Take `bsp_draw::mesh` for surfaces: gradients, uneven edges, corners and shadows as triangles, which any framework can draw.
5. Compare with pictures of the app's painter for the kit (`BSP_SHOTS=<folder> cargo test -p ui-view kit`).

The longest part is words with several looks in one line; the rest is a few hundred lines.

## When one of the tests speaks

| It says | Do |
|---|---|
| ``` the gallery shows no `x` ``` | Add its specimen to `addons/examples/gallery/src/kit.rs` |
| `has no words for a screen reader` | Give what can be clicked a name: `pressable("..", face)`, `.named("..")`, `.hint("..")` |
| `answers a hand and no key` | Use a control with a face, or add a `Key` |
| `the contract changed` | Is it meant? Then write it anew, and say in the commit why it is safe |
| `a type of the reference changed` | `BACKSPIN_WRITE_REFERENCE=1 cargo test -p backspin --test reference` |
| `put these into crates/backspin/tests/docs` | A block on a page is not compiled yet |
