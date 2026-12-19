//! League of Legends: recorded as `League of Legends.exe` (the match; the client
//! `LeagueClientUx.exe` is not the game), auto clips through Riot's Live Client Data API, which
//! the recorder reads itself during a match (`docs/games.md`, League of Legends). The
//! payloads of its endpoints (module `payload`), the poll round that reads them (module `round`)
//! and the tracker that derives kills, assists, deaths and the match win (module
//! `tracker`). The event kinds it declares: module `events`.
//!
//! - **The address** is `https://127.0.0.1:2999` \[docs\]; nothing is installed.
//! - **The trust** is Riot's root for the game client's API, `riotgames.pem` next to this file,
//!   the certificate of the file Riot links (git stores its lines with LF; a test pins its
//!   SHA-256): a version 1 certificate, `LoL Game Engineering Certificate Authority`, RSA 2048,
//!   signed with SHA-1, valid 2013 to 2043 (`openssl x509 -text`). Why the client
//!   checks no name and no dates: `bsp-events` module `poll::verify`.
//! - **No Steam app:** Riot sells League itself, so it has no Steam art; its built-in art is a
//!   crop of Riot's own splash art.

pub mod events;
mod payload;
mod round;
mod tracker;

use bsp_integration::{Game, PollDef, PollTrackerDef, SourceAbout};
use bsp_model::game::GameSource;

pub use payload::{LeagueEvent, LeagueEventName, LeagueEvents, LeagueGameStats, LeagueSnapshot};
pub use round::LeagueRound;
pub use tracker::{LeagueTracker, MAX_PER_SNAPSHOT};

/// The tile's built-in picture: a crop of Riot's splash art of Ahri, 460 by 215.
pub const ART_HEADER: &[u8] = include_bytes!("../art/header.jpg");
/// The banner's built-in picture: a wider crop of the same splash, 1215 wide.
pub const ART_HERO: &[u8] = include_bytes!("../art/hero.jpg");
/// The credit of the built-in art: the notice Riot's "Legal Jibber Jabber" policy asks
/// a fan project that uses its assets to carry.
pub const ART_CREDIT: &str = "Backspin was created under Riot Games' \"Legal Jibber Jabber\" \
    policy using assets owned by Riot Games. Riot Games does not endorse or sponsor this project.";

/// League of Legends (crate doc).
pub const GAME: Game = Game {
    id: "league-of-legends",
    name: "League of Legends",
    executables: &["League of Legends.exe"],
    steam_app_id: None,
    modes: &[],
    rounds: false,
    round_ends: &[],
    auto_clip_facts: &[],
    about: &[SourceAbout {
        source: GameSource::LocalApiPoll,
        delivers: "Your kills, assists, deaths and wins",
        fires: &["kill", "assist", "death", "match_win"],
    }],
    hud_elements: &[],
    events: events::EVENTS,
    gsi: None,
    poll: Some(PollDef {
        port: 2999,
        root_pem: include_bytes!("riotgames.pem"),
        tracker: PollTrackerDef::of::<LeagueRound, LeagueTracker>(),
    }),
    stats: None,
    log: None,
    report: None,
    hud: None,
};

#[cfg(test)]
mod tests {
    use super::*;

    /// The SHA-256 of the certificate in the file Riot links (`openssl x509
    /// -fingerprint -sha256` on the downloaded file).
    const RIOT_ROOT_SHA256: [u8; 32] = [
        0xCA, 0x8C, 0x9D, 0x32, 0x5B, 0x4C, 0xDC, 0x46, 0x4C, 0x6C, 0x94, 0xA5, 0x85, 0xC8, 0x5E,
        0x91, 0xEC, 0x23, 0xD4, 0x0B, 0xA5, 0xBF, 0x3A, 0xE2, 0x82, 0x2B, 0x95, 0x1A, 0x4A, 0x50,
        0x4E, 0xA3,
    ];

    /// The shipped root is the certificate Riot publishes (crate doc, The trust).
    #[test]
    fn the_shipped_root_is_the_certificate_riot_publishes() {
        use rustls::pki_types::CertificateDer;
        use rustls::pki_types::pem::PemObject;

        let pem = GAME.poll.as_ref().unwrap().root_pem;
        let der = CertificateDer::from_pem_slice(pem).unwrap();
        let digest = ring::digest::digest(&ring::digest::SHA256, der.as_ref());
        assert_eq!(digest.as_ref(), RIOT_ROOT_SHA256);
    }
}
