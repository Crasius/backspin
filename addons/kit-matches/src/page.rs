//! The match history: every match in a list, and the one that is picked beside it.

use std::collections::HashMap;

use backspin::prelude::*;

use crate::known::{InMatch, Match, Outcome, Player};
use crate::wall::{join, result_chip};
use crate::{MatchGame, Matches, PAGE_ID};

/// What the page is looking at.
#[derive(Default)]
pub(crate) struct Looking {
    search: State<String>,
    /// The place in [`RESULTS`].
    result: State<usize>,
    mode: State<Option<String>>,
    pub(crate) open: State<Option<String>>,
}

/// The side of an item in a team's table, and what lies between two.
const ITEM: f32 = 20.0;
const ITEM_GAP: f32 = 4.0;

const RESULTS: [Text; 3] = [text!("page.all"), text!("page.won"), text!("page.lost")];

impl<G: MatchGame> Matches<G> {
    pub(crate) fn page(&self) -> View {
        let all = self.all();
        if all.is_empty() {
            return empty(Icon::TROPHY, t!("page.none"), G::EMPTY).into_view();
        }
        let clips = self.clips_of_matches();
        let shown: Vec<&Match> = all.iter().filter(|of| self.is_wanted(of)).collect();
        let open = self.look.open.get();
        // The picked one stays open while the list is narrowed; without one it is the newest.
        let picked = all.iter().find(|of| Some(&of.id) == open.as_ref());
        let picked = picked.or_else(|| shown.first().copied());
        let picked_id = picked.map(|of| of.id.clone());

        let rows = |at: usize| {
            shown.get(at).map(|of| {
                let count = clips.get(&of.id).map_or(0, Vec::len);
                self.row(of, count, picked_id.as_ref() == Some(&of.id))
            })
        };
        let matches: View = match shown.is_empty() {
            true => empty(Icon::MAGNIFYING_GLASS, t!("page.no_such"), t!("page.less"))
                .on_click(Self::show_all),
            false => list(shown.len(), 60.0, rows),
        };
        let beside = picked.map(|of| {
            let clips = clips.get(&of.id).cloned().unwrap_or_default();
            scroll(self.match_view(of, clips)).pad(Space::Medium).key(&of.id)
        });
        column((
            row((title(t!("page.title")), spacer(), small(summary(&shown)).muted())),
            self.filters(&all),
            split(0.42, matches, beside).grow(),
        ))
        .grow()
    }

    fn filters(&self, all: &[Match]) -> View {
        let modes = modes(all);
        let chosen = self.look.mode.get();
        let at = chosen.and_then(|own| modes.iter().position(|mode| *mode == own));
        let said = modes.iter().map(|mode| self.said(mode));
        let choices = std::iter::once(t!("page.all_modes")).chain(said);
        let by_mode = (modes.len() > 1).then(|| {
            select(choices, at.map_or(0, |at| at + 1))
                .hint(t!("page.mode"))
                .on_change(Self::pick_mode)
        });
        row((
            field(&self.look.search).placeholder(G::SEARCH.get()).width(240.0),
            segments(RESULTS, &self.look.result),
            by_mode,
        ))
    }

    /// One of the list. Name and result stay whole however narrow the list is: what gives way is
    /// the end of the quiet line, first the clips and then the time.
    fn row(&self, of: &Match, clips: usize, is_picked: bool) -> View {
        let count = match clips {
            0 => String::new(),
            count => t!("clips", count),
        };
        row((
            picture(self.face(&of.who)).size(36.0).round().hint(&of.who.name),
            column((
                row((label(&of.who.name).one_line().grow(), label(of.kda.to_string()).number())),
                row((
                    of.result().map(|result| small(result).tone(of.outcome.tone()).one_line()),
                    small(join([self.about(of), of.started.when(), count]))
                        .muted()
                        .one_line()
                        .grow(),
                ))
                .gap(Space::Small),
            ))
            .gap(Space::None)
            .grow(),
        ))
        .key(&of.id)
        .selected(is_picked)
        .on_click(Self::pick.with(of.id.clone()))
    }

    fn match_view(&self, of: &Match, clips: Vec<ClipId>) -> View {
        let detail = self.detail(&of.id);
        let everybody = || detail.teams.iter().flat_map(|team| &team.players);
        let most_items = everybody().map(|one| self.items_of(one).count()).max().unwrap_or(0);
        let numbers = of.stats.iter().map(|own| stat(own.shown(), self.said(&own.label)));
        let numbers: Vec<View> =
            std::iter::once(stat(of.kda, "K / D / A")).chain(numbers).collect();
        let teams: Vec<View> = detail
            .teams
            .iter()
            .map(|team| {
                let players = team.players.iter().map(|player| self.player(player, most_items));
                section(self.said(&team.name), column(players.collect::<Vec<_>>()).gap(Space::None))
            })
            .collect();
        let clips = match clips.is_empty() {
            true => small(t!("page.no_clips")).muted(),
            false => clip_grid(clips),
        };
        column((
            row((
                picture(self.face(&of.who)).size(56.0).round().hint(&of.who.name),
                column((
                    row((title(&of.who.name).one_line(), result_chip(of))).gap(Space::Small),
                    text(join([self.about(of), of.started.when()])).muted(),
                ))
                .gap(Space::None),
                spacer(),
                button("")
                    .icon(Icon::COPY)
                    .quiet()
                    .hint(t!("wall.copy"))
                    .on_click(Self::copy.with(of.id.clone())),
            )),
            row(numbers).gap(Space::Large),
            self.build(of),
            section(t!("page.clips"), clips),
            teams,
        ))
        .gap(Space::Large)
    }

    /// The items by their pictures, or by their names where there are none.
    fn build(&self, of: &Match) -> Option<View> {
        if of.items.is_empty() {
            return None;
        }
        let pictures: Vec<View> = of
            .items
            .iter()
            .filter_map(|item| Some(picture(self.picture(item)?).size(36.0).hint(&item.name)))
            .collect();
        Some(if pictures.is_empty() {
            let names: Vec<&str> = of.items.iter().map(|item| item.name.as_str()).collect();
            small(names.join(", ")).muted()
        } else {
            row(pictures).gap(Space::Tiny)
        })
    }

    /// The items a player had, those with a picture.
    fn items_of(&self, player: &Player) -> impl Iterator<Item = View> {
        let items = player.items.iter();
        items.filter_map(|item| Some(picture(self.picture(item)?).size(ITEM).hint(&item.name)))
    }

    /// One of a team, with room for as many items as anybody had, so the numbers stand below
    /// each other.
    fn player(&self, player: &Player, most_items: usize) -> View {
        let name = label(&player.name).one_line();
        row((
            picture(self.face(&player.who)).size(28.0).round().hint(&player.who.name),
            column((
                if player.is_user { name.strong() } else { name },
                small(&player.who.name).muted().one_line(),
            ))
            .gap(Space::None)
            .grow(),
            text(player.kda.to_string()).number().width(64.0),
            small(&player.line).muted().number().width(56.0),
            (most_items > 0).then(|| {
                let room = f32::from(u8::try_from(most_items).unwrap_or(u8::MAX))
                    * (ITEM + ITEM_GAP)
                    - ITEM_GAP;
                row(self.items_of(player).collect::<Vec<_>>()).gap(Space::Tiny).width(room)
            }),
        ))
        .pad(Space::Tiny)
        .selected(player.is_user)
    }

    /// The clips of each match, the newest first.
    fn clips_of_matches(&self) -> HashMap<String, Vec<ClipId>> {
        let mut found: HashMap<String, Vec<ClipId>> = HashMap::new();
        for clip in clips::find().game(G::GAME).with_fact::<InMatch>().all() {
            if let Some(id) = self.key(&clip) {
                found.entry(id).or_default().push(clip.id);
            }
        }
        found
    }

    fn is_wanted(&self, of: &Match) -> bool {
        let fits = match self.look.result.get() {
            1 => of.outcome.won(),
            2 => of.outcome.lost(),
            _ => true,
        };
        let is_mode = self.look.mode.read(|mode| mode.as_ref().is_none_or(|own| *own == of.mode));
        let said = || {
            let (mode, result) = (self.said(&of.mode), of.result().unwrap_or_default());
            format!("{} {mode} {result}", of.who.name)
        };
        fits && is_mode
            && self.look.search.read(|search| {
                let said = said().to_lowercase();
                search.to_lowercase().split_whitespace().all(|word| said.contains(word))
            })
    }

    // What the user does.

    /// Opens the page at a match, whatever it was narrowed to.
    pub fn open(&self, id: String) {
        self.show_all();
        self.pick(id);
        app::open_page(PAGE_ID);
    }

    pub(crate) fn open_page(&self) {
        app::open_page(PAGE_ID);
    }

    fn pick(&self, id: String) {
        self.look.open.set(Some(id));
        self.get_pictures();
    }

    fn pick_mode(&self, at: usize) {
        let modes = modes(&self.all());
        self.look.mode.set(at.checked_sub(1).and_then(|at| modes.get(at).cloned()));
    }

    fn show_all(&self) {
        self.look.search.set(String::new());
        self.look.result.set(0);
        self.look.mode.set(None);
    }

    pub(crate) fn copy(&self, id: String) {
        if let Some(of) = self.all().into_iter().find(|of| of.id == id) {
            app::copy(join([of.in_one_line(), self.about(&of)]));
            app::tell(t!("wall.copied"));
        }
    }
}

/// The modes that were played, in their order.
fn modes(all: &[Match]) -> Vec<String> {
    let mut modes: Vec<String> =
        all.iter().map(|of| of.mode.clone()).filter(|mode| !mode.is_empty()).collect();
    modes.sort();
    modes.dedup();
    modes
}

/// `34 matches · 58 % won`: a match nobody decided counts for neither side.
fn summary(shown: &[&Match]) -> String {
    let count = |is: fn(Outcome) -> bool| shown.iter().filter(|of| is(of.outcome)).count();
    let (won, lost) = (count(Outcome::won), count(Outcome::lost));
    let matches = t!("page.count", count = shown.len());
    let share = (won + lost > 0).then(|| {
        let share = (won * 200 / (won + lost)).div_ceil(2);
        t!("page.share", share)
    });
    join([matches, share.unwrap_or_default()])
}
