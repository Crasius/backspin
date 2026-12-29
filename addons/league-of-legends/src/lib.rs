//! League of Legends: clips by match with champion, result, score, queue, length and items; a
//! match history with both teams; who fell in each kill.
//!
//! - [`live`]: what the game itself says while it runs (Riot's documented Live Client Data API).
//! - [`client`]: what the League client adds after a match, only when the user wants it.
//! - [`pictures`]: champions and items from Riot's public picture server.
//! - [`sample`]: invented matches for a demo library.
//!
//! What the user sees of it is the library `kit-matches`.

pub mod client;
mod kept;
pub mod live;
pub mod pictures;
pub mod sample;

use std::cell::{Cell, RefCell};

use backspin::prelude::*;
use kit_matches::{MatchGame, Matches, Thing};

#[derive(Default)]
pub struct League {
    bodies: RefCell<live::Bodies>,
    pictures: pictures::Server,
    /// The client's matches that were read, so each is asked for once.
    read: Saved<client::Read>,
    is_reading: Cell<bool>,
}

#[derive(Settings)]
pub struct Prefs {
    #[setting(default = true)]
    pub pictures: bool,
    pub from_client: bool,
}

impl Addon for League {
    fn setup(app: &mut Setup<Self>) {
        app.settings::<Prefs>();
        kit_matches::install(app);
        kit_game::install(app, &game_league::GAME).seen(|own, seen| {
            own.said(seen.path, seen.body, seen.at);
        });
        app.on(Self::starts);
        app.on(Self::game_ended);
        app.on(Self::settings_changed);
        app.may_reach("ddragon.leagueoflegends.com", t!("may.pictures"));
        app.may_reach("127.0.0.1", t!("may.client"));
        app.may(Permission::Files(client::FOLDER.to_owned()), t!("may.files"));
    }
}

impl MatchGame for League {
    const GAME: &'static str = "league-of-legends";
    const PAGE: Text = text!("page.title");
    const SEARCH: Text = text!("page.search");
    const EMPTY: Text = text!("page.empty");
    const WORDS: &'static [Text] = kept::ALL;

    async fn picture(&self, of: &Thing) -> Result<Option<Vec<u8>>> {
        if !settings::<Prefs>().pictures {
            bail!("The user wants no pictures");
        }
        self.pictures.get(of).await
    }
}

impl League {
    /// One answer of the game's API: its path, its body, and when it came. An empty body says
    /// that the API went silent: the match is over, or the game was left.
    pub fn said(&self, path: &str, body: &[u8], at: Time) {
        let matches = Matches::<Self>::own();
        if body.is_empty() {
            self.bodies.take();
            return matches.gone();
        }
        if let Some((of, detail)) = self.bodies.borrow_mut().take(path, body, at) {
            matches.now(of, detail);
        }
    }

    async fn starts(&self, _: Started) {
        self.read_client().await;
    }

    async fn settings_changed(&self, _: SettingsChanged) {
        let prefs = settings::<Prefs>();
        if prefs.pictures {
            Matches::<Self>::own().get_pictures();
        }
        if prefs.from_client && !self.read_client().await {
            app::tell(t!("start_client"));
        }
    }

    /// The client lists a match some time after it ended and tells nobody when, so it is asked
    /// a few times, each later than the one before.
    async fn game_ended(&self, GameEnded(run): GameEnded) -> Result {
        if run.game != Self::GAME {
            return Ok(());
        }
        for wait in [10, 30, 60, 120] {
            if !settings::<Prefs>().from_client {
                break;
            }
            app::sleep(secs(wait)).await?;
            let had = self.read.read(client::Read::newest);
            self.read_client().await;
            if self.read.read(client::Read::newest) != had {
                break;
            }
        }
        Ok(())
    }

    /// Adds what the client knows; whether it answered. Without the client the matches stand as
    /// the game told them, which is no error.
    async fn read_client(&self) -> bool {
        if !settings::<Prefs>().from_client || self.is_reading.replace(true) {
            return true;
        }
        let result = client::matches(&self.read.get()).await;
        self.is_reading.set(false);
        match result {
            Ok(found) => {
                if !found.is_empty() {
                    self.read.update(|read| read.add(found.iter().map(|found| found.number)));
                    let found = found.into_iter().map(|found| (found.of, found.detail)).collect();
                    Matches::<Self>::own().learned(found);
                }
                true
            }
            Err(error) => {
                info(format!("The League client told no matches: {}", error.detail()));
                false
            }
        }
    }
}

backspin::export!(League);
