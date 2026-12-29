//! What every Game State Integration payload shares, and the routing of a body to its game.
//!
//! - **Envelope.** Every GSI game posts `provider` with its Steam `appid` and sends back the
//!   `auth` block of our config file. The listener reads these two first ([`read`]), checks the
//!   token and finds the game by its app id among the push games it serves. Only then does the
//!   body go on, to that game's code (`bsp_integration::GameAsk::Push`), which knows its shape: a
//!   body of a game we never configured is refused.

use bsp_integration::Game;
use serde::Deserialize;

/// The `auth` block of our config file, sent back with every payload.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct GsiAuth {
    pub token: Option<String>,
}

/// What a body turned out to be (module doc, Envelope).
#[derive(Debug)]
pub(crate) enum Body<'a> {
    /// The text a game we serve sent.
    Of(&'static Game, &'a str),
    /// Not our token, or none.
    WrongToken,
    /// Our token, but no app id of a game we serve.
    UnknownGame,
    /// Not JSON.
    Malformed,
}

#[derive(Deserialize)]
struct Envelope {
    provider: Option<Provider>,
    auth: Option<GsiAuth>,
}

#[derive(Deserialize)]
struct Provider {
    appid: Option<i64>,
}

/// Reads `body` for one of `games` (module doc).
pub(crate) fn read<'a>(body: &'a [u8], token: &str, games: &[&'static Game]) -> Body<'a> {
    let Ok(envelope) = serde_json::from_slice::<Envelope>(body) else { return Body::Malformed };
    let sent = envelope.auth.as_ref().and_then(|auth| auth.token.as_deref());
    if !token_matches(sent.unwrap_or_default(), token) {
        return Body::WrongToken;
    }
    let app_id = envelope.provider.and_then(|provider| provider.appid);
    let of_app = |game: &&&Game| app_id.is_some() && game.steam_app_id.map(i64::from) == app_id;
    let Some(game) = games.iter().find(of_app) else { return Body::UnknownGame };
    str::from_utf8(body).map_or(Body::Malformed, |body| Body::Of(game, body))
}

/// Compares in time independent of where the tokens differ.
fn token_matches(sent: &str, token: &str) -> bool {
    let same_len = sent.len() == token.len();
    let diff = sent.bytes().zip(token.bytes()).fold(0_u8, |acc, (a, b)| acc | (a ^ b));
    same_len && diff == 0
}
