//! A game's match report (`GameSource::MatchReport`): the game's publisher states the
//! player's moments of a match after it ended, and the recorder cuts that match's auto clips
//! then from the replay buffer.
//!
//! - **The game brings data and pure code** ([`ReportDef`]): who answers, the only hosts its
//!   fetch may reach, the root of its loopback API, how long a match its replay buffer must
//!   hold, and the fetch ([`ReportFetch`]): the game's steps over an I/O the machinery
//!   implements ([`ReportIo`]; `bsp_events::report`). The game's crate opens no socket, no file
//!   and no thread (repo-lint RL005), so its fetch tests with an I/O of the test's own.
//! - **What a fetch is handed** ([`ReportFetch::Query`]): what the game's live source knows of
//!   the finished match (its log's [`crate::LogQuery`]: the match's id, the host that serves
//!   it). A query of another type fails the attempt.
//! - **One attempt, every step.** The machinery calls the fetch once per attempt and decides
//!   the next by its error ([`ReportError`]): a report that is not there yet is tried again
//!   later, refused credentials once more at once, a busy provider after a wait. Each attempt
//!   runs every step again, so no credential outlives its attempt.
//! - **Credentials** ([`Secret`]) have no `Debug`, no `Display`, no `Clone` and no serde: they
//!   exist for one attempt, go into a request header and nowhere else. No error text holds one,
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

use bsp_model::clip::Facet;
use bsp_model::event::EventDef;
use bsp_model::time::{TimeSpan, WallTime};

use crate::LogQuery;

/// A game's match report (module doc).
#[derive(Debug)]
pub struct ReportDef {
    /// Who answers, in the settings' words: "Riot".
    pub provider: &'static str,
    /// The only hosts its fetch may reach past this machine: exact DNS names, lowercase.
    pub hosts: &'static [&'static str],
    /// The one root its provider's loopback API chains to (PEM); `None` for a fetch without a
    /// loopback step.
    pub loopback_root: Option<&'static [u8]>,
    /// Whether the report runs while the user has not switched it
    /// (`IntegrationSettings::report_on`): the game's own default.
    pub on_by_default: bool,
    /// How long a match its replay buffer must hold (our own number per game).
    pub holds: TimeSpan,
    /// How long after an anchor's moment the game's live source sees it (a constant of the
    /// game, measured).
    pub anchor_lag: TimeSpan,
    pub fetch: ReportFetchDef,
}

/// One attempt to read a match's report: the game's steps over the machinery's I/O (module
/// doc, One attempt, every step).
pub trait ReportFetch: 'static {
    /// What the game's live source hands over for a finished match.
    type Query: Send + 'static;

    fn fetch(io: &mut dyn ReportIo, of: &Self::Query) -> Result<MatchReport, ReportError>;
}

/// A game's fetch, erased.
#[derive(Debug)]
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
        &self,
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
        .ok_or_else(|| ReportError::Failed("The finished match was not described".to_owned()))?;
    F::fetch(io, query)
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
pub struct Answer {
    pub status: u16,
    /// The seconds its `Retry-After` header names.
    pub retry_after: Option<u32>,
    pub body: Vec<u8>,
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
#[derive(Clone, Debug, PartialEq, Eq)]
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

/// What the publisher states of one match, on the report's own clock (module doc).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MatchReport {
    pub events: Vec<ReportEvent>,
    pub anchors: Vec<ReportAnchor>,
    /// The report clock's zero on the wall clock, when the report states one.
    pub zero_wall: Option<WallTime>,
    /// Facts of the match for the clips' facets (the queue).
    pub facets: Vec<Facet>,
}

/// One moment of the player's in a report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReportEvent {
    /// A kind the game declares (`crate::Game::events`).
    pub kind: &'static EventDef,
    /// Since the report's zero; `None` for a fact of a round without a time of its own (a
    /// ceremony): it is placed at the live source's end of that round.
    pub at: Option<TimeSpan>,
    /// The game's number of the round it belongs to.
    pub round: Option<u32>,
    /// What the event counts (`bsp_model::event::Event::value`); 0 for a kind without one.
    pub value: u32,
}

/// A moment the game's live source also timed (module doc, The report's clock).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReportAnchor {
    pub moment: MatchMoment,
    /// Since the report's zero.
    pub at: TimeSpan,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

    /// The test game's query: the match's name.
    struct Named(&'static str);

    /// Reads a token from a file, trades it on the loopback API and asks the host.
    struct Steps;

    impl ReportFetch for Steps {
        type Query = Named;

        fn fetch(io: &mut dyn ReportIo, of: &Named) -> Result<MatchReport, ReportError> {
            let key = Secret::new(io.read_file(ReportRoot::LocalAppData, &["Game", "lockfile"])?);
            let token = io.loopback_get(4000, "/token", ("Authorization", &key))?;
            let token = Secret::new(String::from_utf8(token).map_err(|_| ReportError::NotYet)?);
            let headers =
                [("X-Token", HeaderValue::Secret(&token)), ("X-V", HeaderValue::Plain("1"))];
            let answer = io.get("report.example", &format!("/match/{}", of.0), &headers)?;
            match answer.status {
                200 => Ok(MatchReport {
                    events: vec![ReportEvent {
                        kind: &KILL,
                        at: Some(TimeSpan::from_secs(
                            i64::try_from(answer.body.len()).unwrap_or(i64::MAX),
                        )),
                        round: Some(1),
                        value: 0,
                    }],
                    ..MatchReport::default()
                }),
                404 => Err(ReportError::NotYet),
                429 => Err(ReportError::Busy(answer.retry_after)),
                _ => Err(ReportError::Denied),
            }
        }
    }

    /// An I/O of the test's own: what a game crate's tests write to test its fetch.
    struct Scripted {
        status: u16,
        asked: Vec<String>,
    }

    impl ReportIo for Scripted {
        fn read_file(&mut self, _: ReportRoot, path: &[&str]) -> Result<String, ReportError> {
            self.asked.push(path.join("/"));
            Ok("key".to_owned())
        }

        fn loopback_get(
            &mut self,
            port: u16,
            path: &str,
            header: (&str, &Secret),
        ) -> Result<Vec<u8>, ReportError> {
            self.asked.push(format!("{port}{path} {}={}", header.0, header.1.expose()));
            Ok(b"token".to_vec())
        }

        fn get(
            &mut self,
            host: &str,
            path: &str,
            headers: &[(&str, HeaderValue<'_>)],
        ) -> Result<Answer, ReportError> {
            let sent: Vec<String> =
                headers.iter().map(|(name, value)| format!("{name}={}", value.text())).collect();
            self.asked.push(format!("{host}{path} {}", sent.join(" ")));
            Ok(Answer { status: self.status, retry_after: Some(7), body: vec![0; 3] })
        }
    }

    #[test]
    fn an_erased_fetch_runs_its_steps_over_the_io_and_refuses_another_games_query() {
        const DEF: ReportFetchDef = ReportFetchDef::of::<Steps>();
        let mut io = Scripted { status: 200, asked: Vec::new() };
        let report = DEF.fetch(&mut io, &LogQuery::new(Named("m1"))).unwrap();
        assert_eq!(report.events.first().and_then(|event| event.at), Some(TimeSpan::from_secs(3)));
        let asked = [
            "Game/lockfile",
            "4000/token Authorization=key",
            "report.example/match/m1 X-Token=token X-V=1",
        ];
        assert_eq!(io.asked, asked);
        for (status, error) in [
            (404, ReportError::NotYet),
            (429, ReportError::Busy(Some(7))),
            (403, ReportError::Denied),
        ] {
            let mut io = Scripted { status, asked: Vec::new() };
            assert_eq!(DEF.fetch(&mut io, &LogQuery::new(Named("m1"))), Err(error));
        }
        let other = DEF.fetch(&mut io, &LogQuery::new(7_u32));
        assert!(matches!(other, Err(ReportError::Failed(_))), "{other:?}");
    }

    #[test]
    fn an_answer_prints_no_body() {
        let answer = Answer { status: 200, retry_after: None, body: b"other players".to_vec() };
        assert_eq!(format!("{answer:?}"), "Answer { status: 200, retry_after: None, bytes: 13 }");
    }
}
