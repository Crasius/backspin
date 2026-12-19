//! VALORANT's fetch over an I/O of the test's own (`bsp_integration::report`, `Scripted`): the
//! lockfile, the token, the match details and each way an attempt ends. The lockfile, the
//! tokens and the answer are invented; nothing is read from disk or the network.

use std::collections::VecDeque;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use bsp_integration::{Answer, HeaderValue, LogQuery, ReportError, ReportIo, ReportRoot, Secret};
use bsp_model::time::TimeSpan;

use super::parse_tests::{OWNER, body, details, kill, round};
use super::*;

/// The invented lockfile's password, access token and entitlement token: no text an attempt
/// produces may hold one.
const PASSWORD: &str = "pw-MARKER-1";
const ACCESS: &str = "access-MARKER-2";
const ENTITLEMENT: &str = "entitlement-MARKER-3";
const MATCH: &str = "d0000000-0000-4000-8000-000000000001";
const VERSION: &str = "release-12.04-24-4354757";

fn lockfile() -> String {
    format!("Riot Client:4242:50123:{PASSWORD}:https")
}

fn tokens() -> Vec<u8> {
    let json = format!(
        r#"{{"accessToken":"{ACCESS}","entitlements":[],"issuer":"https://issuer.example","subject":"{OWNER}","token":"{ENTITLEMENT}"}}"#
    );
    json.into_bytes()
}

fn answer(status: u16, retry_after: Option<u32>, body: Vec<u8>) -> Answer {
    Answer { status, retry_after, body }
}

/// A two-round match the player won with one kill each round.
fn finished() -> Vec<u8> {
    let rounds = vec![round(0, "Elimination", "", "Blue"), round(1, "Elimination", "", "Blue")];
    let enemy = "c0000000-0000-4000-8000-000000000001";
    let kills =
        vec![kill(0, (12_000, 7_000), OWNER, enemy), kill(1, (52_000, 9_000), OWNER, enemy)];
    body(&details("competitive", &rounds, &kills, 90_000))
}

/// The I/O of one test: what each step hands back, and every call it was asked, as text.
struct Scripted {
    lockfile: Result<String, ReportError>,
    tokens: Result<Vec<u8>, ReportError>,
    answers: VecDeque<Answer>,
    asked: Vec<String>,
}

impl Scripted {
    fn new(answers: Vec<Answer>) -> Self {
        Self {
            lockfile: Ok(lockfile()),
            tokens: Ok(tokens()),
            answers: answers.into(),
            asked: Vec::new(),
        }
    }
}

impl ReportIo for Scripted {
    fn read_file(&mut self, root: ReportRoot, path: &[&str]) -> Result<String, ReportError> {
        assert_eq!(root, ReportRoot::LocalAppData);
        self.asked.push(path.join("/"));
        self.lockfile.clone()
    }

    fn loopback_get(
        &mut self,
        port: u16,
        path: &str,
        header: (&str, &Secret),
    ) -> Result<Vec<u8>, ReportError> {
        self.asked.push(format!("{port}{path} {}={}", header.0, header.1.expose()));
        self.tokens.clone()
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
        Ok(self.answers.pop_front().expect("an answer scripted for every request"))
    }
}

fn query() -> RiotMatch {
    RiotMatch {
        id: MATCH.to_owned(),
        pd_host: "pd.eu.a.pvp.net".to_owned(),
        client_version: VERSION.to_owned(),
    }
}

/// One attempt through the erased definition the engine calls.
fn attempt(io: &mut Scripted, of: RiotMatch) -> Result<MatchReport, ReportError> {
    REPORT.fetch.fetch(io, &LogQuery::new(of))
}

/// No text of `result` holds a credential.
fn holds_no_secret(result: &Result<MatchReport, ReportError>) {
    let text = format!("{result:?}");
    for secret in [PASSWORD, ACCESS, ENTITLEMENT, OWNER, MATCH] {
        assert!(!text.contains(secret), "{text}");
    }
}

#[test]
fn an_attempt_reads_the_lockfile_trades_it_for_tokens_and_asks_the_logs_host() {
    let mut io = Scripted::new(vec![answer(200, None, finished())]);
    let report = attempt(&mut io, query()).unwrap();
    let basic = BASE64.encode(format!("riot:{PASSWORD}"));
    let asked = [
        "Riot Games/Riot Client/Config/lockfile".to_owned(),
        format!("50123/entitlements/v1/token Authorization=Basic {basic}"),
        format!(
            "pd.eu.a.pvp.net/match-details/v1/matches/{MATCH} Authorization=Bearer {ACCESS} \
             X-Riot-Entitlements-JWT={ENTITLEMENT} X-Riot-ClientVersion={VERSION} \
             X-Riot-ClientPlatform={CLIENT_PLATFORM}"
        ),
    ];
    assert_eq!(io.asked, asked);
    let kills: Vec<(&str, Option<TimeSpan>)> =
        report.events.iter().map(|event| (event.kind.id, event.at)).collect();
    let at = |ms| Some(TimeSpan::from_millis(ms));
    let expected =
        [("first_blood", at(12_000)), ("first_blood", at(52_000)), ("match_win", at(90_000))];
    assert_eq!(kills, expected, "the player from the token's subject");
}

/// 404 until the details exist, then 200: each attempt runs every step again, so no token
/// outlives its attempt.
#[test]
fn a_match_not_there_yet_is_asked_for_again_with_fresh_tokens() {
    let mut io = Scripted::new(vec![answer(404, None, Vec::new()), answer(200, None, finished())]);
    assert_eq!(attempt(&mut io, query()), Err(ReportError::NotYet));
    assert!(attempt(&mut io, query()).is_ok());
    assert_eq!(io.asked.len(), 6, "lockfile, token and details, twice: {:?}", io.asked);
}

#[test]
fn a_busy_or_refusing_riot_and_another_status_end_the_attempt_as_the_machinery_expects() {
    let cases = [
        (answer(429, Some(30), Vec::new()), Err(ReportError::Busy(Some(30)))),
        (answer(429, None, Vec::new()), Err(ReportError::Busy(None))),
        (answer(401, None, Vec::new()), Err(ReportError::Denied)),
        (answer(403, None, Vec::new()), Err(ReportError::Denied)),
        (
            answer(500, None, b"oops".to_vec()),
            Err(ReportError::Failed("Riot did not hand out the match data".to_owned())),
        ),
    ];
    for (answer, expected) in cases {
        let status = answer.status;
        let mut io = Scripted::new(vec![answer]);
        let result = attempt(&mut io, query());
        holds_no_secret(&result);
        assert_eq!(result, expected, "{status}");
    }
}

/// The Riot Client not running (no lockfile), a lockfile that does not read, a local API that
/// refuses the password or answers nonsense: each ends the attempt before Riot is asked.
#[test]
fn a_missing_or_broken_lockfile_and_a_bad_token_answer_ask_riot_nothing() {
    let failed = |words: &str| Err(ReportError::Failed(words.to_owned()));
    let broken = "The Riot Client's lockfile did not read";
    let lockfiles = [
        (Err(ReportError::Failed("A file of Riot did not read".to_owned())), failed(NOT_RUNNING)),
        (Ok("garbage".to_owned()), failed(broken)),
        (Ok(format!("Riot Client:1:0:{PASSWORD}:https")), failed(broken)),
        (Ok(format!("Riot Client:1:99999:{PASSWORD}:https")), failed(broken)),
        (Ok(format!("Riot Client:1:50123:{PASSWORD}:http")), failed(broken)),
        (Ok("Riot Client:1:50123::https".to_owned()), failed(broken)),
        (Ok(format!("Riot Client:1:50123:{PASSWORD}:https:extra")), failed(broken)),
    ];
    for (lockfile, expected) in lockfiles {
        let mut io = Scripted::new(Vec::new());
        io.lockfile = lockfile;
        let result = attempt(&mut io, query());
        holds_no_secret(&result);
        assert_eq!(result, expected);
        assert_eq!(io.asked.len(), 1, "only the lockfile: {:?}", io.asked);
    }
    let token_answers = [
        (Err(ReportError::Denied), Err(ReportError::Denied)),
        (Ok(b"not json".to_vec()), failed(CLIENT_UNREAD)),
        (Ok(br#"{"accessToken":"","token":"t","subject":"s"}"#.to_vec()), failed(CLIENT_UNREAD)),
        (Ok(br#"{"token":"t","subject":"s"}"#.to_vec()), failed(CLIENT_UNREAD)),
    ];
    for (tokens, expected) in token_answers {
        let mut io = Scripted::new(Vec::new());
        io.tokens = tokens;
        let result = attempt(&mut io, query());
        holds_no_secret(&result);
        assert_eq!(result, expected);
        assert_eq!(io.asked.len(), 2, "lockfile and token: {:?}", io.asked);
    }
}

/// A host the report does not declare and an id that is no match id are asked for nothing at
/// all; a query of another game fails as the contract says.
#[test]
fn an_undeclared_host_or_a_bad_id_reads_nothing() {
    let elsewhere = RiotMatch { pd_host: "pd.example.net".to_owned(), ..query() };
    let bad_id = RiotMatch { id: "../../other".to_owned(), ..query() };
    for of in [elsewhere, bad_id] {
        let mut io = Scripted::new(Vec::new());
        let result = attempt(&mut io, of);
        assert!(matches!(result, Err(ReportError::Failed(_))), "{result:?}");
        assert!(io.asked.is_empty(), "{:?}", io.asked);
    }
    let mut io = Scripted::new(Vec::new());
    let other = REPORT.fetch.fetch(&mut io, &LogQuery::new(7_u32));
    assert!(matches!(other, Err(ReportError::Failed(_))) && io.asked.is_empty());
}

#[test]
fn the_report_names_riot_its_hosts_the_hold_and_the_documented_platform() {
    assert_eq!(REPORT.provider, "Riot");
    assert_eq!(REPORT.hosts, HOSTS);
    assert!(HOSTS.iter().all(|host| host.starts_with("pd.") && host.ends_with(".a.pvp.net")));
    assert_eq!(REPORT.holds, TimeSpan::from_secs(75 * 60));
    assert_eq!(REPORT.anchor_lag, TimeSpan::ZERO, "not measured until a real match");
    assert_eq!(REPORT.loopback_root, Some(RIOT_ROOT));
    let platform = BASE64.decode(CLIENT_PLATFORM).unwrap();
    let platform: serde_json::Value = serde_json::from_slice(&platform).unwrap();
    let expected = serde_json::json!({
        "platformType": "PC",
        "platformOS": "Windows",
        "platformOSVersion": "10.0.19042.1.256.64bit",
        "platformChipset": "Unknown",
    });
    assert_eq!(platform, expected, "the docs' value");
}

/// The SHA-256 of Riot's root for the game client's API, the one `game-league` pins
/// there (`openssl x509 -fingerprint -sha256`).
const RIOT_ROOT_SHA256: [u8; 32] = [
    0xCA, 0x8C, 0x9D, 0x32, 0x5B, 0x4C, 0xDC, 0x46, 0x4C, 0x6C, 0x94, 0xA5, 0x85, 0xC8, 0x5E, 0x91,
    0xEC, 0x23, 0xD4, 0x0B, 0xA5, 0xBF, 0x3A, 0xE2, 0x82, 0x2B, 0x95, 0x1A, 0x4A, 0x50, 0x4E, 0xA3,
];

/// The pinned loopback root is the certificate Riot publishes (module doc, The loopback root).
#[test]
fn the_pinned_loopback_root_is_the_certificate_riot_publishes() {
    use rustls::pki_types::CertificateDer;
    use rustls::pki_types::pem::PemObject;

    let der = CertificateDer::from_pem_slice(RIOT_ROOT).unwrap();
    let digest = ring::digest::digest(&ring::digest::SHA256, der.as_ref());
    assert_eq!(digest.as_ref(), RIOT_ROOT_SHA256);
}
