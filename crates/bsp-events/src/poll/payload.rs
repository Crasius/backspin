//! What a poll thread hands its sink: one round's snapshot of its game's API, and the changes of
//! the API's reachability that the engine logs (module `thread`).

use bsp_integration::PollSnapshot;
use bsp_model::game::GameId;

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
    /// One round's data, of the game's own snapshot type (`bsp_integration::PollRound`).
    Snapshot(GameId, PollSnapshot),
}

impl PollUpdate {
    /// The game whose API this came from.
    pub fn game(&self) -> &GameId {
        match self {
            Self::Answering(game)
            | Self::Silent(game)
            | Self::Failed(game, _)
            | Self::Snapshot(game, _) => game,
        }
    }
}
