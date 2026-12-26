//! The sign-in through the system browser: the authorization code flow with PKCE and a redirect to
//! this PC (RFC 7636, RFC 8252).
//!
//! [`start`] listens on a free port of 127.0.0.1 and gives the address for the browser. The thread
//! `cloud-sign-in` waits for the one redirect: a request for `/callback` with the `state` this
//! attempt sent. Anything else that knocks is answered and forgotten, so another page of the
//! browser can neither end the attempt nor feed it a code. Then nothing listens any more.
//!
//! **One trip.** With a code the thread takes the tokens and reads the account while the browser
//! waits, and answers it with the way on: the account page when no plan runs, or else a small page
//! that says to go back to Backspin. Each of these calls ends within seconds
//! ([`ACCOUNT_WITHIN`], `super::tokens`), so the browser is never left waiting for long.
//!
//! **An attempt ends** with the redirect, with Cancel in the browser, or with [`Attempt::end`]
//! (the user signs in anew, the program ends, or nobody came back in time: `crate::desk`). The
//! thread sleeps in `accept` until then; [`Attempt::end`] wakes it with a connection of its own.

use std::io::{self, Read as _, Write as _};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use bsp_i18n::{Kept, Text, kept, language, text};
use oauth2::url::Url;
use oauth2::{AuthorizationCode, CsrfToken, PkceCodeChallenge, PkceCodeVerifier, Scope};

use super::Api;
use super::answers::Account;
use super::tokens::{Client, Tokens};

/// The longest the browser waits for the account after the tokens (our own).
const ACCOUNT_WITHIN: Duration = Duration::from_secs(8);
/// The longest one read of the browser's request takes (our own): a browser may open a connection
/// ahead and send nothing on it, and the redirect waits behind it.
const READ: Duration = Duration::from_secs(1);
/// Bytes of a request that are read (our own; the redirect is below 2 KiB).
const HEAD: usize = 8 * 1024;
/// The path the service sends the browser to.
const CALLBACK: &str = "/callback";

/// How an attempt ended.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// Signed in; the account when it could be read at once.
    SignedIn(Option<Box<Account>>),
    /// The user pressed Cancel in the browser.
    Cancelled,
    /// Why not, as a sentence.
    Failed(Kept),
}

/// A sign-in the browser has not come back from.
pub(crate) struct Attempt {
    address: String,
    port: u16,
    is_over: Arc<AtomicBool>,
}

impl Attempt {
    /// The address for the browser.
    pub(crate) fn address(&self) -> &str {
        &self.address
    }

    /// Ends the attempt: nothing listens any more, and no outcome follows.
    pub(crate) fn end(&self) {
        if !self.is_over.swap(true, Ordering::AcqRel) {
            // Wakes the thread out of `accept`; it closes the listener.
            let _woken = TcpStream::connect((Ipv4Addr::LOCALHOST, self.port));
        }
    }
}

impl Drop for Attempt {
    fn drop(&mut self) {
        self.end();
    }
}

/// What the thread holds of an attempt.
struct Waiting {
    tokens: Arc<Tokens>,
    client: Client,
    state: CsrfToken,
    verifier: PkceCodeVerifier,
}

/// Starts an attempt; `said` hears how it ended, unless [`Attempt::end`] ended it (module doc).
pub(crate) fn start(
    tokens: &Arc<Tokens>,
    said: impl FnOnce(Outcome) + Send + 'static,
) -> Result<Attempt, Kept> {
    let unstarted = |error: io::Error| Kept::from(error.to_string());
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(unstarted)?;
    let port = listener.local_addr().map_err(unstarted)?.port();
    let redirect = format!("http://127.0.0.1:{port}{CALLBACK}");
    let client = tokens.client(Some(redirect)).map_err(|error| error.what)?;
    let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
    let (address, state) = client
        .authorize_url(CsrfToken::new_random)
        .add_scope(Scope::new("offline_access".to_owned()))
        .set_pkce_challenge(challenge)
        .url();
    let is_over = Arc::new(AtomicBool::new(false));
    let over = Arc::clone(&is_over);
    let waiting = Waiting { tokens: Arc::clone(tokens), client, state, verifier };
    let waiter = std::thread::Builder::new().name("cloud-sign-in".to_owned());
    let spawned = waiter.spawn(move || {
        if let Some(outcome) = wait(&listener, waiting, &over) {
            said(outcome);
        }
    });
    spawned.map_err(unstarted)?;
    Ok(Attempt { address: address.into(), port, is_over })
}

/// Waits for the redirect (module doc); `None` when the attempt was ended.
fn wait(listener: &TcpListener, waiting: Waiting, over: &AtomicBool) -> Option<Outcome> {
    let read = waiting.tokens.hosts().within(READ);
    loop {
        let accepted = listener.accept();
        if over.load(Ordering::Acquire) {
            return None;
        }
        let mut browser = match accepted {
            Ok((browser, _)) => browser,
            Err(error) => {
                over.store(true, Ordering::Release);
                let why = kept!("sign_in.could_not_wait", error = error.to_string());
                return Some(Outcome::Failed(why));
            }
        };
        let Some(address) = asked_for(&mut browser, read) else {
            answer(&mut browser, &Page::Unknown);
            continue;
        };
        let Some(came) = came_back(&address, &waiting.state) else {
            answer(&mut browser, &Page::Unknown);
            continue;
        };
        // From here on the attempt is spent, whatever follows.
        over.store(true, Ordering::Release);
        let (page, outcome) = match came {
            Came::Refused(error) if error == "access_denied" => {
                (Page::Says(CANCELLED), Outcome::Cancelled)
            }
            Came::Refused(_other) => {
                (Page::Says(FAILED), Outcome::Failed(kept!("sign_in.not_finished")))
            }
            Came::Code(code) => finish(waiting, code),
        };
        answer(&mut browser, &page);
        return Some(outcome);
    }
}

/// Takes the tokens and reads the account (module doc, One trip).
fn finish(waiting: Waiting, code: AuthorizationCode) -> (Page, Outcome) {
    let Waiting { tokens, client, verifier, .. } = waiting;
    if let Err(why) = tokens.exchange(&client, code, verifier) {
        return (Page::Says(FAILED), Outcome::Failed(why));
    }
    let account = match Api::within(Arc::clone(&tokens), ACCOUNT_WITHIN).account() {
        Ok(account) => account,
        Err(refused) => {
            tracing::warn!("Signed in; the account comes later: {}", refused.error);
            return (Page::Says(DONE), Outcome::SignedIn(None));
        }
    };
    let page = if !account.has_running_plan() && tokens.hosts().may_open(&account.page) {
        Page::Moved(account.page.clone())
    } else {
        Page::Says(DONE)
    };
    (page, Outcome::SignedIn(Some(Box::new(account))))
}

/// The path and query a request asks for, each read of it within `bound`; `None` for anything that
/// is no `GET`.
fn asked_for(browser: &mut TcpStream, bound: Option<Duration>) -> Option<String> {
    browser.set_read_timeout(bound).ok()?;
    browser.set_write_timeout(bound).ok()?;
    let mut head = Vec::new();
    let mut chunk = [0_u8; 1024];
    while !head.windows(4).any(|end| end == b"\r\n\r\n") {
        let read = browser.read(&mut chunk).ok().filter(|read| *read > 0)?;
        head.extend_from_slice(chunk.get(..read)?);
        if head.len() > HEAD {
            return None;
        }
    }
    let head = String::from_utf8(head).ok()?;
    let mut line = head.lines().next()?.split(' ');
    (line.next()? == "GET").then_some(())?;
    line.next().map(str::to_owned)
}

/// What the service sent the browser back with.
enum Came {
    Code(AuthorizationCode),
    Refused(String),
}

/// The redirect in `path`, when it is this attempt's.
fn came_back(path: &str, state: &CsrfToken) -> Option<Came> {
    let url = Url::parse("http://127.0.0.1").ok()?.join(path).ok()?;
    if url.path() != CALLBACK {
        return None;
    }
    let of = |name: &str| {
        url.query_pairs().find(|(key, _)| key == name).map(|(_, value)| value.into_owned())
    };
    if of("state")? != *state.secret() {
        return None;
    }
    let refused = || of("error").map(Came::Refused);
    of("code").map(|code| Came::Code(AuthorizationCode::new(code))).or_else(refused)
}

/// What a small page says: its title and its line.
type Says = (Text, Text);
const DONE: Says = (text!("browser.done.title"), text!("browser.done.line"));
const CANCELLED: Says = (text!("browser.cancelled.title"), text!("browser.cancelled.line"));
const FAILED: Says = (text!("browser.failed.title"), text!("browser.failed.line"));

/// What the browser gets.
enum Page {
    /// A small page.
    Says(Says),
    /// Another page of the service.
    Moved(String),
    /// Not this attempt's request.
    Unknown,
}

fn answer(browser: &mut TcpStream, page: &Page) {
    let (status, location, body) = match page {
        Page::Says((title, line)) => ("200 OK", String::new(), html(title.get(), line.get())),
        Page::Moved(to) => ("302 Found", format!("Location: {to}\r\n"), String::new()),
        Page::Unknown => ("404 Not Found", String::new(), String::new()),
    };
    let head = format!(
        "HTTP/1.1 {status}\r\n{location}Content-Type: text/html; charset=utf-8\r\n\
         Content-Length: {}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\n\
         Connection: close\r\n\r\n",
        body.len()
    );
    let sent = browser.write_all(head.as_bytes()).and_then(|()| browser.write_all(body.as_bytes()));
    if let Err(error) = sent {
        tracing::debug!("The browser went before its answer: {}", error.kind());
    }
}

/// A page of a title and a line, in the browser's own light or dark colours.
fn html(title: &str, line: &str) -> String {
    let language = language().tag;
    format!(
        "<!doctype html><html lang=\"{language}\"><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width\"><title>Backspin</title>\
         <style>:root{{color-scheme:light dark}}body{{font:16px/1.5 system-ui,sans-serif;\
         max-width:28rem;margin:20vh auto;padding:0 1rem}}h1{{font-size:1.5rem}}</style>\
         <h1>{title}</h1><p>{line}</p></html>"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_callback_with_the_attempts_own_state_counts() {
        let state = CsrfToken::new("mine".to_owned());
        let code = |path: &str| match came_back(path, &state) {
            Some(Came::Code(code)) => Some(code.secret().clone()),
            _ => None,
        };
        assert_eq!(code("/callback?code=a%2Bb&state=mine").as_deref(), Some("a+b"));
        for other in [
            "/callback?code=a&state=other",
            "/callback?code=a",
            "/callback/x?code=a&state=mine",
            "/favicon.ico",
            "http://evil.example/other?code=a&state=mine",
        ] {
            assert!(came_back(other, &state).is_none(), "{other}");
        }
        let refused = came_back("/callback?error=access_denied&state=mine", &state);
        assert!(matches!(refused, Some(Came::Refused(error)) if error == "access_denied"));
    }
}
