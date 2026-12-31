//! What add-ons say about the order of the wall: which clips of a game belong together
//! (`Place::Wall`), and what the wall makes of it.
//!
//! The add-on names its groups and never places them. [`arrange`] does, from the clips the filter
//! leaves, so a group is as large as what is shown of it:
//!
//! - **Among several games** the wall stays one stream of days. A group stands at its newest clip,
//!   with the clips of no group around it; clips of the same moment stand by game, add-on, key and
//!   id, so the order is always the same one. What an add-on groups over weeks (a scenario, a map)
//!   would pull a month into one day: such a group stands once per sitting, the clips no more than
//!   [`SITTING`] apart, each at its own newest clip. One over midnight stands once, under its newest
//!   clip's day, and names both days.
//! - **With one game picked** the groups stand in the add-on's order, whole, and the clips it left
//!   out follow by day.
//! - **A single clip is no group**: it stands among the others, and the group's words go onto its
//!   card ([`Arranged::singles`]). A wall without one heading is the plain wall by day.

use std::borrow::Borrow;
use std::cmp::Reverse;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use backspin_contract::place::{self, Content};
use bsp_model::ids::ClipId;
use bsp_model::time::TimeSpan;
use bsp_store::library::ClipEntry;
use ui_view::Added;

use super::words::{self, Day};

/// Clips of one group further apart are of two sittings (module doc); our own number, longer than
/// any match and any break in one.
pub const SITTING: TimeSpan = TimeSpan::from_secs(4 * 60 * 60);

/// A group and the add-on that made it.
#[derive(Clone, Debug)]
pub struct Group {
    game: Rc<str>,
    pub added: Rc<Added>,
    content: Arc<Content>,
    at: usize,
}

impl Group {
    pub fn own(&self) -> &place::Group {
        const NONE: &place::Group = &place::Group {
            key: String::new(),
            clips: Vec::new(),
            heading: place::Heading {
                title: String::new(),
                picture: None,
                line: String::new(),
                chips: Vec::new(),
                pictures: Vec::new(),
                single_game_view: None,
                drawing: None,
            },
            in_one_line: false,
            menu: Vec::new(),
        };
        match &*self.content {
            Content::Groups(groups) => groups.get(self.at).unwrap_or(NONE),
            _ => NONE,
        }
    }

    /// The answer it came with, and its place in it.
    pub fn content(&self) -> Arc<Content> {
        Arc::clone(&self.content)
    }

    pub fn at(&self) -> usize {
        self.at
    }

    /// The game it is of.
    pub fn game(&self) -> &str {
        &self.game
    }

    /// What it is told from every other group by, in the order ties stand in.
    pub fn name(&self) -> (&str, &str, &str) {
        (self.game(), &self.added.addon, &self.own().key)
    }
}

/// The groups of every game an add-on groups.
#[derive(Clone, Debug, Default)]
pub struct Groups {
    pub all: Vec<Group>,
    /// Each clip's group and its place in it. A clip two groups name is the first one's.
    of: HashMap<ClipId, (usize, usize)>,
}

impl Groups {
    /// The groups the add-ons answered with for each game, in the add-on's order.
    pub fn new(answers: impl IntoIterator<Item = (Rc<str>, Rc<Added>, Arc<Content>)>) -> Self {
        let mut own = Self::default();
        for (game, added, content) in answers {
            let Content::Groups(groups) = &*content else { continue };
            for (at, group) in groups.iter().enumerate() {
                for (place, clip) in group.clips.iter().enumerate() {
                    let clip = ClipId::from_u128(clip.0);
                    own.of.entry(clip).or_insert((own.all.len(), place));
                }
                let (game, added) = (Rc::clone(&game), Rc::clone(&added));
                own.all.push(Group { game, added, content: Arc::clone(&content), at });
            }
        }
        own
    }

    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }
}

/// What stands over the clips of a section.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Over {
    /// Its day's line and nothing else.
    Day,
    /// Nothing: clips of no group between the groups of their day.
    Nothing,
    /// The heading of this group of [`Groups::all`]; the two days of one over midnight.
    Group { group: usize, days: Option<String> },
}

/// Clips that stand together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stretch {
    pub over: Over,
    /// The day it stands under, its newest clip's.
    pub day: Day,
    /// Whether it is the first of its day, so the day's line stands over it.
    pub opens_day: bool,
    /// As places in the library.
    pub clips: Vec<usize>,
}

/// The clips of the wall in the order they stand in.
#[derive(Clone, Debug, Default)]
pub struct Arranged {
    pub stretches: Vec<Stretch>,
    /// The group whose words stand on a clip's card, by the clip's place in the library.
    pub singles: HashMap<usize, usize>,
}

/// Something that takes one place in the stream.
struct Block {
    clips: Vec<usize>,
    /// Its newest clip.
    newest: usize,
    group: Option<usize>,
}

/// Puts the clips `order` of `shown`, the newest first, into the wall's order (module doc).
/// `day_of` says the local day of a clip.
pub fn arrange<E: Borrow<ClipEntry>>(
    (shown, order): (&[E], &[usize]),
    groups: &Groups,
    is_one_game: bool,
    day_of: impl Fn(usize) -> Day,
) -> Arranged {
    let of = |index: usize| {
        shown.get(index).and_then(|entry| groups.of.get(&entry.borrow().id)).copied()
    };
    let mut own: Vec<Vec<usize>> = vec![Vec::new(); groups.all.len()];
    let mut rest: Vec<usize> = Vec::new();
    for &index in order {
        match of(index).and_then(|(group, _)| own.get_mut(group)) {
            Some(clips) => clips.push(index),
            None => rest.push(index),
        }
    }
    let mut blocks = Vec::new();
    for (group, clips) in own.into_iter().enumerate().filter(|(_, clips)| !clips.is_empty()) {
        let sittings = if is_one_game { vec![clips] } else { sittings(shown, clips) };
        blocks.extend(sittings.into_iter().filter_map(|mut clips| {
            let newest = *clips.first()?;
            clips.sort_by_key(|&index| of(index).map(|(_, place)| place));
            Some(Block { clips, newest, group: Some(group) })
        }));
    }
    let loose = |index: usize| Block { clips: vec![index], newest: index, group: None };
    let mut arranged = Arranged::default();
    for block in blocks.iter().filter(|block| !is_headed(block, groups, is_one_game)) {
        arranged.singles.extend(block.group.map(|group| (block.newest, group)));
    }
    let has_heading = blocks.iter().any(|block| is_headed(block, groups, is_one_game));
    if is_one_game && has_heading {
        arranged.stretches = stretches(blocks, groups, true, &day_of);
        let rest = rest.into_iter().map(loose).collect();
        arranged.stretches.extend(stretches(rest, groups, false, &day_of));
        return arranged;
    }
    blocks.extend(rest.into_iter().map(loose));
    // A wall without a heading knows only clips: those of one moment stand as they always did.
    if has_heading {
        blocks.sort_by_cached_key(|block| {
            place_of(shown.get(block.newest).map(Borrow::borrow), groups, block)
        });
    } else {
        blocks.sort_by_key(|block| block.newest);
    }
    arranged.stretches = stretches(blocks, groups, false, &day_of);
    arranged
}

/// Where a block, whose newest clip is `entry`, stands among those of other games: the newest first,
/// then by game, add-on, key and clip.
fn place_of(
    entry: Option<&ClipEntry>,
    groups: &Groups,
    block: &Block,
) -> (Reverse<i64>, String, String, String, u128) {
    let at = entry.map_or(0, |entry| entry.sidecar.created.as_unix_millis());
    let id = entry.map_or(0, |entry| entry.id.as_u128());
    let game = || entry.map(|entry| entry.sidecar.game.as_str().to_owned()).unwrap_or_default();
    match block.group.and_then(|group| groups.all.get(group)) {
        Some(group) => {
            let (game, addon, key) = group.name();
            (Reverse(at), game.to_owned(), addon.to_owned(), key.to_owned(), id)
        }
        None => (Reverse(at), game(), String::new(), String::new(), id),
    }
}

/// Whether a heading stands over `block`: over two clips or more, and over a single one where the
/// add-on drew a heading of its own for its game's wall.
fn is_headed(block: &Block, groups: &Groups, is_one_game: bool) -> bool {
    let Some(group) = block.group.and_then(|group| groups.all.get(group)) else { return false };
    block.clips.len() > 1 || (is_one_game && group.own().heading.single_game_view.is_some())
}

/// `clips` of one group, the newest first, cut where two are further apart than [`SITTING`].
fn sittings<E: Borrow<ClipEntry>>(shown: &[E], clips: Vec<usize>) -> Vec<Vec<usize>> {
    let made = |entry: &ClipEntry| entry.sidecar.created.as_unix_millis();
    let at = |index: usize| shown.get(index).map(|entry| made(entry.borrow()));
    let mut cut: Vec<Vec<usize>> = Vec::new();
    let mut before = None;
    for index in clips {
        let now = at(index).unwrap_or_default();
        let is_near = before.is_some_and(|before: i64| before - now <= SITTING.as_millis());
        before = Some(now);
        match cut.last_mut() {
            Some(sitting) if is_near => sitting.push(index),
            _ => cut.push(vec![index]),
        }
    }
    cut
}

/// The blocks as stretches: single clips beside each other go together. `is_without_days` is the
/// add-on's own order, which no day's line cuts.
fn stretches(
    blocks: Vec<Block>,
    groups: &Groups,
    is_without_days: bool,
    day_of: &impl Fn(usize) -> Day,
) -> Vec<Stretch> {
    let mut done: Vec<Stretch> = Vec::new();
    // Where the last day began: a day without a group is one stretch under its line.
    let mut day_from = 0;
    let settle = |done: &mut Vec<Stretch>, from: usize| {
        if let [only] = done.get_mut(from..).unwrap_or_default()
            && only.over == Over::Nothing
            && only.opens_day
        {
            only.over = Over::Day;
        }
    };
    for block in blocks {
        let day = day_of(block.newest);
        let opens_day = !is_without_days && done.last().is_none_or(|last| last.day != day);
        if opens_day {
            settle(&mut done, day_from);
            day_from = done.len();
        }
        let group = block.group.filter(|_| is_headed(&block, groups, is_without_days));
        if let Some(group) = group {
            let days = (!is_without_days).then(|| both_days(&block.clips, day_of)).flatten();
            let over = Over::Group { group, days };
            done.push(Stretch { over, day, opens_day, clips: block.clips });
            continue;
        }
        match done.last_mut() {
            Some(last) if !opens_day && last.over == Over::Nothing => {
                last.clips.extend(block.clips);
            }
            _ => done.push(Stretch { over: Over::Nothing, day, opens_day, clips: block.clips }),
        }
    }
    settle(&mut done, day_from);
    done
}

/// "Thu to Fri" for clips of two days.
fn both_days(clips: &[usize], day_of: &impl Fn(usize) -> Day) -> Option<String> {
    let days = || clips.iter().map(|&index| day_of(index));
    let (first, last) = (days().min()?, days().max()?);
    (first != last).then(|| words::both_days(first, last))
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;
    use std::sync::Arc;

    use backspin_contract::clip::ClipId as Id;
    use backspin_contract::place::{Content, Contribution, Group, Heading, Place};
    use backspin_contract::view::Node;
    use bsp_model::clip::ClipKind;
    use bsp_model::time::WallTime;
    use bsp_store::library::ClipEntry;
    use ui_view::Added;

    use super::{Arranged, Groups, Over, arrange};
    use crate::logic::tests::{NEWEST_MS, clip};
    use crate::logic::words::Day;

    const LEAGUE: &str = "league-of-legends";

    /// The clip `id` of `game`, `minutes` before 21:30 on Friday the 6th.
    fn at(id: u128, game: &str, minutes: i64) -> ClipEntry {
        let mut entry = clip(id, game, ClipKind::Auto, &[]);
        entry.sidecar.created = WallTime::from_unix_millis(NEWEST_MS - minutes * 60_000);
        entry
    }

    fn group(key: &str, clips: &[u128]) -> Group {
        let heading = Heading { title: key.to_owned(), ..Heading::default() };
        let clips = clips.iter().map(|&id| Id(id)).collect();
        Group { key: key.to_owned(), clips, heading, ..Group::default() }
    }

    fn groups(of: &[(&str, &str, Vec<Group>)]) -> Groups {
        Groups::new(of.iter().map(|(addon, game, groups)| {
            let contribution = Contribution::new("wall", Place::Wall, "By match");
            let addon = (*addon).to_owned();
            let added = Added { addon: addon.clone(), addon_name: addon, stamp: 0, contribution };
            ((*game).into(), Rc::new(added), Arc::new(Content::Groups(groups.clone())))
        }))
    }

    /// The wall as text: a stretch each, `|` before one that opens its day, its heading and its
    /// clips.
    fn wall(shown: &[ClipEntry], groups: &Groups, is_one_game: bool) -> (Vec<String>, Arranged) {
        let order: Vec<usize> = (0..shown.len()).collect();
        let day_of = |index: usize| Day::of(shown[index].sidecar.created, 0);
        let arranged = arrange((shown, &order), groups, is_one_game, day_of);
        let said = arranged.stretches.iter().map(|stretch| {
            let clips = stretch.clips.iter().map(|&index| shown[index].id.as_u128());
            let clips = clips.map(|id| id.to_string()).collect::<Vec<_>>().join(" ");
            let over = match &stretch.over {
                Over::Day => "day".to_owned(),
                Over::Nothing => "-".to_owned(),
                Over::Group { group, days } => {
                    let days = days.as_ref().map(|days| format!(" ({days})")).unwrap_or_default();
                    format!("{}{days}", groups.all[*group].own().key)
                }
            };
            format!("{}{over}: {clips}", if stretch.opens_day { "|" } else { "" })
        });
        (said.collect(), arranged)
    }

    #[test]
    fn among_several_games_a_group_stands_at_its_newest_clip_and_a_single_one_has_no_heading() {
        // A match saved around a CS2 clip, one match with one clip, and yesterday without a group.
        let shown = [
            at(1, "cs2", 5),
            at(2, LEAGUE, 10),
            at(3, "cs2", 20),
            at(4, LEAGUE, 30),
            at(5, LEAGUE, 90),
            at(6, "cs2", 1500),
            at(7, "cs2", 1510),
        ];
        let made =
            groups(&[("league", LEAGUE, vec![group("late", &[4, 2]), group("early", &[5])])]);
        let (said, arranged) = wall(&shown, &made, false);
        assert_eq!(
            said,
            ["|-: 1", "late: 4 2", "-: 3 5", "|day: 6 7"],
            "the add-on's order inside"
        );
        assert_eq!(arranged.singles.get(&4), Some(&1), "the early match's words go onto its card");
        assert_eq!(arranged.singles.len(), 1);
        // The filter leaves one clip of the late match: no heading is left, and days are days.
        let (said, arranged) = wall(&shown[2..], &made, false);
        assert_eq!(said, ["|day: 3 4 5", "|day: 6 7"]);
        assert_eq!(arranged.singles.len(), 2);
    }

    #[test]
    fn a_group_over_midnight_stands_once_and_one_over_weeks_once_per_sitting() {
        // 21:30 on the 6th; the match began at 23:50 on the 5th and went on to 00:10.
        let shown = [
            at(1, "kovaaks", 10),
            at(2, "kovaaks", 20),
            at(3, LEAGUE, 1280),
            at(4, "cs2", 1290),
            at(5, LEAGUE, 1300),
            at(6, "kovaaks", 1400),
            at(7, "kovaaks", 1420),
        ];
        let made = groups(&[
            ("league", LEAGUE, vec![group("match", &[3, 5])]),
            ("kovaaks", "kovaaks", vec![group("1w6ts", &[1, 2, 6, 7])]),
        ]);
        let (said, _) = wall(&shown, &made, false);
        assert_eq!(
            said,
            ["|1w6ts: 1 2", "match (Thu to Fri): 3 5", "-: 4", "|1w6ts: 6 7"],
            "the scenario's evenings stay in their days"
        );
        let (said, _) = wall(&shown[..2], &made, true);
        assert_eq!(said, ["1w6ts: 1 2"]);
        let of_kovaaks: Vec<_> = [0, 1, 5, 6].map(|at| shown[at].clone()).into();
        let (said, _) = wall(&of_kovaaks, &made, true);
        assert_eq!(said, ["1w6ts: 1 2 6 7"], "whole on its game's own wall");
    }

    #[test]
    fn one_game_alone_stands_in_the_add_ons_order_and_the_rest_by_day() {
        let shown = [
            at(1, LEAGUE, 5),
            at(2, LEAGUE, 10),
            at(3, LEAGUE, 20),
            at(4, LEAGUE, 30),
            at(5, LEAGUE, 1500),
        ];
        let mut own = group("won", &[4]);
        let two = || vec![group("best", &[3, 2]), own.clone()];
        let (said, arranged) = wall(&shown, &groups(&[("league", LEAGUE, two())]), true);
        assert_eq!(said, ["best: 3 2", "-: 4", "|day: 1", "|day: 5"]);
        assert_eq!(arranged.singles.get(&3), Some(&1));
        // A heading the add-on drew itself stands over a single clip too, but not among others.
        own.heading.single_game_view = Some(Box::new(Node::default()));
        let two = vec![group("best", &[3, 2]), own];
        let made = groups(&[("league", LEAGUE, two)]);
        assert_eq!(wall(&shown, &made, true).0, ["best: 3 2", "won: 4", "|day: 1", "|day: 5"]);
        assert_eq!(wall(&shown, &made, false).0, ["|-: 1", "best: 3 2", "-: 4", "|day: 5"]);
    }

    #[test]
    fn clips_of_one_moment_stand_by_game_add_on_and_key() {
        let shown: Vec<_> =
            [(1, "z"), (2, LEAGUE), (3, "a"), (4, LEAGUE), (5, LEAGUE), (6, LEAGUE)]
                .map(|(id, game)| at(id, game, 5))
                .into();
        let made = vec![group("b", &[2, 4]), group("a", &[5, 6])];
        let (said, _) = wall(&shown, &groups(&[("league", LEAGUE, made)]), false);
        assert_eq!(said, ["|-: 3", "a: 5 6", "b: 2 4", "-: 1"]);
    }
}
