//! `backspin shot`: the views a test looks at, as pictures.
//!
//! A test says `app.page("week").shot("a full week")`; it already has the clips and the state that
//! make the view worth a look. This runs the tests with a folder for what they show, and draws
//! each off the screen ([`crate::stand`]): once as it is in the app, or once for every state and
//! width that is asked for.

mod film;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use backspin::test::{InHand, OnIt, Shot, carries, is_called, takes_there};
use backspin_contract::op::SheetKind;
use backspin_contract::place::{Content, Contribution, Place};
use backspin_contract::view::{Button, Gesture, Kind, LiveValue, Look, Node, On, Spot, State};
use backspin_contract::{area, decode};
use bsp_model::settings::Theme;
use bsp_view::{Drawn, Forced, Pos, applies, look};
use egui::mutex::RwLock;
use egui::{Context, Event, Modifiers, PointerButton, Pos2, Rect, Ui, Vec2, pos2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use egui_kittest::wgpu::{WgpuTestRenderer, create_render_state};
use egui_wgpu::{RenderState, Renderer, RendererOptions, WgpuSetup};
use ui_theme::theme;

use crate::project::Project;
use crate::stand::{Author, Guest, Stand, around};
use crate::{Result, build, say};

/// A page as it is in a window of common size, and what stands beside something else.
const PAGE: Vec2 = Vec2::new(1100.0, 720.0);
const PART: Vec2 = Vec2::new(380.0, 460.0);
/// What kittest leaves free around all it draws, both sides together.
const PANEL: Vec2 = Vec2::splat(16.0);
/// A tip opens a moment after the pointer came: so many frames of kittest are longer than that.
const TIP: usize = 4;

/// How the pictures are to be.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Wanted {
    pub is_light: bool,
    pub states: States,
    /// Empty for the one it has in the app.
    pub widths: Vec<u16>,
}

/// Which states there is a picture of.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) enum States {
    /// The view as it is.
    #[default]
    Rest,
    /// These, whether they change anything or not.
    These(Vec<State>),
    /// It as it is and in every state that changes something about it.
    All,
}

/// What stands behind `--states`: names as in `.when(..)`, or as in the name of a file, or `all`.
pub(crate) fn read_states(words: &str) -> Result<States> {
    if words.trim() == "all" {
        return Ok(States::All);
    }
    let named = |word: &str| {
        let word = word.trim();
        let is_it =
            |own: &State| state_name(*own) == word || format!("{own:?}").eq_ignore_ascii_case(word);
        // `focus` is the one with its ring: that is what a picture of the focus is asked for.
        let named = State::ALL.into_iter().find(|own| state_name(*own) == word);
        named.or_else(|| State::ALL.into_iter().find(is_it)).ok_or_else(|| {
            let all = State::ALL.map(state_name).join(", ");
            format!("there is no state `{word}`; there is {all}, or `all` for those that show")
        })
    };
    Ok(States::These(words.split(',').map(named).collect::<Result<_>>()?))
}

/// What stands behind `--widths`, in points.
pub(crate) fn read_widths(words: &str) -> Result<Vec<u16>> {
    let one = |word: &str| match word.trim().parse() {
        Ok(own @ 100..=4000) => Ok(own),
        _ => Err(format!("`{word}` is no width from 100 to 4000: `--widths 380,1100`")),
    };
    words.split(',').map(one).collect()
}

/// A state as it stands in a command and in the name of a file: `hover`, `game-runs`.
pub(crate) fn state_name(own: State) -> String {
    match own {
        State::FocusSeen => return "focus".to_owned(),
        State::Focus => return "focus-by-pointer".to_owned(),
        _ => {}
    }
    let mut name = String::new();
    for letter in format!("{own:?}").chars() {
        if letter.is_uppercase() && !name.is_empty() {
            name.push('-');
        }
        name.extend(letter.to_lowercase());
    }
    name
}

impl Wanted {
    /// The pictures of one view: what follows its name, its state and its size. The width stands
    /// first and has four digits, so a sorted folder has the states of one width beside each other.
    fn pictures(&self, usual: Vec2, node: &Node) -> Vec<(String, Option<State>, Vec2)> {
        let mut sizes: Vec<(String, Vec2)> = Vec::new();
        for own in &self.widths {
            sizes.push((format!("-{own:04}"), vec2(f32::from(*own), usual.y)));
        }
        if sizes.is_empty() {
            sizes.push((String::new(), usual));
        }
        let (rest, asked) = match &self.states {
            States::Rest => (true, Vec::new()),
            States::These(own) => (false, own.clone()),
            States::All => (true, applies(node)),
        };
        let mut states: Vec<(String, Option<State>)> = Vec::new();
        if rest {
            states.push((String::new(), None));
        }
        states.extend(asked.into_iter().map(|own| (format!("-{}", state_name(own)), Some(own))));
        let mut all = Vec::new();
        for (width, size) in &sizes {
            for (state, own) in &states {
                all.push((format!("{width}{state}"), *own, *size));
            }
        }
        all
    }
}

/// Draws what the tests of `projects` show. All run before the first is drawn, for what one has in a
/// region of another stands there.
pub(crate) fn shot(projects: &[Project], wanted: &Wanted) -> Result {
    let mut all: Vec<(Author, PathBuf, Vec<View>)> = Vec::new();
    for own in projects {
        if own.code.is_none() {
            continue;
        }
        let folder = own.target.join("shots").join(&own.package.id);
        // Yesterday's are no answer to today's tests.
        forget(&folder, wanted.is_light)?;
        build::test_with_shots(own, &folder)?;
        let views = handed_over(&folder)?;
        if views.is_empty() {
            return Err(format!(
                "{}: no test shows anything yet: app.page(\"..\").shot(\"a name\")",
                own.package.id
            ));
        }
        all.push((own.author(), folder, views));
    }
    let guests = guests(all.iter().map(|(author, _, views)| (author, &views[..])));
    let mut each = Vec::new();
    for (author, folder, views) in &all {
        each.extend(views.iter().map(|own| (author, folder.as_path(), own)));
    }
    let views = Mutex::new(each.into_iter());
    // One that cannot be drawn is told at the end; the others are drawn all the same.
    let draws = || -> Vec<String> {
        let mut faults = Vec::new();
        loop {
            let next = views.lock().unwrap_or_else(PoisonError::into_inner).next();
            let Some((author, folder, own)) = next else { return faults };
            faults.extend(pictures((author, own), wanted, (&guests, folder)).err());
        }
    };
    let faults: Vec<String> = std::thread::scope(|scope| {
        let all: Vec<_> = (0..AT_ONCE).map(|_| scope.spawn(draws)).collect();
        let broke = || vec!["a picture could not be drawn; it says above why".to_owned()];
        all.into_iter().flat_map(|own| own.join().unwrap_or_else(|_| broke())).collect()
    });
    if faults.is_empty() { Ok(()) } else { Err(faults.join("\n       ")) }
}

/// So many pictures are drawn at a time.
const AT_ONCE: usize = 4;

/// Draws the pictures there are to be of one view into `folder`.
fn pictures(
    (author, view): (&Author, &View),
    wanted: &Wanted,
    (guests, folder): (&[Guest], &Path),
) -> Result {
    let View { name, own, node, pose } = view;
    let mut lacks = Vec::new();
    nameless(node, &mut lacks);
    if !lacks.is_empty() {
        let lacks = lacks.join(" and ");
        return Err(format!("{name}: a screen reader has no name for {lacks}: `.named(\"..\")`"));
    }
    let light = if wanted.is_light { LIGHT } else { "" };
    let given = pose.size.map(|size| size + around(&own.place) + PANEL);
    let usual = given.unwrap_or_else(|| usual(&own.place, pose.sheet));
    let stand = |node: &Node, forced| {
        let mut stand = Stand::new(author, (own, node), forced);
        stand.stands_with(guests);
        stand.stands_over(pose.sheet);
        stand
    };
    if let Some(ms) = pose.film {
        let file = folder.join(format!("{name}{light}.png"));
        let window = window(stand(node, pose.forced()), usual, wanted.is_light, true);
        film::draw(window, (ms, pose.hand.as_ref()), node, &file)?;
        say(file.display());
        return Ok(());
    }
    let mut node = node.clone();
    stop_clocks(&mut node);
    for (what, state, size) in wanted.pictures(usual, &node) {
        let stand = stand(&node, pose.forced().and(Forced::all(state)));
        let file = folder.join(format!("{name}{what}{light}.png"));
        say(draw((stand, pose, &node), size, wanted.is_light, &file)?.display());
    }
    Ok(())
}

/// What the user types into or clicks and nobody can call by a name; the harness ends at one, without a word
/// on which.
fn nameless(node: &Node, all: &mut Vec<String>) {
    let is_field = match &node.kind {
        Kind::Field { placeholder: own, .. }
        | Kind::Finder { placeholder: own, .. }
        | Kind::Tokens { placeholder: own, .. }
        | Kind::Secret { placeholder: own, .. } => own.is_empty() && node.look.said().is_empty(),
        Kind::Number { .. } | Kind::Rate { .. } | Kind::Hour(_) => node.look.said().is_empty(),
        // Its label is the name of what stands in it.
        Kind::Setting { .. } => return,
        _ => false,
    };
    let hears_click = |own: &Look| own.hands.iter().any(|own| is_click(&own.what));
    let is_clicked = node.action(On::Click).is_some() || hears_click(&node.look);
    let at = &node.source;
    if is_field {
        all.push(format!("the field at {at}"));
    } else if is_clicked && look::name_of(node).is_empty() {
        all.push(format!("what is clicked at {at}"));
    }
    if let Kind::Drawing(own) = &node.kind {
        own.each_part(&mut |part| {
            let is_clicked =
                part.on.iter().any(|own| own.on == On::Click) || hears_click(&part.look);
            if is_clicked && part.look.said().is_empty() {
                all.push(format!("the area `{}` of the drawing at {at}", part.key));
            }
        });
    }
    node.children.iter().for_each(|own| nameless(own, all));
}

const fn is_click(what: &Gesture) -> bool {
    matches!(what, Gesture::Click(_) | Gesture::Single(_) | Gesture::Double(_))
}

/// The room a view has in a window of common size: all of it for a page, for a dialog and a stage with
/// what the app draws around them, and for an area of the app that others lie in, as they do in the
/// player.
fn usual(place: &Place, sheet: Option<SheetKind>) -> Vec2 {
    let is_whole = match place {
        Place::Page => true,
        Place::Sheet => sheet != Some(SheetKind::Popup),
        Place::Region(name) => area::named(name).is_some_and(|own| own.inside().next().is_some()),
        _ => false,
    };
    if is_whole { PAGE } else { PART }
}

/// What the name of a picture in light colors ends with, so both kinds lie beside each other.
const LIGHT: &str = "-light";

/// Removes the pictures of this kind, and those of nobody else.
fn forget(folder: &Path, is_light: bool) -> Result {
    let files = fs::read_dir(folder).into_iter().flatten().flatten().map(|file| file.path());
    for file in files.filter(|own| own.extension().is_some_and(|ending| ending == "png")) {
        let name = file.file_stem().unwrap_or_default().to_string_lossy();
        if name.ends_with(LIGHT) == is_light {
            fs::remove_file(&file).map_err(|error| format!("{}: {error}", file.display()))?;
        }
    }
    Ok(())
}

/// A view a test handed over.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct View {
    pub name: String,
    /// What it is in the add-on's `setup`.
    pub own: Contribution,
    pub node: Node,
    pub pose: Pose,
}

/// What stands in a region of whoever opens it: of each such thing an add-on has the first view its
/// tests show.
pub(crate) fn guests<'v>(all: impl Iterator<Item = (&'v Author, &'v [View])>) -> Vec<Guest> {
    let mut guests: Vec<Guest> = Vec::new();
    for (author, views) in all {
        for View { own, node, .. } in views {
            let is_it = |before: &Guest| before.author.id == author.id && before.own.id == own.id;
            if matches!(own.place, Place::Region(_)) && !guests.iter().any(is_it) {
                let mut node = node.clone();
                stop_clocks(&mut node);
                guests.push(Guest { author: author.clone(), own: own.clone(), node });
            }
        }
    }
    guests
}

/// What a test did to a view, beside what the add-on made of it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Pose {
    /// How the view stands over the app, when it is a sheet.
    pub sheet: Option<SheetKind>,
    /// The room it gave the view itself.
    pub size: Option<Vec2>,
    pub hovered: Option<OnIt>,
    pub focused: Option<String>,
    pub held: Option<InHand>,
    /// What the hand does in the picture itself.
    pub hand: Option<(String, Gesture)>,
    /// How long it lasts in milliseconds, for a film.
    pub film: Option<u32>,
    pub is_still: bool,
}

impl Pose {
    /// The pointer and the keyboard, where the test has them.
    pub fn forced(&self) -> Forced {
        let on = |state, name: Option<&String>| match name {
            Some(name) => Forced::all([state]).called(name, is_called),
            None => Forced::default(),
        };
        let still = self.is_still.then_some(State::LessMotion);
        let hovers = on(State::Hover, self.hovered.as_ref().map(|own| &own.name));
        hovers.and(on(State::FocusSeen, self.focused.as_ref())).and(Forced::all(still))
    }
}

/// A picture has no time of its own: a clock stands where the test left it.
fn stop_clocks(node: &mut Node) {
    for own in &mut node.look.lives {
        if let LiveValue::Clock { is_running, .. } = &mut own.value {
            *is_running = false;
        }
    }
}

/// The views the tests left in `folder`, by their names. Only a picture is for people, so the files
/// go; one that stays is overwritten by the next run.
pub(crate) fn handed_over(folder: &Path) -> Result<Vec<View>> {
    let files = fs::read_dir(folder).into_iter().flatten().flatten().map(|file| file.path());
    let mut files: Vec<_> =
        files.filter(|file| file.extension().is_some_and(|ending| ending == "view")).collect();
    files.sort();
    let mut views = Vec::new();
    for file in files {
        let wrong = |error: &dyn std::fmt::Display| format!("{}: {error}", file.display());
        let bytes = fs::read(&file).map_err(|error| wrong(&error))?;
        let shot = decode::<Shot>(&bytes).map_err(|error| wrong(&error))?;
        let Shot { own, sheet, content, size, hovered, focused, held, hand, film, is_still } = shot;
        let size = size.map(Vec2::from);
        let pose = Pose { sheet, size, hovered, focused, held, hand, film, is_still };
        let name = file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        // An empty place is a view without anything in it.
        let node = if let Content::View(node) = content { node } else { Node::default() };
        views.push(View { name, own, node, pose });
        let _stays = fs::remove_file(&file);
    }
    Ok(views)
}

fn draw(
    (stand, pose, node): (Stand, &Pose, &Node),
    size: Vec2,
    is_light: bool,
    file: &Path,
) -> Result<PathBuf> {
    let mut harness = stands((stand, node), size, is_light);
    if let Some(OnIt { name, at: Some(at) }) = &pose.hovered {
        point(&mut harness, (name, *at), node)?;
    }
    if let Some(held) = &pose.held {
        drag(&mut harness, held, node)?;
    }
    if let Some((name, gesture)) = &pose.hand {
        let at = middle(&mut harness, name, node)?;
        does(&mut harness, at, gesture)?;
        harness.run_steps(TIP);
    }
    // Kittest would draw a pointer of its own into it.
    harness.set_render_cursor(false);
    let image = harness.render().map_err(|error| format!("{}: {error}", file.display()))?;
    image.save(file).map_err(|error| format!("{}: {error}", file.display()))?;
    Ok(file.to_owned())
}

/// How many frames of kittest a neighbour needs to glide aside.
const GLIDE: usize = 8;

/// Where the words `name` stand, and where what is made in the line of `node` does.
fn place(
    harness: &mut Harness<'static, Stand>,
    name: &str,
    node: Option<&Node>,
) -> Result<(Rect, Option<bsp_view::Rect>)> {
    harness.state().lists(true);
    let _before = harness.state().drawn();
    harness.step();
    let drawn = harness.state().drawn();
    let is_made_there = |own: &&Drawn| node.is_some_and(|node| node.source == own.source);
    let Some(words) = harness.query_all_by_label(name).next() else {
        // One whose name nobody reads aloud, as a surface the pointer is only looked at over.
        let own = drawn.iter().find(is_made_there).map(|own| own.rect);
        let own = own.ok_or_else(|| format!("nothing called `{name}` is seen"))?;
        return Ok((on_screen(own), Some(own)));
    };
    // The node is the innermost one made in its line that the words stand in.
    let words = words.rect();
    let at = Pos::new(words.center().x, words.center().y);
    let is_it = |own: &&Drawn| is_made_there(own) && own.rect.holds(at);
    Ok((words, drawn.iter().rev().find(is_it).map(|own| own.rect)))
}

/// Puts the pointer where the test has it: at these shares of what is called so.
fn point(harness: &mut Harness<'static, Stand>, to: (&str, [f32; 2]), tree: &Node) -> Result {
    let (name, [across, down]) = to;
    let own = room(harness, name, tree)?;
    harness.hover_at(own.min + own.size() * vec2(across, down));
    harness.run_steps(TIP);
    Ok(())
}

/// The room of what is called `name`.
fn room(harness: &mut Harness<'static, Stand>, name: &str, tree: &Node) -> Result<Rect> {
    let (words, own) = place(harness, name, called(tree, name))?;
    Ok(own.map_or(words, on_screen))
}

fn on_screen(own: bsp_view::Rect) -> Rect {
    Rect::from_min_max(pos2(own.min.x, own.min.y), pos2(own.max.x, own.max.y))
}

/// Where the hand goes for what is called `name`.
fn middle(harness: &mut Harness<'static, Stand>, name: &str, tree: &Node) -> Result<Pos2> {
    room(harness, name, tree).map(|own| own.center())
}

/// Does with a hand at `at` what the test says a picture has.
fn does(harness: &mut Harness<'static, Stand>, at: Pos2, gesture: &Gesture) -> Result {
    let (button, presses) = match gesture {
        Gesture::Hover => (Button::Left, &[][..]),
        Gesture::Press(own) => (*own, &[true][..]),
        Gesture::Click(own) => (*own, &[true, false][..]),
        Gesture::Double(own) => (*own, &[true, false, true, false][..]),
        own => return Err(format!("a picture has no {own:?}: a click, a press, or the pointer")),
    };
    let button = match button {
        Button::Right => PointerButton::Secondary,
        Button::Middle => PointerButton::Middle,
        _ => PointerButton::Primary,
    };
    harness.hover_at(at);
    harness.step();
    for &pressed in presses {
        let modifiers = Modifiers::default();
        harness.event(Event::PointerButton { pos: at, button, pressed, modifiers });
        harness.step();
    }
    Ok(())
}

/// The first one, from the top, that a test means by `name`.
fn called<'a>(node: &'a Node, name: &str) -> Option<&'a Node> {
    let mut inside = node.children.iter().chain(&node.tools);
    if is_called(node, name) { Some(node) } else { inside.find_map(|own| called(own, name)) }
}

/// Takes what the test holds, as a hand does, to where the test has it, and does not let go.
fn drag(harness: &mut Harness<'static, Stand>, held: &InHand, tree: &Node) -> Result {
    let InHand { item, spot, over } = held;
    let (from, _) = place(harness, item, carries(tree, item))?;
    let (words, target) = place(harness, over, takes_there(tree, over, *spot))?;
    let to = match (spot, target) {
        (Spot::Before, Some(own)) => pos2(own.min.x + EDGE, own.min.y + EDGE),
        (Spot::After, Some(own)) => pos2(own.max.x - EDGE, own.max.y - EDGE),
        _ => words.center(),
    };
    let from = grip(from, to, target.map(on_screen));
    harness.drag_at(from);
    harness.step();
    for at in [from + (to - from) * 0.5, to] {
        harness.hover_at(at);
        harness.step();
    }
    harness.run_steps(GLIDE);
    Ok(())
}

/// Where the hand takes what stands in `item` to bring it to `to`. Along a list it goes straight, so
/// what it holds stays in its line; from anywhere else it has it in the middle.
fn grip(item: Rect, to: Pos2, target: Option<Rect>) -> Pos2 {
    let middle = item.center();
    match target {
        Some(own) if own.x_range().contains(middle.x) => pos2(item.clamp(to).x, middle.y),
        Some(own) if own.y_range().contains(middle.y) => pos2(middle.x, item.clamp(to).y),
        _ => middle,
    }
}

/// So far inside an edge the hand is before or after something.
const EDGE: f32 = 3.0;

/// `stand` with `node` in it, in a window of its own off the screen, at rest.
fn stands((stand, node): (Stand, &Node), size: Vec2, is_light: bool) -> Harness<'static, Stand> {
    let mut harness = window(stand, size, is_light, false);
    flash(&mut harness, node, |harness| _ = harness.run());
    harness.run_steps(TIP);
    harness
}

/// What flashes for a moment does so after `before`: where a test left `Saved`, it was just saved.
fn flash(
    harness: &mut Harness<'static, Stand>,
    node: &Node,
    before: impl FnOnce(&mut Harness<'static, Stand>),
) {
    fn forgets(node: &mut Node) -> bool {
        let is_one = if let Kind::Flash { times, .. } = &mut node.kind {
            std::mem::take(times) > 0
        } else {
            false
        };
        node.children.iter_mut().fold(is_one, |any, own| forgets(own) | any)
    }
    let mut calm = node.clone();
    let has_one = forgets(&mut calm);
    if has_one {
        harness.state().answers(&calm);
    }
    before(harness);
    if has_one {
        harness.state().answers(node);
    }
}

/// One that nothing was drawn with yet, on the one device of this program. That is the graphics
/// card: kittest's own choice draws on the processor, on ten of its cores and a second for each.
fn renderer() -> WgpuTestRenderer {
    static STATE: LazyLock<RenderState> = LazyLock::new(|| {
        create_render_state(WgpuSetup::without_display_handle(), RendererOptions::PREDICTABLE)
    });
    let RenderState { device, target_format, .. } = &*STATE;
    let new = Renderer::new(device, *target_format, RendererOptions::PREDICTABLE);
    let renderer = Arc::new(RwLock::new(new));
    WgpuTestRenderer::from_render_state(RenderState { renderer, ..STATE.clone() })
}

/// How long a frame lasts where a picture is of something at rest: what moves is soon there.
const FRAME: f32 = 0.25;

/// The same window before its first frame. Only in a film does anything glide or fade.
fn window(stand: Stand, size: Vec2, is_light: bool, is_film: bool) -> Harness<'static, Stand> {
    let (theme, base) = if is_light {
        (Theme::Light, egui::Theme::Light)
    } else {
        (Theme::Dark, egui::Theme::Dark)
    };
    let harness = Harness::builder()
        .with_size(size)
        .with_pixels_per_point(2.0)
        .with_step_dt(if is_film { film::FRAME } else { FRAME })
        .renderer(renderer())
        .with_theme(base)
        .with_context_setup(move |ctx: &Context| {
            theme::install(ctx, theme, true);
            ui_widgets::install(ctx);
        })
        .build_ui_state(|ui: &mut Ui, stand: &mut Stand| stand.show(ui), stand);
    // Kittest takes all motion away once more after the setup.
    theme::motion::set_reduced(&harness.ctx, !is_film);
    harness
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stand::Author;
    use backspin_contract::Blob;
    use backspin_contract::place::Stands;
    use backspin_contract::view::{
        Amount, Follows, Length, Live, On, Reaction, Room, Takes, TextStyle, Weight,
    };

    #[test]
    fn states_are_named_as_in_the_code_or_as_in_a_file() {
        let read = |words: &str| match read_states(words).unwrap() {
            States::These(own) => own,
            own => panic!("{own:?}"),
        };
        assert_eq!(read("hover,focus"), [State::Hover, State::FocusSeen]);
        assert_eq!(read("GameRuns, game-runs"), [State::GameRuns, State::GameRuns]);
        assert_eq!(read_states("all"), Ok(States::All));
        assert!(read_states("hovered").unwrap_err().contains("hover, pressed, focus"));
        for state in State::ALL {
            assert_eq!(read(&state_name(state)), [state]);
        }
    }

    #[test]
    fn there_is_a_picture_for_every_state_in_every_width_and_the_names_sort() {
        let words = Kind::text("Ace", TextStyle::Label).into();
        let names = |wanted: &Wanted| -> Vec<String> {
            wanted.pictures(PART, &words).into_iter().map(|own| own.0).collect()
        };
        assert_eq!(names(&Wanted::default()), [""]);
        let states = read_states("focus,hover").unwrap();
        let widths = read_widths("380,1100").unwrap();
        let all = names(&Wanted { states: states.clone(), widths, is_light: false });
        assert_eq!(all, ["-0380-focus", "-0380-hover", "-1100-focus", "-1100-hover"]);
        let hover_too = Wanted { states, ..Wanted::default() };
        let one = hover_too.pictures(PART, &words);
        assert_eq!(one[1], ("-hover".to_owned(), Some(State::Hover), PART));
        assert!(read_widths("wide").is_err() && read_widths("20").is_err());

        let all = Wanted { states: States::All, ..Wanted::default() };
        assert_eq!(names(&all), [""], "words are the same in every state");
        let button = Kind::Button {
            label: "Play".into(),
            icon: None,
            weight: Weight::default(),
            is_busy: false,
        };
        let button = all.pictures(PART, &button.into());
        assert_eq!(button[0], (String::new(), None, PART));
        assert!(button.iter().any(|own| own.1 == Some(State::Hover)), "{button:?}");
    }

    fn page() -> Contribution {
        Contribution::new("page", Place::Page, "A page")
    }

    /// Something in the area `area`.
    fn at(area: &str, stands: Stands) -> Contribution {
        let own = Contribution::new("own", Place::Region(area.into()), "");
        Contribution { stands, ..own }
    }

    fn author(id: &str) -> Author {
        Author { id: id.into(), name: id.to_uppercase(), folder: PathBuf::new() }
    }

    fn ace() -> OnIt {
        OnIt { name: "Ace".into(), at: None }
    }

    /// `page.sized(300.0, 400.0).hovers("Ace").passes(..).shot(..)`: the picture has all of it.
    #[test]
    fn a_view_is_drawn_as_its_test_has_it() {
        let text = |words: &str| Node::from(Kind::text(words, TextStyle::Label));
        let row = |words| {
            let mut own = Node { children: vec![text(words)], ..Kind::Card.into() };
            own.look.group = words.to_owned();
            own
        };
        let amount = Amount { at: 9.0, follows: None };
        let follows = Follows {
            key: "t".into(),
            along: vec![[0.0, 0.0], [1.0, 200.0]],
            ..Default::default()
        };
        let mut bar = row("time");
        let width = Amount { follows: Some(Box::new(follows)), ..amount };
        bar.look.room = Some(Box::new(Room {
            width: Some(Length { to: width, ..Default::default() }),
            ..Default::default()
        }));
        let mut node = Node { children: vec![row("Ace"), row("Zed"), bar], ..Kind::Column.into() };
        let clock = LiveValue::Clock { ms: 10_000, is_running: true, repeats: false, at: 0.25 };
        node.look.lives = vec![Live { key: "t".into(), value: clock, ..Live::default() }];
        stop_clocks(&mut node);
        let pose = Pose { size: Some(vec2(300.0, 400.0)), hovered: Some(ace()), ..Pose::default() };
        let author = author("a");
        let stand = Stand::new(&author, (&page(), &node), pose.forced());
        stand.lists(true);
        let mut harness =
            stands((stand, &node), vec2(300.0, 400.0) + around(&Place::Page) + PANEL, false);
        let _before = harness.state().drawn();
        harness.step();
        let drawn = harness.state().drawn();
        let is_hovered = |own: &&Drawn| own.kind == "Card" && own.states.contains(&State::Hover);
        assert_eq!(drawn.iter().filter(is_hovered).count(), 1);
        assert!((drawn[0].room.x - 300.0).abs() < 0.5, "{:?}", drawn[0].room);
        let bar = drawn.iter().rev().find(|own| own.kind == "Card").unwrap();
        assert!((bar.size.x - 50.0).abs() < 0.5, "a quarter of the time: {:?}", bar.size);
    }

    #[test]
    fn a_region_the_view_opens_shows_what_stands_there_whatever_the_test_calls_the_add_on() {
        let region = |name: &str, children| {
            let kind = Kind::Region { name: name.into(), subject: Blob::default() };
            Node { children, ..kind.into() }
        };
        let words = Kind::text("Too early", TextStyle::Body).into();
        let children =
            vec![region("backspin/player/controls", vec![]), region("test/notes", vec![words])];
        let node = Node { children, ..Kind::Column.into() };
        let author = author("a");
        let stand = Stand::new(
            &author,
            (&at("backspin/player", Stands::Instead), &node),
            Forced::default(),
        );
        let harness = stands((stand, &node), vec2(300.0, 400.0), false);
        assert!(harness.query_by_label("Too early").is_some());
    }

    #[test]
    fn what_the_others_have_in_a_region_stands_there_as_in_the_app() {
        let words = |own: &str| Node::from(Kind::text(own, TextStyle::Body));
        let view =
            |name: &str, own, node| View { name: name.into(), own, node, pose: Pose::default() };
        let kind = Kind::Region { name: "league/match".into(), subject: Blob::default() };
        let of_league = [view("match", page(), kind.into())];
        let beside = || at("league/match", Stands::Beside);
        let elsewhere = Contribution { id: "other".into(), ..at("league/other", Stands::Beside) };
        // Two tests of one thing: the first view is what stands there.
        let of_tips = [
            view("a tip", beside(), words("Boots first")),
            view("no tip", beside(), words("Nothing to say")),
            view("other", elsewhere, words("Somewhere else")),
        ];
        let of_notes = [view("notes", beside(), words("Too greedy"))];
        let (league, tips, notes) = (author("league"), author("tips"), author("notes"));
        let all = [(&league, &of_league[..]), (&tips, &of_tips[..]), (&notes, &of_notes[..])];
        let mut stand = Stand::new(&league, (&page(), &of_league[0].node), Forced::default());
        stand.stands_with(&guests(all.into_iter()));
        let mut harness = stands((stand, &of_league[0].node), vec2(300.0, 400.0), false);
        let sees = |harness: &Harness<'_, Stand>, own: &str| harness.query_by_label(own).is_some();
        assert!(sees(&harness, "Boots first") && sees(&harness, "Too greedy"));
        assert!(!sees(&harness, "Nothing to say") && !sees(&harness, "Somewhere else"));

        // One of them says something else after a save, the other one is gone.
        let of_tips = [view("a tip", beside(), words("Sword first"))];
        let now = guests([(&tips, &of_tips[..])].into_iter());
        harness.state_mut().stands_with(&now);
        harness.run_steps(TIP);
        assert!(sees(&harness, "Sword first") && !sees(&harness, "Too greedy"));
    }

    /// Or half of what it holds is beyond the edge of the picture.
    #[test]
    fn a_hand_goes_straight_along_a_list() {
        let card = |left: f32, top: f32| Rect::from_min_size(pos2(left, top), vec2(200.0, 40.0));
        let (first, below, beside) = (card(0.0, 0.0), card(0.0, 100.0), card(300.0, 0.0));
        let before = pos2(EDGE, EDGE);
        assert_eq!(grip(below, before, Some(first)), pos2(EDGE, 120.0));
        assert_eq!(grip(beside, before, Some(first)), pos2(400.0, EDGE));
        assert_eq!(grip(card(300.0, 100.0), before, Some(first)), pos2(400.0, 120.0));
    }

    #[test]
    fn what_stands_beside_an_area_is_drawn_with_the_area_beside_it() {
        let node = Kind::text("Loop", TextStyle::Body).into();
        let author = author("a");
        let drawn = |how| {
            let stand = Stand::new(
                &author,
                (&at("backspin/player/timeline", how), &node),
                Forced::default(),
            );
            let harness = stands((stand, &node), vec2(300.0, 400.0), false);
            let area = harness.query_by_label("backspin/player/timeline").map(|own| own.rect());
            area.map(|area| (area, harness.get_by_label("Loop").rect()))
        };
        let (area, words) = drawn(Stands::Beside).expect("the timeline is there");
        assert!(words.top() >= area.bottom(), "{area:?} {words:?}");
        assert_eq!(drawn(Stands::Instead), None, "it is in its place");
    }

    #[test]
    fn a_test_shows_what_is_in_the_hand_and_the_place_that_opens() {
        let card = |name: &str, line: u8| {
            let mut own = Node::from(Kind::Card);
            own.children = vec![Kind::text(name, TextStyle::Label).into()];
            (own.key, own.source) = (name.into(), format!("a:{line}"));
            own.look.drags = Some(name.into());
            own.look.takes = Some(Takes { beside: "Move here".into(), ..Takes::default() });
            own.on = vec![Reaction { on: On::Drop, action: u32::from(line) }];
            own
        };
        let node = Node {
            children: vec![card("One", 1), card("Two", 2), card("Three", 3)],
            ..Kind::Column.into()
        };
        let author = author("a");
        let stand = Stand::new(&author, (&page(), &node), Forced::default());
        let mut harness = stands((stand, &node), vec2(300.0, 400.0), false);
        let tops = |harness: &Harness<'_, Stand>| {
            harness.state().lists(true);
            harness.state().drawn();
        };
        tops(&harness);
        harness.step();
        let top = |harness: &Harness<'_, Stand>, source: &str| {
            let drawn = harness.state().drawn();
            drawn.iter().find(|own| own.source == source).map(|own| own.rect.min.y)
        };
        let home = top(&harness, "a:1").expect("it is drawn");
        let held = InHand { item: "Three".into(), spot: Spot::Before, over: "One".into() };
        drag(&mut harness, &held, &node).unwrap();
        harness.state().drawn();
        harness.step();
        let moved = top(&harness, "a:1").expect("it is drawn");
        assert!(moved > home + 10.0, "it made room: {home} {moved}");
    }
}
