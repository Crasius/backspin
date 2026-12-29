//! What games with matches share. A game says what it knows of a match, the kit does the rest:
//! its clips on the wall by match, a card line, a match history, names for the kills on the
//! timeline, and the word to other add-ons that a match began or ended.
//!
//! ```ignore
//! impl Addon for League {
//!     fn setup(app: &mut Setup<Self>) {
//!         kit_matches::install(app);
//!     }
//! }
//!
//! impl MatchGame for League {
//!     const GAME: &'static str = "league-of-legends";
//!     const SEARCH: Text = text!("page.search");      // Champion
//!     const EMPTY: Text = text!("page.empty");        // Play a match and it stands here ..
//! }
//!
//! // Whenever the game says something:
//! Matches::<League>::own().now(Match { who, kda, length, .. }, Detail { teams, kills });
//! ```
//!
//! Backspin itself knows nothing of matches; what stands here is a library like any other, and
//! an add-on of yours can use it too.
//!
//! **In every language.** A match is kept for good, on clips too, so what is kept of it (a mode,
//! the name of a number, a team, a run of kills) is in English ([`Text::in_english`]).
//! [`MatchGame::WORDS`] names those words, and the user reads them in their language.
//!
//! Other add-ons: a clip's match is [`match_of`]`(&clip)`, whatever its game, and [`MatchStarted`]
//! and [`MatchEnded`] are events to listen to.

mod known;
mod matches;
mod others;
mod page;
pub mod sample;
mod timeline;
mod wall;

use backspin::prelude::*;

pub use known::{
    Detail, InMatch, Kda, Kill, Match, MatchEnded, MatchStarted, Outcome, Part, Player, Standing,
    Stat, Team, Thing,
};
pub use matches::Matches;
pub use others::{clips_of, match_of, match_of_all, told, with_its_match};

/// The page of the match history, and what the pages of all games are one under: the user has one
/// entry "Matches" in the navigation, and picks the game on it.
pub(crate) const PAGE_ID: &str = "matches";

/// A game whose matches an add-on shows.
pub trait MatchGame: Addon {
    /// Backspin's word for the game: `league-of-legends`.
    const GAME: &'static str;
    /// What the search looks for: `Champion`.
    const SEARCH: Text;
    /// What stands on the page before the first match.
    const EMPTY: Text;
    /// Every word this game writes into its matches (crate doc, In every language).
    const WORDS: &'static [Text];

    /// Whether what the game says now, `silent` after the last word, is still of the match
    /// `last`. For a game with a clock of its own this is right as it is.
    fn goes_on(last: &Match, seen: &Match, silent: Span) -> bool {
        let is_same_start = (last.started - seen.started).millis().abs() <= mins(1).millis();
        // The clock stands still in a pause, which moves the start it gives.
        let counts_on = silent <= mins(1) && seen.length >= last.length;
        last.who == seen.who && (is_same_start || counts_on)
    }

    /// Gets the picture of a champion, an item, a map as PNG or JPEG; `None` when there is none.
    /// The kit asks once and keeps it. An error ends the round, and the next match tries again.
    #[expect(async_fn_in_trait, reason = "an add-on is one thread: nothing here is ever sent")]
    async fn picture(&self, _of: &Thing) -> Result<Option<Vec<u8>>> {
        Ok(None)
    }
}

/// Adds everything a game with matches has.
pub fn install<G: MatchGame>(app: &mut Setup<G>) {
    let own = Matches::<G>::own;
    app.wall(
        G::GAME,
        t!("wall.by_match"),
        move |_, clip| own().key(clip),
        move |_, clips| own().heading(clips),
    );
    app.wall_head(move |_, _| own().head()).id("last-match").game(G::GAME);
    app.card(move |_, clip| own().card(clip)).id("match-line").game(G::GAME);
    app.moments(move |_, clip| own().marks(clip)).id("kills").game(G::GAME);
    app.page(PAGE_ID, t!("page.title"), move |_| own().page())
        .icon(Icon::TROPHY)
        .group(Topic::Named(PAGE_ID.to_owned()))
        .when(move |_| own().has_matches());
    let entries = app.clip_entries(t!("wall.menu"), move |_, clips| own().clip_entries(clips));
    entries.game(G::GAME).group(Topic::About);

    app.may(Permission::Game, t!("may.game"));
    app.on(move |_: &G, saved: ClipSaved| own().clip_saved(saved));
    app.on(move |_: &G, ended: GameEnded| own().game_ended(ended));
    app.on(move |_: &G, _: Started| own().get_pictures());
}
