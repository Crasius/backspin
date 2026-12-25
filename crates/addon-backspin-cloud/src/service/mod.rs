//! The service's JSON calls ([`Api`]) and how a refusal reads ([`Refused`]).
//!
//! Every call goes to the service's own host (`crate::hosts`) with the access token of
//! [`Tokens`]. An answer of 401 means the token ran out or its sign-in ended: the tokens are
//! refreshed once and the call is made again. The service tells its refusals apart by the
//! problem's `type`, never by the status ([`Why`]).
//!
//! Each user of the service has an [`Api`] of its own, so hanging one up ends its calls alone. A
//! refresh of the tokens is on a line of its own and is not cut by that (`tokens`).
//!
//! No text of an error holds a token or a signed address: it is made of our own words, the status
//! and the known names of the refusals.

pub(crate) mod answers;
pub(crate) mod sign_in;
pub(crate) mod tokens;

use std::sync::Arc;
use std::time::Duration;

use bsp_cloud::http::{Line, read_text, retry_after, transport_error};
use bsp_cloud::target::{Problem, TargetError};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use ureq::http::{Request, StatusCode};

use self::answers::{Account, ShareList, ShareRow, Shared, Storage};
use self::tokens::{Access, Tokens};

/// What the app calls itself, for the service's count of versions.
const USER_AGENT: &str = concat!("Backspin/", env!("CARGO_PKG_VERSION"));
/// The front of every problem type; the part up to its last slash names the calls it belongs to.
const PROBLEM: &str = "tag:northbyte.sh,2026:";

/// The calls of the links.
const SHARES: &str = "/api/v1/shares";

/// `id` as part of a path: an id of the service, and nothing that could name another path. A
/// sidecar is a file anyone can write.
pub(crate) fn id_of(id: &str) -> Result<&str, TargetError> {
    let is_id = id.len() == 36 && id.bytes().all(|byte| byte.is_ascii_hexdigit() || byte == b'-');
    is_id.then_some(id).ok_or_else(|| TargetError::new(Problem::Missing, "no such clip"))
}

/// What happened that the control thread has to know, from whichever thread met it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum News {
    /// The service ended the sign-in.
    SignInEnded,
    /// A stored object is gone, though no one asked for it here.
    Gone,
    /// Stored objects came or went by the user's hand, or the plan changed: the account is read
    /// again.
    Changed,
    /// A clip's menu opened and was answered with what is known of the account.
    Menu,
    /// An upload did not fit.
    NoRoom(NoRoom),
}

/// Takes the news to the control thread.
pub(crate) type Tell = Arc<dyn Fn(News) + Send + Sync>;

/// An upload that did not fit (`crate::target`, Full or held).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct NoRoom {
    /// The bytes it needs, as the service counts them.
    pub(crate) needs: u64,
    /// Only uploads that never finished hold the space it needs.
    pub(crate) is_held: bool,
}

/// Why the service did not do it, as far as the add-on acts on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Why {
    /// Nobody is signed in, or the sign-in ended.
    SignedOut,
    /// No plan runs.
    NoPlan,
    /// The plan does not include links.
    NotAllowed,
    /// The object does not fit.
    NoSpace { used: u64, limit: u64 },
    /// The upload's reservation ran out.
    Expired,
    /// The object or the upload is not there.
    Missing,
    /// The store refused in a way the same call meets again.
    StoreRefused,
    /// Anything else; the error's problem says what follows.
    Other,
}

/// A call the service did not do.
#[derive(Clone, Debug)]
pub(crate) struct Refused {
    pub(crate) why: Why,
    pub(crate) error: TargetError,
}

impl Refused {
    fn new(why: Why, problem: Problem, what: impl Into<String>) -> Self {
        Self { why, error: TargetError::new(problem, what) }
    }

    pub(crate) fn signed_out() -> Self {
        let what = "you are signed out of Backspin Cloud";
        Self::new(Why::SignedOut, Problem::KeysRefused, what)
    }
}

impl From<TargetError> for Refused {
    fn from(error: TargetError) -> Self {
        Self { why: Why::Other, error }
    }
}

impl From<Refused> for TargetError {
    fn from(refused: Refused) -> Self {
        refused.error
    }
}

/// One call: what it does for the error text, the method, the path and the JSON it sends.
pub(crate) struct Ask {
    pub(crate) what: &'static str,
    pub(crate) method: &'static str,
    pub(crate) path: String,
    pub(crate) body: Option<Value>,
}

impl Ask {
    pub(crate) fn new(what: &'static str, method: &'static str, path: impl Into<String>) -> Self {
        Self { what, method, path: path.into(), body: None }
    }

    pub(crate) fn with(mut self, body: Value) -> Self {
        self.body = Some(body);
        self
    }
}

/// The service's calls of one user of it (module doc).
pub(crate) struct Api {
    tokens: Arc<Tokens>,
    line: Line,
    /// The longest a whole call may take; `None` for the line's own bounds.
    within: Option<Duration>,
}

impl Api {
    pub(crate) fn new(tokens: Arc<Tokens>) -> Self {
        let line = Line::new(tokens.hosts().https_only(), tokens.hosts().timeouts());
        Self { tokens, line, within: None }
    }

    /// An [`Api`] whose calls end within `within`, for a browser that waits.
    pub(crate) fn within(tokens: Arc<Tokens>, within: Duration) -> Self {
        Self { within: tokens.hosts().within(within), ..Self::new(tokens) }
    }

    pub(crate) fn tokens(&self) -> &Arc<Tokens> {
        &self.tokens
    }

    /// Ends every call in flight and closes the connections.
    pub(crate) fn hang_up(&self) {
        self.line.hang_up();
    }

    pub(crate) fn account(&self) -> Result<Account, Refused> {
        self.ask(&Ask::new("Reading the account", "GET", "/api/v1/account"))
    }

    pub(crate) fn storage(&self) -> Result<Storage, Refused> {
        self.ask(&Ask::new("Reading the used space", "GET", "/api/v1/storage"))
    }

    /// The links of the account.
    pub(crate) fn shares(&self) -> Result<Vec<ShareRow>, Refused> {
        let ask = Ask::new("Reading the links", "GET", SHARES);
        self.ask::<ShareList>(&ask).map(|list| list.shares)
    }

    /// Makes the link that `body` describes, or gives the one of the same object its words.
    pub(crate) fn share(&self, body: Value) -> Result<Shared, Refused> {
        const WHAT: &str = "Making the link";
        let shared: Shared = self.ask(&Ask::new(WHAT, "POST", SHARES).with(body))?;
        if self.tokens.hosts().may_open(&shared.url) {
            return Ok(shared);
        }
        let what = format!("{WHAT}: its address is not one of Backspin Cloud");
        Err(Refused::new(Why::Other, Problem::Rejected, what))
    }

    /// Ends the link `id`; what it played stays stored.
    pub(crate) fn unshare(&self, id: &str) -> Result<(), Refused> {
        let path = format!("{SHARES}/{}", id_of(id)?);
        self.ask(&Ask::new("Ending the link", "DELETE", path))
    }

    /// Deletes the stored object `object`.
    pub(crate) fn delete_object(&self, object: &str) -> Result<(), Refused> {
        let path = format!("/api/v1/storage/objects/{}", id_of(object)?);
        self.ask(&Ask::new("Deleting the clip", "DELETE", path))
    }

    /// Makes `ask`; an empty answer reads as `()` (module doc).
    pub(crate) fn ask<T: DeserializeOwned>(&self, ask: &Ask) -> Result<T, Refused> {
        let access = self.tokens.access()?;
        let (mut status, mut answer) = self.exchange(ask, &access)?;
        if status == StatusCode::UNAUTHORIZED {
            self.tokens.refused(&access);
            let fresh = self.tokens.access()?;
            (status, answer) = self.exchange(ask, &fresh)?;
        }
        if !status.is_success() {
            let refused = refusal(ask.what, status.as_u16(), &answer);
            tracing::debug!("{} failed: {}", ask.what, refused.error);
            return Err(refused);
        }
        let value = if answer.text.is_empty() {
            Ok(Value::Null)
        } else {
            serde_json::from_str::<Value>(&answer.text)
        };
        value.and_then(T::deserialize).map_err(|_unread| {
            let what = format!("{}: the answer could not be read", ask.what);
            Refused::new(Why::Other, Problem::Busy, what)
        })
    }

    fn exchange(&self, ask: &Ask, access: &Access) -> Result<(StatusCode, Answer), Refused> {
        let what = ask.what;
        let bearer = format!("Bearer {}", access.token());
        let body = ask.body.as_ref().map(ToString::to_string).unwrap_or_default();
        let mut request = Request::builder()
            .method(ask.method)
            .uri(self.tokens.hosts().service(&ask.path))
            .header("authorization", bearer)
            .header("user-agent", USER_AGENT);
        if ask.body.is_some() {
            request = request.header("content-type", "application/json");
        }
        // Without a body the request has none, not an empty one: a GET may carry no length.
        let broken = || TargetError::new(Problem::BadSetup, format!("{what}: no such call"));
        let agent = self.line.agent();
        let sent = if ask.body.is_some() || ask.method == "POST" {
            let request = request.body(body).map_err(|_| broken())?;
            agent.run(agent.configure_request(request).timeout_global(self.within).build())
        } else {
            let request = request.body(()).map_err(|_| broken())?;
            agent.run(agent.configure_request(request).timeout_global(self.within).build())
        };
        let (head, mut body) = sent.map_err(|error| transport_error(what, &error))?.into_parts();
        let wait = retry_after(head.headers.get("retry-after").and_then(|v| v.to_str().ok()));
        let text = read_text(&mut body).ok_or_else(|| {
            TargetError::new(Problem::Unreachable, format!("{what}: the answer broke off"))
        })?;
        Ok((head.status, Answer { text, retry_after: wait }))
    }
}

/// What came back beside the status.
struct Answer {
    text: String,
    retry_after: Option<bsp_model::time::TimeSpan>,
}

/// The fields of a problem the add-on reads.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct ProblemBody {
    r#type: String,
    used_bytes: u64,
    limit_bytes: u64,
}

/// The refusal an answer names (module doc).
fn refusal(what: &str, status: u16, answer: &Answer) -> Refused {
    let body: ProblemBody = serde_json::from_str(&answer.text).unwrap_or_default();
    let known = body.r#type.strip_prefix(PROBLEM).unwrap_or_default();
    let name = known.rsplit('/').next().unwrap_or_default();
    let (why, problem, words) = match (name, status) {
        ("no-plan", _) => (Why::NoPlan, Problem::KeysRefused, "no plan runs"),
        ("sharing-not-allowed", _) => {
            (Why::NotAllowed, Problem::KeysRefused, "the plan does not include links")
        }
        ("not-enough-space", _) => {
            let room = Why::NoSpace { used: body.used_bytes, limit: body.limit_bytes };
            (room, Problem::Full, "the storage is full")
        }
        ("too-many-uploads", _) => {
            (Why::Other, Problem::Busy, "too many uploads are unfinished at once")
        }
        ("upload-expired", _) => (Why::Expired, Problem::Missing, "the upload ran out of time"),
        ("parts-missing" | "parts-mismatch", _) => {
            (Why::Other, Problem::Missing, "the storage lacks a part of the upload")
        }
        ("upload-discarded", _) => {
            (Why::Other, Problem::Missing, "the storage held something else than the clip")
        }
        ("store-refused", _) => {
            (Why::StoreRefused, Problem::Rejected, "the storage refused the call")
        }
        ("too-many-requests", _) | (_, 429) => {
            (Why::Other, Problem::Busy, "too many calls at once")
        }
        ("store-busy" | "store-unavailable" | "unavailable", _) | (_, 408 | 500..) => {
            (Why::Other, Problem::Busy, "the service cannot do it now")
        }
        (_, 401) => return Refused::signed_out(),
        (_, 404) => (Why::Missing, Problem::Missing, "it is not in Backspin Cloud"),
        _ => (Why::Other, Problem::Rejected, "the service refused it"),
    };
    let mut refused = Refused::new(why, problem, format!("{what}: {words} (HTTP {status})"));
    refused.error.retry_after = answer.retry_after;
    refused
}

#[cfg(test)]
mod tests {
    use bsp_model::time::TimeSpan;

    use super::*;

    fn refused(status: u16, text: &str) -> Refused {
        let retry_after = Some(TimeSpan::from_secs(5));
        refusal("Test", status, &Answer { text: text.to_owned(), retry_after })
    }

    /// The type decides, not the status; an answer without a known type goes by its status.
    #[test]
    fn a_refusal_is_told_by_its_type() {
        let typed = |name: &str| format!(r#"{{"type":"{PROBLEM}storage/{name}","usedBytes":7}}"#);
        let full = refused(409, &typed("not-enough-space"));
        assert_eq!(full.why, Why::NoSpace { used: 7, limit: 0 });
        assert_eq!(full.error.problem, Problem::Full);
        assert_eq!(refused(409, &typed("parts-missing")).error.problem, Problem::Missing);
        assert_eq!(refused(403, &typed("no-plan")).why, Why::NoPlan);
        assert_eq!(refused(403, &typed("sharing-not-allowed")).why, Why::NotAllowed);
        assert_eq!(refused(410, &typed("upload-expired")).why, Why::Expired);
        assert_eq!(refused(502, &typed("store-refused")).error.problem, Problem::Rejected);
        let busy = refused(503, &typed("store-busy"));
        assert_eq!(
            (busy.error.problem, busy.error.retry_after),
            (Problem::Busy, Some(TimeSpan::from_secs(5)))
        );
        assert_eq!(refused(502, "<html>").error.problem, Problem::Busy, "a proxy's own page");
        assert_eq!(refused(404, "").why, Why::Missing);
        assert_eq!(refused(400, "{}").error.problem, Problem::Rejected);
    }
}
