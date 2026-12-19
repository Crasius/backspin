//! What every Game State Integration payload shares, and the routing of a body to its game.
//!
//! - **Envelope.** Every GSI game posts `provider` with its Steam `appid` and sends back the
//!   `auth` block of our config file. The listener reads these two first ([`read`]), checks the
//!   token, finds the game by its app id among the push games it serves, and only then parses the
//!   body as that game's payload (`bsp_integration::GsiTrackerDef::parse`): a body of a game we
//!   never configured is refused without knowing its shape.
//! - **Two parses.** The envelope and the game's payload are read from the same bytes one after
//!   the other. Bodies are a few KB at most ten times a second per game, so the second pass costs
//!   nothing worth a shared tree of `serde_json::Value`s, which would allocate per node.

use bsp_integration::{Game, GsiPayload};
use serde::Deserialize;

/// The `auth` block of our config file, sent back with every payload.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct GsiAuth {
    pub token: Option<String>,
}

/// What a body turned out to be (module doc, Envelope).
#[derive(Debug)]
pub(crate) enum Body {
    Payload(GsiPayload),
    /// Not our token, or none.
    WrongToken,
    /// Our token, but no app id of a game we serve.
    UnknownGame,
    /// Not JSON, or not the shape of the game's payload.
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
pub(crate) fn read(body: &[u8], token: &str, games: &[&'static Game]) -> Body {
    let Ok(envelope) = serde_json::from_slice::<Envelope>(body) else { return Body::Malformed };
    let sent = envelope.auth.as_ref().and_then(|auth| auth.token.as_deref());
    if !token_matches(sent.unwrap_or_default(), token) {
        return Body::WrongToken;
    }
    let app_id = envelope.provider.and_then(|provider| provider.appid);
    let of_app = |game: &&&Game| app_id.is_some() && game.steam_app_id.map(i64::from) == app_id;
    let Some((game, gsi)) =
        games.iter().find(of_app).and_then(|game| game.gsi.as_ref().map(|gsi| (game, gsi)))
    else {
        return Body::UnknownGame;
    };
    gsi.tracker.parse(game.game_id(), body).map_or(Body::Malformed, Body::Payload)
}

/// Compares in time independent of where the tokens differ.
fn token_matches(sent: &str, token: &str) -> bool {
    let same_len = sent.len() == token.len();
    let diff = sent.bytes().zip(token.bytes()).fold(0_u8, |acc, (a, b)| acc | (a ^ b));
    same_len && diff == 0
}
