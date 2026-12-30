//! VALORANT's match report (`GameSource::MatchReport`): after a match the
//! recorder asks Riot for the match's details with the session of the user's Riot Client and
//! cuts that match's auto clips from the held replay buffer. This module brings the steps and
//! the data; the machinery (`bsp_events::report`) does every read and every request, and checks
//! each before anything is opened.
//!
//! - **The steps of one attempt** ([`RiotFetch`]), as the community's API docs describe them
//!   \[docs, community: valapidocs.techchrism.me, "GET Entitlements Token" and "GET Match
//!   Details"\]:
//!   1. The Riot Client's lockfile, `%LOCALAPPDATA%\Riot Games\Riot Client\Config\lockfile`,
//!      `name:pid:port:password:protocol`. It exists while the client runs; without it the
//!      attempt fails as "The Riot Client is not running".
//!   2. `GET https://127.0.0.1:<port>/entitlements/v1/token` with `Authorization: Basic
//!      base64("riot:<password>")`: the access token, the entitlement token and `subject`, the
//!      player's id.
//!   3. `GET https://<pd host>/match-details/v1/matches/<id>` with `Authorization: Bearer
//!      <access token>`, `X-Riot-Entitlements-JWT`, `X-Riot-ClientVersion` (the log's `CI server
//!      version`, as it stands there: VALORANT-rank-yoinker's `requestsV.py` sends it so
//!      \[docs, community\]) and `X-Riot-ClientPlatform` ([`CLIENT_PLATFORM`]).
//!      The host and the id come from the game's log (`crate::log::RiotMatch`); a host that is
//!      not one of [`HOSTS`] is not asked.
//!   4. The answer: 200 is read (module `parse`), 404 is not there yet, 429 asks to wait for its
//!      `Retry-After`, 401 and 403 refuse the session; anything else fails the attempt.
//! - **Credentials.** The lockfile's password, the Basic credentials and both tokens go into a
//!   `Secret` the moment they are read and into a request header and nowhere else. The player's
//!   id is held for the parse. No error text names any of them, nor the host, the id or a body.
//! - **Where they are.** This code runs in the VALORANT add-on's sandbox, the requests are the
//!   recorder's. So during one attempt the lockfile's text, the token answer and the headers are
//!   in the recorder's memory, in the add-on host's and in the sandbox's, and pass between them
//!   over the recorder's line to the host, a pipe only this user's programs can open
//!   (`bsp_ipc`). The attempt's end drops them all (Riot answered, or a time limit of
//!   `bsp_events::report` passed), and the next attempt reads them anew. The freed memory is not
//!   overwritten: it goes with the process or the sandbox. No message of the line prints what it carries (`backspin_contract::Blob`,
//!   `bsp_integration::GameAsk`, `GameAnswer`), no part of it is written to a file, a log or the
//!   settings, and the add-on may read no file and reach no host.
//! - **The hosts** ([`HOSTS`]): one `pd` host per shard the docs list, `na` (which also serves
//!   LATAM and BR), `pbe`, `eu`, `ap` and `kr` \[docs, community, "GET Match Details", URL
//!   Parameters\].
//! - **The loopback root** ([`RIOT_ROOT`]): Riot's root for the game client's local API, the
//!   certificate League's integration pins (`game_league`, The trust), from Riot's developer
//!   docs \[docs: developer.riotgames.com, "Game Client API", riotgames.pem\]. That the Riot
//!   Client's own local API chains to it is not checked against a running Riot Client. If it does
//!   not, the attempt fails with "The
//!   local API's certificate is not the pinned one" and the recorder's log names rustls' reason
//!   (`bsp_events::report::io`, A pinned root that does not fit).
//! - **Numbers** (our own): a match is held for [`HOLDS`]; the lag between the report's moment of
//!   a round's end and the log's line for it is 0 until a real match measures it
//!   (the recorder logs each anchor's residual).
#![warn(clippy::indexing_slicing)]

mod parse;
#[cfg(test)]
mod parse_tests;
#[cfg(test)]
mod tests;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use bsp_i18n::{Text, t, text};
use bsp_integration::{
    HeaderValue, MatchReport, ReportDef, ReportError, ReportFetch, ReportIo, ReportRoot, Secret,
};
use bsp_model::time::TimeSpan;
use serde::Deserialize;

pub use self::parse::read_match;
use crate::log::RiotMatch;

/// The `pd` hosts of the shards the docs list (module doc, The hosts).
pub const HOSTS: &[&str] = &[
    "pd.na.a.pvp.net",
    "pd.pbe.a.pvp.net",
    "pd.eu.a.pvp.net",
    "pd.ap.a.pvp.net",
    "pd.kr.a.pvp.net",
];

/// Riot's root for the game client's local API (module doc, The loopback root).
pub const RIOT_ROOT: &str = include_str!("riotgames.pem");

/// The match length the replay buffer holds while the report runs: our own, above a long
/// competitive match with overtime.
pub const HOLDS: TimeSpan = TimeSpan::from_secs(75 * 60);

/// The value of `X-Riot-ClientPlatform` the docs give as one that works: base64 of
/// `{"platformType": "PC", "platformOS": "Windows", "platformOSVersion":
/// "10.0.19042.1.256.64bit", "platformChipset": "Unknown"}` \[docs, community, "GET Match
/// Details", Other Variables\].
pub const CLIENT_PLATFORM: &str = "ew0KCSJwbGF0Zm9ybVR5cGUiOiAiUEMiLA0KCSJwbGF0Zm9ybU9TIjogIldpbm\
    Rvd3MiLA0KCSJwbGF0Zm9ybU9TVmVyc2lvbiI6ICIxMC4wLjE5MDQyLjEuMjU2LjY0Yml0IiwNCgkicGxhdGZvcm1D\
    aGlwc2V0IjogIlVua25vd24iDQp9";

/// The lockfile's place below `%LOCALAPPDATA%` (module doc, step 1).
pub const LOCKFILE: &[&str] = &["Riot Games", "Riot Client", "Config", "lockfile"];

/// The local API's path that hands out the tokens (module doc, step 2).
const TOKEN_PATH: &str = "/entitlements/v1/token";

/// VALORANT's match report (module doc).
pub const REPORT: ReportDef = ReportDef {
    provider: "Riot",
    hosts: HOSTS,
    file: LOCKFILE,
    loopback_root: Some(RIOT_ROOT),
    // Off: VALORANT's auto clips come live from the screen.
    on_by_default: false,
    holds: HOLDS,
    anchor_lag: TimeSpan::ZERO,
};

const NOT_RUNNING: Text = text!("riot.not_running");
const CLIENT_UNREAD: Text = text!("riot.client_unread");

/// One attempt to read a finished match's details (module doc, The steps of one attempt).
pub struct RiotFetch;

impl ReportFetch for RiotFetch {
    type Query = RiotMatch;

    fn fetch(io: &mut dyn ReportIo, of: &RiotMatch) -> Result<MatchReport, ReportError> {
        let (host, path) = request_of(of)?;
        let lockfile =
            io.read_file(ReportRoot::LocalAppData, LOCKFILE).map_err(|error| match error {
                ReportError::Failed(_) => ReportError::Failed(NOT_RUNNING.get().to_owned()),
                other => other,
            })?;
        let login = lockfile_login(&lockfile);
        drop(lockfile);
        let (port, basic) = login?;
        let tokens = io.loopback_get(port, TOKEN_PATH, ("Authorization", &basic))?;
        drop(basic);
        let session = Session::read(&tokens)?;
        drop(tokens);
        let bearer = Secret::new(format!("Bearer {}", session.access.expose()));
        let headers = [
            ("Authorization", HeaderValue::Secret(&bearer)),
            ("X-Riot-Entitlements-JWT", HeaderValue::Secret(&session.entitlement)),
            ("X-Riot-ClientVersion", HeaderValue::Plain(&of.client_version)),
            ("X-Riot-ClientPlatform", HeaderValue::Plain(CLIENT_PLATFORM)),
        ];
        let answer = io.get(host, &path, &headers)?;
        match answer.status {
            200 => read_match(&answer.body, &session.owner),
            404 => Err(ReportError::NotYet),
            429 => Err(ReportError::Busy(answer.retry_after)),
            401 | 403 => Err(ReportError::Denied),
            _ => Err(ReportError::Failed(t!("riot.refused").to_owned())),
        }
    }
}

/// The declared host and the path that serve the match `of` names (module doc, step 3).
fn request_of(of: &RiotMatch) -> Result<(&'static str, String), ReportError> {
    let host = HOSTS
        .iter()
        .copied()
        .find(|host| *host == of.pd_host)
        .ok_or_else(|| ReportError::Failed(t!("riot.region").into()))?;
    let hex = |c: char| c.is_ascii_digit() || ('a'..='f').contains(&c) || c == '-';
    if of.id.len() != 36 || !of.id.chars().all(hex) {
        return Err(ReportError::Failed(t!("riot.not_described").to_owned()));
    }
    Ok((host, format!("/match-details/v1/matches/{}", of.id)))
}

/// The local API's port and its Basic credentials from the lockfile's text `text` (module doc,
/// step 1).
fn lockfile_login(text: &str) -> Result<(u16, Secret), ReportError> {
    let broken = || ReportError::Failed(t!("riot.lockfile_unread").to_owned());
    let parts: Vec<&str> = text.trim().split(':').collect();
    let [_name, _pid, port, password, protocol] = parts.as_slice() else { return Err(broken()) };
    let port = port.parse::<u16>().ok().filter(|port| *port > 0).ok_or_else(broken)?;
    if password.is_empty() || *protocol != "https" {
        return Err(broken());
    }
    let basic = Secret::new(format!("Basic {}", BASE64.encode(format!("riot:{password}"))));
    Ok((port, basic))
}

/// What the local API hands out for one attempt (module doc, Credentials).
struct Session {
    access: Secret,
    entitlement: Secret,
    /// The player's id, the `subject` of the answer.
    owner: String,
}

impl Session {
    fn read(body: &[u8]) -> Result<Self, ReportError> {
        /// The answer of `/entitlements/v1/token` \[docs, community\]; no `Debug`, so no token
        /// can be printed.
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Tokens {
            access_token: String,
            token: String,
            subject: String,
        }
        let unread = || ReportError::Failed(CLIENT_UNREAD.get().to_owned());
        let tokens: Tokens = serde_json::from_slice(body).map_err(|_| unread())?;
        let filled = [&tokens.access_token, &tokens.token, &tokens.subject];
        if filled.iter().any(|text| text.is_empty()) {
            return Err(unread());
        }
        Ok(Self {
            access: Secret::new(tokens.access_token),
            entitlement: Secret::new(tokens.token),
            owner: tokens.subject,
        })
    }
}
