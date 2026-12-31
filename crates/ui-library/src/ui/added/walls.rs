//! How each game's clips are grouped: by the add-on the user picked for that game, by the first
//! one that offers it, or by day.
//!
//! Every game of the library is asked for in every frame, so its groups are there when the user
//! comes back to all games. A new answer is taken at once where it only says something else over the
//! same clips. One that moves clips waits while the user points at a clip, drags, scrolls or holds a
//! menu open: nothing under the hand changes its place. An add-on that is gone takes its groups
//! along at once.

use std::collections::{BTreeMap, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;
use std::sync::Arc;

use backspin_contract::link::About;
use backspin_contract::place::{Content, Place};
use serde::{Deserialize, Serialize};
use ui_view::{Added, Places};

use crate::logic::Model;
use crate::logic::groups::{Group, Groups};
use crate::ui::{Hand, Page};

/// A game's own order of days, picked in place of every add-on's.
const BY_DAY: &str = "";

/// How the user wants each game grouped, by the game's id: `<add-on>/<contribution>`, or empty for
/// by day. A game without an entry takes the first add-on that offers something. The app keeps it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choices(pub BTreeMap<String, String>);

/// One game's answer as the wall shows it.
struct Wall {
    game: String,
    added: Rc<Added>,
    content: Arc<Content>,
}

/// What the page keeps of the groups.
#[derive(Default)]
pub(crate) struct Walls {
    pub choices: Choices,
    /// The library's games, and the version of the library they were read at.
    games: (Option<u64>, Vec<String>),
    shown: Vec<Wall>,
    /// The heights the headings of an add-on's own took, by [`name_of`], and the last of them: what
    /// one takes that was not drawn yet.
    heights: HashMap<u64, f32>,
    last_height: Option<f32>,
    heights_version: u64,
}

/// A group's name as a number: what the page keeps about it hangs on it.
pub(crate) fn name_of(group: &Group) -> u64 {
    let mut hasher = DefaultHasher::new();
    group.name().hash(&mut hasher);
    hasher.finish()
}

/// The name of a grouping in [`Choices`].
fn choice_of(added: &Added) -> String {
    format!("{}/{}", added.addon, added.contribution.id)
}

/// The groupings `game` can have, those made for it first.
fn offered(places: &Places, game: &str) -> Vec<Rc<Added>> {
    let mut offered = places.at(&Place::Wall, Some(game));
    offered.sort_by_key(|added| added.contribution.game.is_none());
    offered
}

/// The grouping of `game` the user picked, or the first one; none by day. One that was picked and
/// is gone leaves the choice to the others.
fn chosen(offered: &[Rc<Added>], picked: Option<&String>) -> Option<usize> {
    match picked.map(String::as_str) {
        Some(BY_DAY) => None,
        Some(picked) => {
            let at = offered.iter().position(|added| choice_of(added) == picked);
            at.or((!offered.is_empty()).then_some(0))
        }
        None => (!offered.is_empty()).then_some(0),
    }
}

/// Whether two answers name the same clips in the same groups, so that nothing moves between them.
fn is_same_order(one: &Content, other: &Content) -> bool {
    let (Content::Groups(one), Content::Groups(other)) = (one, other) else { return false };
    let is_same = |a: &backspin_contract::place::Group, b: &backspin_contract::place::Group| {
        a.key == b.key
            && a.clips == b.clips
            && a.in_one_line == b.in_one_line
            && a.heading.single_game_view.is_some() == b.heading.single_game_view.is_some()
    };
    one.len() == other.len() && one.iter().zip(other).all(|(a, b)| is_same(a, b))
}

impl Walls {
    /// The groupings the picked `game` can have by their titles and which one it has; the last
    /// place is by day. Nothing for a game nobody groups.
    pub fn choices_of(&self, places: &Places, game: &str) -> Option<(Vec<Rc<Added>>, usize)> {
        let offered = offered(places, game);
        let at = chosen(&offered, self.choices.0.get(game)).unwrap_or(offered.len());
        (!offered.is_empty()).then_some((offered, at))
    }

    /// The user picked the grouping `added` for `game`, or by day.
    pub fn choose(&mut self, game: &str, added: Option<&Added>) {
        let choice = added.map_or_else(|| BY_DAY.to_owned(), choice_of);
        self.choices.0.insert(game.to_owned(), choice);
    }

    /// The height of the own heading of `group`: what it took when it was drawn, else what the last
    /// one took, else `guess`.
    pub fn height_of(&self, group: &Group, guess: f32) -> f32 {
        self.heights.get(&name_of(group)).copied().or(self.last_height).unwrap_or(guess)
    }

    /// Notes the height an own heading took; whether that is another than the wall was laid out
    /// with.
    pub fn note_height(&mut self, group: &Group, height: f32) -> bool {
        let before = self.heights.insert(name_of(group), height).or(self.last_height);
        self.last_height = Some(height);
        let is_new = before.is_none_or(|before| (before - height).abs() > 0.5);
        self.heights_version += u64::from(is_new);
        is_new
    }

    /// Rises whenever a heading took another height than the wall was laid out with.
    pub fn heights_version(&self) -> u64 {
        self.heights_version
    }

    fn read_games(&mut self, model: &Model) {
        if self.games.0 == Some(model.version()) {
            return;
        }
        let mut games: Vec<String> = Vec::new();
        for entry in model.shown() {
            let game = entry.sidecar.game.as_str();
            if !game.is_empty() && !games.iter().any(|known| known == game) {
                games.push(game.to_owned());
            }
        }
        games.sort_unstable();
        self.games = (Some(model.version()), games);
    }

    /// What `added` grouped `game` as last.
    fn before(&self, game: &str, added: &Added) -> Option<&Wall> {
        let before = self.shown.iter().find(|wall| wall.game == game)?;
        (choice_of(&before.added) == choice_of(added)).then_some(before)
    }

    /// What every game's add-on answers now. An answer that is on its way leaves the last one.
    fn ask(&self, places: &Places) -> Vec<Wall> {
        let answer = |game: &String| {
            let offered = offered(places, game);
            let added =
                chosen(&offered, self.choices.0.get(game)).and_then(|at| offered.get(at))?;
            let content = places
                .show(added, About::Library(game.clone()))
                .or_else(|| self.before(game, added).map(|before| Arc::clone(&before.content)))?;
            Some(Wall { game: game.clone(), added: Rc::clone(added), content })
        };
        self.games.1.iter().filter_map(answer).collect()
    }
}

/// Takes what the add-ons group now into the derived view (module doc).
pub(in crate::ui) fn take(page: &mut Page<'_>) {
    let Some(places) = page.places else { return };
    let (walls, hand) = (&mut page.state.added.walls, page.hand);
    walls.read_games(page.model);
    let mut now = walls.ask(places);
    now.retain_mut(|wall| match walls.before(&wall.game, &wall.added) {
        Some(before) if hand != Hand::Free && !is_same_order(&before.content, &wall.content) => {
            wall.content = Arc::clone(&before.content);
            true
        }
        // The first answer moves the wall once, but never under a busy hand.
        None => hand != Hand::Busy,
        Some(_) => true,
    });
    let is_same = |(a, b): (&Wall, &Wall)| a.game == b.game && Arc::ptr_eq(&a.content, &b.content);
    if now.len() == walls.shown.len() && now.iter().zip(&walls.shown).all(is_same) {
        return;
    }
    walls.shown = now;
    let answers = walls.shown.iter();
    page.derived.group(Groups::new(answers.map(|wall| {
        (Rc::from(wall.game.as_str()), Rc::clone(&wall.added), Arc::clone(&wall.content))
    })));
}
