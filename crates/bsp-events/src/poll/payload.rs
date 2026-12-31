//! What a poll thread hands its sink: what one round of its game's API said, and the changes of
//! the API's reachability that the engine logs (module `thread`).

use bsp_integration::Said;
use bsp_model::game::GameId;
use bsp_model::time::Timestamp;

/// What a poll thread reports (module `thread`, States).
#[derive(Debug)]
pub enum PollUpdate {
    /// The API answered, for the first time since the poll started or since it went silent.
    Answering(GameId),
    /// The API stopped answering after it had answered: the match ended or the game closed.
    Silent(GameId),
    /// A round failed for another reason than an API that is not up (its certificate, its
    /// response); once until a round succeeds again.
    Failed(GameId, String),
    /// What the game's code says of one round, whose last body came at this time.
    Said(GameId, Said, Timestamp),
}

impl PollUpdate {
    /// The game whose API this came from.
    pub fn game(&self) -> &GameId {
        match self {
            Self::Answering(game)
            | Self::Silent(game)
            | Self::Failed(game, _)
            | Self::Said(game, ..) => game,
        }
    }
}
