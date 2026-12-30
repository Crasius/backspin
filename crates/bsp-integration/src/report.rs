//! A game's match report (`GameSource::MatchReport`): the game's publisher states the
//! player's moments of a match after it ended, and the recorder cuts that match's auto clips
//! then from the replay buffer.
//!
//! - **The game brings data and pure code** ([`ReportDef`]): who answers, the only hosts its
//!   fetch may reach, the only file it may read, the root of its loopback API, how long a match
//!   its replay buffer must hold, and the fetch ([`ReportFetch`]): the game's steps over an I/O
//!   the machinery implements ([`ReportIo`]; `bsp_events::report`). The game's crate opens no
//!   socket, no file and no thread (repo-lint RL005), so its fetch tests with an I/O of the
//!   test's own.
//! - **What a fetch is handed** ([`ReportFetch::Query`]): what the game's live source knows of
//!   the finished match (its log's [`crate::LogQuery`]: the match's id, the host that serves
//!   it). A query of another type fails the attempt.
//! - **A fetch is run again for each step.** A game's code cannot wait (it runs in an add-on), so
//!   the machinery hands a fetch the answers it has; the first call without one ends the run,
//!   is made, and the fetch runs again with it (`crate::GameAsk`). A fetch returns at its first
//!   error, so what it does must follow from its query and the answers alone.
//! - **One attempt, every step.** The machinery calls the fetch once per attempt and decides
//!   the next by its error ([`ReportError`]): a report that is not there yet is tried again
//!   later, refused credentials once more at once, a busy provider after a wait. Each attempt
//!   runs every step again, so no credential outlives its attempt.
//! - **Credentials** ([`Secret`]) have no `Debug`, no `Display`, no `Clone` and no serde: they
//!   exist for one attempt, go into a request header (`crate::Reach`, which prints nothing of
//!   it) and nowhere else. No error text holds one,
//!   nor a URL, an id or a body ([`ReportError::Failed`] is in the user's words).
//! - **Only the player's own moments leave the game's crate** ([`MatchReport`]). Its parser
//!   reads the whole answer and keeps the player's events, one time per round it can time for
//!   the anchors, and the match's facts; no other player's id, name or moment.
//! - **The report's clock.** Every time is a span since the report's own zero. The machinery
//!   places it on the engine's clock by the moments the game's live source also timed
//!   ([`ReportAnchor`]), which the game chooses: the rounds whose end the report can time, and
//!   the match's end when the report states its length. An event that names its round is
//!   grouped by that number, never by its time, so an alignment error cannot move a kill into
//!   another round.

use std::fmt;

use bsp_i18n::t;
use bsp_model::clip::Facet;
use bsp_model::event::{EventDef, find};
use bsp_model::kept::{self, Str};
use bsp_model::time::{TimeSpan, WallTime};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::LogQuery;

/// A game's match report (module doc).
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct ReportDef {
    /// Who answers, in the settings' words: "Riot".
    #[serde(deserialize_with = "kept::text")]
    pub provider: Str,
    /// The only hosts its fetch may reach past this machine: exact DNS names, lowercase.
    #[serde(deserialize_with = "kept::texts")]
    pub hosts: &'static [Str],
    /// The only file its fetch may read, below the user's `AppData\Local`, one name per entry;
    /// empty for a fetch that reads none.
    #[serde(default, deserialize_with = "kept::texts", skip_serializing_if = "<[Str]>::is_empty")]
    pub file: &'static [Str],
    /// The one root its provider's loopback API chains to (PEM); `None` for a fetch without a
    /// loopback step.
    #[serde(default, deserialize_with = "kept::maybe_text")]
    pub loopback_root: Option<Str>,
    /// Whether the report runs while the user has not switched it
    /// (`IntegrationSettings::report_on`): the game's own default.
    pub on_by_default: bool,
    /// How long a match its replay buffer must hold (our own number per game).
    pub holds: TimeSpan,
    /// How long after an anchor's moment the game's live source sees it (a constant of the
    /// game, measured).
    pub anchor_lag: TimeSpan,
}

/// One attempt to read a match's report: the game's steps over the machinery's I/O (module
/// doc, One attempt, every step).
pub trait ReportFetch: 'static {
    /// What the game's live source hands over for a finished match.
    type Query: DeserializeOwned;

    fn fetch(io: &mut dyn ReportIo, of: &Self::Query) -> Result<MatchReport, ReportError>;
}

/// A game's fetch, erased.
#[derive(Clone, Copy, Debug)]
pub struct ReportFetchDef {
    fetch: fn(&mut dyn ReportIo, &LogQuery) -> Result<MatchReport, ReportError>,
}

impl ReportFetchDef {
    pub const fn of<F: ReportFetch>() -> Self {
        Self { fetch: fetch::<F> }
    }

    /// One attempt for the match `query` describes; a query of another type than the fetch's
    /// is [`ReportError::Failed`].
    pub fn fetch(
        self,
        io: &mut dyn ReportIo,
        query: &LogQuery,
    ) -> Result<MatchReport, ReportError> {
        (self.fetch)(io, query)
    }
}

fn fetch<F: ReportFetch>(
    io: &mut dyn ReportIo,
    query: &LogQuery,
) -> Result<MatchReport, ReportError> {
    let query = query
        .get::<F::Query>()
        .ok_or_else(|| ReportError::Failed(t!("report.not_described").to_owned()))?;
    F::fetch(io, &query)
}

/// The machinery as a fetch sees it. Every call is checked before anything is opened
/// (`bsp_events::report::io`).
pub trait ReportIo {
    /// The text of the file `path` (one name per folder, then the file's) below `root`, read
    /// shared, at most 64 KiB.
    fn read_file(&mut self, root: ReportRoot, path: &[&str]) -> Result<String, ReportError>;

    /// The body of a GET on `127.0.0.1:port` over TLS, with one header; only a status 200
    /// returns one.
    fn loopback_get(
        &mut self,
        port: u16,
        path: &str,
        header: (&str, &Secret),
    ) -> Result<Vec<u8>, ReportError>;

    /// A GET over HTTPS on `host`, which must be one of [`ReportDef::hosts`]; the answer with
    /// whatever status it has.
    fn get(
        &mut self,
        host: &str,
        path: &str,
        headers: &[(&str, HeaderValue<'_>)],
    ) -> Result<Answer, ReportError>;
}

/// The folder a file of a fetch lies below.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReportRoot {
    /// The user's `AppData\Local`.
    LocalAppData,
}

/// A request header's value: plain, or a credential.
pub enum HeaderValue<'a> {
    Plain(&'a str),
    Secret(&'a Secret),
}

impl HeaderValue<'_> {
    /// The value as it goes on the wire.
    pub fn text(&self) -> &str {
        match self {
            Self::Plain(text) => text,
            Self::Secret(secret) => secret.expose(),
        }
    }
}

/// An HTTPS answer.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    pub status: u16,
    /// The seconds its `Retry-After` header names.
    pub retry_after: Option<u32>,
    #[serde(with = "bytes")]
    pub body: Vec<u8>,
}

/// A body as one block of bytes and not as a list of numbers.
mod bytes {
    use std::fmt;

    use serde::de::{Error, Visitor};
    use serde::{Deserializer, Serializer};

    pub(super) fn serialize<S: Serializer>(bytes: &[u8], to: S) -> Result<S::Ok, S::Error> {
        to.serialize_bytes(bytes)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<u8>, D::Error> {
        struct Read;
        impl Visitor<'_> for Read {
            type Value = Vec<u8>;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("bytes")
            }
            fn visit_bytes<E: Error>(self, bytes: &[u8]) -> Result<Vec<u8>, E> {
                Ok(bytes.to_vec())
            }
            fn visit_byte_buf<E: Error>(self, bytes: Vec<u8>) -> Result<Vec<u8>, E> {
                Ok(bytes)
            }
        }
        from.deserialize_byte_buf(Read)
    }
}

impl fmt::Debug for Answer {
    /// Names no content: a body holds other players' moments.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Answer")
            .field("status", &self.status)
            .field("retry_after", &self.retry_after)
            .field("bytes", &self.body.len())
            .finish()
    }
}

/// A credential of the provider held for one attempt (module doc, Credentials).
pub struct Secret(String);

impl Secret {
    pub fn new(secret: String) -> Self {
        Self(secret)
    }

    /// The credential itself, for a request header.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

/// Why an attempt returned no report (module doc, One attempt, every step).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReportError {
    /// The report does not exist yet: try again later.
    NotYet,
    /// The provider refused the credentials: one new attempt at once.
    Denied,
    /// The provider asked to wait, for this many seconds when it said so.
    Busy(Option<u32>),
    /// Final, in the user's words, without a secret, an id or a URL: "The Riot Client is not
    /// running".
    Failed(String),
}

/// What the publisher states of one match, on the report's own clock (module doc). `K` names an
/// event's kind: the game's definition, or its id while the report is on its way.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MatchReport<K = &'static EventDef> {
    pub events: Vec<ReportEvent<K>>,
    pub anchors: Vec<ReportAnchor>,
    /// The report clock's zero on the wall clock, when the report states one.
    pub zero_wall: Option<WallTime>,
    /// Facts of the match for the clips' facets (the queue).
    pub facets: Vec<Facet>,
}

impl<K> Default for MatchReport<K> {
    fn default() -> Self {
        Self { events: Vec::new(), anchors: Vec::new(), zero_wall: None, facets: Vec::new() }
    }
}

impl MatchReport {
    /// The report with its kinds by their ids.
    pub fn sent(self) -> MatchReport<String> {
        self.map(|kind| Some(kind.id.to_owned()))
    }
}

impl MatchReport<String> {
    /// The report with its kinds as the game declares them; an event of any other is left out.
    pub fn received(self, kinds: &[&'static EventDef]) -> MatchReport {
        self.map(|id| find(kinds, &id))
    }
}

impl<K> MatchReport<K> {
    fn map<L>(self, name: impl Fn(K) -> Option<L>) -> MatchReport<L> {
        let Self { events, anchors, zero_wall, facets } = self;
        let named = |event: ReportEvent<K>| {
            let ReportEvent { kind, at, round, value } = event;
            Some(ReportEvent { kind: name(kind)?, at, round, value })
        };
        let events = events.into_iter().filter_map(named).collect();
        MatchReport { events, anchors, zero_wall, facets }
    }
}

/// One moment of the player's in a report.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportEvent<K = &'static EventDef> {
    /// A kind the game declares (`crate::Game::events`).
    pub kind: K,
    /// Since the report's zero; `None` for a fact of a round without a time of its own (a
    /// ceremony): it is placed at the live source's end of that round.
    pub at: Option<TimeSpan>,
    /// The game's number of the round it belongs to.
    pub round: Option<u32>,
    /// What the event counts (`bsp_model::event::Event::value`); 0 for a kind without one.
    pub value: u32,
}

/// A moment the game's live source also timed (module doc, The report's clock).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportAnchor {
    pub moment: MatchMoment,
    /// Since the report's zero.
    pub at: TimeSpan,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MatchMoment {
    /// The end of the round of this number.
    RoundEnd(u32),
    MatchEnd,
}

#[cfg(test)]
mod tests {
    use bsp_model::event::BOOKMARK;

    use super::*;

    static KILL: EventDef = EventDef { id: "kill", ..BOOKMARK };

    /// The test game's query.
    #[derive(Serialize, Deserialize)]
    struct Named;

    /// Returns one report.
    struct Steps;

    impl ReportFetch for Steps {
        type Query = Named;

        fn fetch(_: &mut dyn ReportIo, _: &Named) -> Result<MatchReport, ReportError> {
            Ok(MatchReport {
                events: vec![ReportEvent {
                    kind: &KILL,
                    at: Some(TimeSpan::from_secs(3)),
                    round: Some(1),
                    value: 0,
                }],
                ..MatchReport::default()
            })
        }
    }

    /// An I/O that answers nothing: [`Steps`] asks it for nothing.
    struct NoIo;

    impl ReportIo for NoIo {
        fn read_file(&mut self, _: ReportRoot, _: &[&str]) -> Result<String, ReportError> {
            Err(ReportError::NotYet)
        }

        fn loopback_get(
            &mut self,
            _: u16,
            _: &str,
            _: (&str, &Secret),
        ) -> Result<Vec<u8>, ReportError> {
            Err(ReportError::NotYet)
        }

        fn get(
            &mut self,
            _: &str,
            _: &str,
            _: &[(&str, HeaderValue<'_>)],
        ) -> Result<Answer, ReportError> {
            Err(ReportError::NotYet)
        }
    }

    #[test]
    fn an_erased_fetch_returns_its_report_and_refuses_another_games_query() {
        const DEF: ReportFetchDef = ReportFetchDef::of::<Steps>();
        let report = DEF.fetch(&mut NoIo, &LogQuery::new(&Named)).unwrap();
        assert_eq!(report.events.first().and_then(|event| event.at), Some(TimeSpan::from_secs(3)));
        let other = DEF.fetch(&mut NoIo, &LogQuery::new(&7_u32));
        assert!(matches!(other, Err(ReportError::Failed(_))), "{other:?}");
    }

    #[test]
    fn an_answer_prints_no_body() {
        let answer = Answer { status: 200, retry_after: None, body: b"other players".to_vec() };
        assert_eq!(format!("{answer:?}"), "Answer { status: 200, retry_after: None, bytes: 13 }");
    }
}
