//! `backspin shot`: the views a test looks at, as pictures.
//!
//! A test says `app.page("week").shot("a full week")`; it already has the clips and the state that
//! make the view worth a look. This runs the tests with a folder for what they show, and draws
//! each off the screen ([`crate::stand`]): once as it is in the app, or once for every state and
//! width that is asked for.

use std::fs;
use std::path::{Path, PathBuf};

use backspin::test::{Shot, is_called};
use backspin_contract::decode;
use backspin_contract::place::{Content, Place};
use backspin_contract::view::{LiveValue, Node, State};
use bsp_model::settings::Theme;
use bsp_view::Forced;
use egui::{Context, Ui, Vec2, vec2};
use egui_kittest::Harness;
use ui_theme::theme;

use crate::project::Project;
use crate::stand::{Stand, around};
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
    /// Empty for one as it is.
    pub states: Vec<State>,
    /// Empty for the one it has in the app.
    pub widths: Vec<u16>,
}

/// What stands behind `--states`: names as in `.when(..)`, or as in the name of a file.
pub(crate) fn read_states(words: &str) -> Result<Vec<State>> {
    let named = |word: &str| {
        let word = word.trim();
        let is_it =
            |own: &State| state_name(*own) == word || format!("{own:?}").eq_ignore_ascii_case(word);
        // `focus` is the one with its ring: that is what a picture of the focus is asked for.
        let named = State::ALL.into_iter().find(|own| state_name(*own) == word);
        named.or_else(|| State::ALL.into_iter().find(is_it)).ok_or_else(|| {
            let all = State::ALL.map(state_name).join(", ");
            format!("there is no state `{word}`; there is {all}")
        })
    };
    words.split(',').map(named).collect()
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
    fn pictures(&self, usual: Vec2) -> Vec<(String, Option<State>, Vec2)> {
        let mut sizes: Vec<(String, Vec2)> = Vec::new();
        for own in &self.widths {
            sizes.push((format!("-{own:04}"), vec2(f32::from(*own), usual.y)));
        }
        if sizes.is_empty() {
            sizes.push((String::new(), usual));
        }
        let mut states: Vec<(String, Option<State>)> = Vec::new();
        for own in &self.states {
            states.push((format!("-{}", state_name(*own)), Some(*own)));
        }
        if states.is_empty() {
            states.push((String::new(), None));
        }
        let mut all = Vec::new();
        for (width, size) in &sizes {
            for (state, own) in &states {
                all.push((format!("{width}{state}"), *own, *size));
            }
        }
        all
    }
}

/// Draws what the tests of `projects` show.
pub(crate) fn shot(projects: &[Project], wanted: &Wanted) -> Result {
    for own in projects {
        let Some(code) = &own.code else { continue };
        let folder = code.target.join("shots").join(&own.package.id);
        // Yesterday's are no answer to today's tests.
        if folder.exists() {
            fs::remove_dir_all(&folder)
                .map_err(|error| format!("{}: {error}", folder.display()))?;
        }
        build::test_with_shots(own, &folder)?;
        let views = handed_over(&folder)?;
        if views.is_empty() {
            return Err(format!(
                "{}: no test shows anything yet: app.page(\"..\").shot(\"a name\")",
                own.package.id
            ));
        }
        for View { name, place, mut node, pose } in views {
            let given = pose.size.map(|own| own + around(&place) + PANEL);
            let usual = given.unwrap_or(if place == Place::Page { PAGE } else { PART });
            stop_clocks(&mut node);
            for (what, state, size) in wanted.pictures(usual) {
                let forced = pose.forced().and(Forced::all(state));
                let stand = Stand::new(&own.author(), (&place, &node), forced);
                let file = folder.join(format!("{name}{what}.png"));
                say(draw(stand, size, wanted.is_light, &file)?.display());
            }
        }
    }
    Ok(())
}

/// A view a test handed over.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct View {
    pub name: String,
    pub place: Place,
    pub node: Node,
    pub pose: Pose,
}

/// What a test did to a view, beside what the add-on made of it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Pose {
    /// The room it gave the view itself.
    pub size: Option<Vec2>,
    pub hovered: Option<String>,
    pub focused: Option<String>,
}

impl Pose {
    /// The pointer and the keyboard, where the test has them.
    pub fn forced(&self) -> Forced {
        let on = |state, name: &Option<String>| match name {
            Some(name) => Forced::all([state]).called(name, is_called),
            None => Forced::default(),
        };
        on(State::Hover, &self.hovered).and(on(State::FocusSeen, &self.focused))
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
        let Shot { place, content, size, hovered, focused } = shot;
        let pose = Pose { size: size.map(Vec2::from), hovered, focused };
        let name = file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        // An empty place is a view without anything in it.
        let node = if let Content::View(node) = content { node } else { Node::default() };
        views.push(View { name, place, node, pose });
        let _stays = fs::remove_file(&file);
    }
    Ok(views)
}

fn draw(stand: Stand, size: Vec2, is_light: bool, file: &Path) -> Result<PathBuf> {
    let mut harness = stands(stand, size, is_light);
    // Kittest would draw a pointer of its own into it.
    harness.set_render_cursor(false);
    let image = harness.render().map_err(|error| format!("{}: {error}", file.display()))?;
    image.save(file).map_err(|error| format!("{}: {error}", file.display()))?;
    Ok(file.to_owned())
}

/// `stand` in a window of its own off the screen, at rest.
fn stands(stand: Stand, size: Vec2, is_light: bool) -> Harness<'static, Stand> {
    let (theme, base) = if is_light {
        (Theme::Light, egui::Theme::Light)
    } else {
        (Theme::Dark, egui::Theme::Dark)
    };
    let mut harness = Harness::builder()
        .with_size(size)
        .with_pixels_per_point(2.0)
        .with_theme(base)
        .with_context_setup(move |ctx: &Context| {
            theme::install(ctx, theme, true);
            ui_widgets::install(ctx);
        })
        .build_ui_state(|ui: &mut Ui, stand: &mut Stand| stand.show(ui), stand);
    harness.run();
    harness.run_steps(TIP);
    harness
}

#[cfg(test)]
mod tests {
    use backspin_contract::view::{Amount, Follows, Kind, Length, Live, Room, TextStyle};
    use bsp_view::Drawn;

    use super::*;
    use crate::stand::Author;

    #[test]
    fn states_are_named_as_in_the_code_or_as_in_a_file() {
        let read = |words: &str| read_states(words).unwrap();
        assert_eq!(read("hover,focus"), [State::Hover, State::FocusSeen]);
        assert_eq!(read("GameRuns, game-runs"), [State::GameRuns, State::GameRuns]);
        assert!(read_states("hovered").unwrap_err().contains("hover, pressed, focus"));
        for state in State::ALL {
            assert_eq!(read(&state_name(state)), [state]);
        }
    }

    #[test]
    fn there_is_a_picture_for_every_state_in_every_width_and_the_names_sort() {
        let names = |wanted: &Wanted| -> Vec<String> {
            wanted.pictures(PART).into_iter().map(|own| own.0).collect()
        };
        assert_eq!(names(&Wanted::default()), [""]);
        let states = read_states("focus,hover").unwrap();
        let widths = read_widths("380,1100").unwrap();
        let all = names(&Wanted { states: states.clone(), widths, is_light: false });
        assert_eq!(all, ["-0380-focus", "-0380-hover", "-1100-focus", "-1100-hover"]);
        let hover_too = Wanted { states, ..Wanted::default() };
        let one = hover_too.pictures(PART);
        assert_eq!(one[1], ("-hover".to_owned(), Some(State::Hover), PART));
        assert!(read_widths("wide").is_err() && read_widths("20").is_err());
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
        let pose =
            Pose { size: Some(vec2(300.0, 400.0)), hovered: Some("Ace".into()), focused: None };
        let author = Author { id: "a".into(), name: "A".into(), folder: PathBuf::new() };
        let stand = Stand::new(&author, (&Place::Page, &node), pose.forced());
        stand.lists(true);
        let mut harness = stands(stand, vec2(300.0, 400.0) + around(&Place::Page) + PANEL, false);
        let _before = harness.state().drawn();
        harness.step();
        let drawn = harness.state().drawn();
        let is_hovered = |own: &&Drawn| own.kind == "Card" && own.states.contains(&State::Hover);
        assert_eq!(drawn.iter().filter(is_hovered).count(), 1);
        assert!((drawn[0].room.x - 300.0).abs() < 0.5, "{:?}", drawn[0].room);
        let bar = drawn.iter().rev().find(|own| own.kind == "Card").unwrap();
        assert!((bar.size.x - 50.0).abs() < 0.5, "a quarter of the time: {:?}", bar.size);
    }
}
