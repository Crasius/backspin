//! Sign-ins of add-ons at a service: the authorization code flow of OAuth 2 with PKCE in the user's
//! browser and a redirect to this PC (RFC 6749, 7636, 8252). An add-on says where
//! ([`SignIn`]) and names the secret; it sees no password, no code and no token.
//!
//! # The tokens
//! - **The refresh token** is the secret of that name in Windows' Credential Manager. It goes to
//!   the service's address for tokens and nowhere else: no request of the add-on can hold it
//!   ([`crate::keep::Keep::secret`]).
//! - **The access token** lives in this process and is never written. It is what a request gets
//!   where it names the secret.
//! - **One refresh at a time.** A refresh spends the refresh token, and a spent one shown later
//!   ends the whole sign-in at a careful service. So whoever needs a token waits for the one on its
//!   way, the new refresh token is stored before the access token is handed out, and a lost answer
//!   is asked for once more at once.
//! - **`invalid_grant`** is the end of the sign-in: the secret goes, and the add-on hears it.
//!
//! Where the tokens come from lies beside the add-on's data (`sign-in/<name>.json`), with nothing
//! secret in it: a new start of the host renews without the add-on.
//!
//! Every request of a sign-in, also the renewal nobody asked for and the one that ends it, goes only
//! where the add-on may go at that moment ([`MayDial`]). Signing out without that forgets the
//! sign-in here, and the service is not told.
//!
//! # The browser
//! [`sign_in`] listens on a free port of 127.0.0.1 until one request for `/callback` comes with the
//! `state` this attempt sent. Anything else that knocks is answered and forgotten, so another page
//! of the browser can neither end the attempt nor feed it a code. A read of a connection takes
//! [`READ`] at most: a browser opens some ahead and sends nothing on them.
//!
//! The requests are `oauth2`'s, a maintained client that hands each one to the workspace's `ureq`.

use std::collections::HashMap;
use std::io::{self, Read as _, Write as _};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use backspin_contract::Blob;
use backspin_contract::op::{Fault, FaultKind, Op, SignIn, Target};
use bsp_cloud::KeyStore;
use bsp_cloud::http::{Line, Timeouts};
use bsp_cloud::secret::Secret;
use bsp_i18n::t;
use bsp_model::time::{TimeSpan, Timestamp};
use bsp_store::json_file;
use bsp_store::packages::file_name;
use oauth2::basic::{BasicClient, BasicErrorResponse, BasicErrorResponseType, BasicTokenResponse};
use oauth2::url::{Url, form_urlencoded};
use oauth2::{
    AuthUrl, AuthorizationCode, ClientId, CsrfToken, EndpointNotSet, EndpointSet, HttpRequest,
    HttpResponse, PkceCodeChallenge, RedirectUrl, RefreshToken, RequestTokenError, Scope,
    TokenResponse as _, TokenUrl,
};
use ureq::http::Response;

use crate::core::{Event, clock};
use crate::library::fault;
use crate::net::http::Own;
use crate::work::Work;

/// The longest one request for tokens takes (our own).
const TRY: Duration = Duration::from_secs(10);
/// An access token is renewed this long before it runs out (our own).
const EARLY: Duration = Duration::from_secs(60);
/// What an access token lasts when the service does not say.
const LASTS: Duration = Duration::from_secs(600);
/// The longest one read of the browser's request takes (our own).
const READ: Duration = Duration::from_secs(1);
/// Bytes of a request that are read (our own; a redirect is far below).
const HEAD: usize = 8 * 1024;
const CALLBACK: &str = "/callback";

type Client = BasicClient<EndpointSet, EndpointNotSet, EndpointNotSet, EndpointNotSet, EndpointSet>;
type Failed = RequestTokenError<io::Error, BasicErrorResponse>;

/// A sign-in at work. It has no `Debug`: it holds the tokens.
struct Held {
    service: SignIn,
    refresh: Option<Secret>,
    /// The access token and until when it is used.
    access: Option<(Secret, Timestamp)>,
}

/// The sign-ins of one add-on (module doc).
pub(crate) struct SignIns {
    folder: PathBuf,
    secrets: KeyStore,
    line: Line,
    held: Mutex<HashMap<String, Held>>,
}

/// Whether the add-on may reach this address now.
pub(crate) type MayDial<'a> = &'a dyn Fn(&str) -> Result<(), Fault>;

/// What a request for a token came to.
pub(crate) enum Token {
    /// The secret is no sign-in.
    None,
    Is(Secret),
    /// The service ended the sign-in just now, and its secret is gone.
    Ended,
}

impl SignIns {
    pub(crate) fn new(data: &std::path::Path, secrets: KeyStore) -> Self {
        let line = Line::new(false, Timeouts::PRODUCT);
        Self { folder: data.join("sign-in"), secrets, line, held: Mutex::default() }
    }

    fn held(&self) -> MutexGuard<'_, HashMap<String, Held>> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn file(&self, name: &str) -> PathBuf {
        self.folder.join(format!("{}.json", file_name(name)))
    }

    /// Whether the secret `name` is a sign-in.
    pub(crate) fn is_one(&self, name: &str) -> bool {
        self.held().contains_key(name) || self.file(name).exists()
    }

    /// The access token of the sign-in `name`, renewed when the last one ran out (module doc).
    pub(crate) fn token(&self, name: &str, may: MayDial<'_>) -> Result<Token, Fault> {
        let mut all = self.held();
        if !all.contains_key(name) {
            let service = json_file::load_json::<Option<SignIn>>(&self.file(name)).value;
            let Some(service) = service else { return Ok(Token::None) };
            let refresh = self.secrets.load_secret(&file_name(name)).map_err(|error| {
                fault(FaultKind::Failed, format!("Windows did not give it: {}", error.kind()))
            })?;
            all.insert(name.to_owned(), Held { service, refresh, access: None });
        }
        let Some(own) = all.get_mut(name) else { return Ok(Token::None) };
        if let Some((access, until)) = &own.access
            && clock() < *until
        {
            return Ok(Token::Is(copy(access)));
        }
        let Some(refresh) = &own.refresh else {
            return Err(fault(FaultKind::NotAllowed, t!("sign_in.nobody")));
        };
        may(&own.service.tokens)?;
        let spent = RefreshToken::new(refresh.expose().to_owned());
        match self.refreshed(&own.service, &spent) {
            Ok(tokens) => self.take(name, own, &tokens).map(Token::Is),
            Err(Asked::Ended) => {
                tracing::info!("The sign-in `{name}` ended.");
                all.remove(name);
                drop(all);
                self.forget(name);
                Ok(Token::Ended)
            }
            Err(Asked::Failed(fault)) => Err(fault),
        }
    }

    /// Where the tokens of the sign-in `name` come from, once one was asked for here.
    pub(crate) fn service(&self, name: &str) -> Option<String> {
        self.held().get(name).map(|own| own.service.tokens.clone())
    }

    /// The service did not take the access token of `name`; whether that was one, so a new one may
    /// help.
    pub(crate) fn refused(&self, name: &str) -> bool {
        self.held().get_mut(name).is_some_and(|own| own.access.take().is_some())
    }

    fn refreshed(
        &self,
        service: &SignIn,
        spent: &RefreshToken,
    ) -> Result<BasicTokenResponse, Asked> {
        let client = client(service, None).map_err(Asked::Failed)?;
        let ask = || client.exchange_refresh_token(spent).request(&|request| self.send(request));
        let answered = match ask() {
            // The service may have answered and spent the token (module doc).
            Err(RequestTokenError::Request(_lost)) => ask(),
            answered => answered,
        };
        answered.map_err(|error| sorted(&error))
    }

    /// Keeps the tokens of an answer, the refresh token first; the access token.
    fn take(
        &self,
        name: &str,
        own: &mut Held,
        tokens: &BasicTokenResponse,
    ) -> Result<Secret, Fault> {
        // A service that keeps the refresh token as it was sends none.
        if let Some(refresh) = tokens.refresh_token() {
            let refresh = Secret::new(refresh.secret().clone());
            if let Err(error) = self.secrets.store_secret(&file_name(name), &refresh) {
                tracing::error!("The sign-in `{name}` could not be stored: {}", error.kind());
            }
            own.refresh = Some(refresh);
        }
        if own.refresh.is_none() {
            return Err(fault(FaultKind::Failed, t!("sign_in.unfinished")));
        }
        let lasts = tokens.expires_in().unwrap_or(LASTS).saturating_sub(EARLY);
        let access = Secret::new(tokens.access_token().secret().clone());
        let lasts = i64::try_from(lasts.as_millis()).unwrap_or(i64::MAX);
        own.access = Some((copy(&access), clock() + TimeSpan::from_millis(lasts)));
        Ok(access)
    }

    /// Takes the first tokens of a sign-in.
    pub(crate) fn begin(&self, service: SignIn, tokens: &BasicTokenResponse) -> Result<(), Fault> {
        let name = service.secret.clone();
        let mut own = Held { service, refresh: None, access: None };
        self.take(&name, &mut own, tokens)?;
        let written = json_file::save_json(&self.file(&name), &Some(&own.service));
        let stored = self.secrets.load_secret(&file_name(&name));
        if written.is_err() || !matches!(stored, Ok(Some(_))) {
            self.forget(&name);
            return Err(fault(FaultKind::Failed, t!("sign_in.not_kept")));
        }
        self.held().insert(name, own);
        Ok(())
    }

    /// Keeps a sign-in that worked before this host: its refresh token, and where it is renewed.
    pub(crate) fn take_over(&self, service: &SignIn, refresh: &Secret) -> io::Result<()> {
        self.secrets.store_secret(&file_name(&service.secret), refresh)?;
        json_file::save_json(&self.file(&service.secret), &Some(service))
    }

    /// Forgets the sign-in `name` here.
    pub(crate) fn forget(&self, name: &str) {
        self.held().remove(name);
        if let Err(error) = self.secrets.forget_secret(&file_name(name)) {
            tracing::warn!("An ended sign-in stays with Windows: {}", error.kind());
        }
        if let Err(error) = std::fs::remove_file(self.file(name))
            && error.kind() != io::ErrorKind::NotFound
        {
            tracing::warn!("What was known of an ended sign-in stays: {error}");
        }
    }

    /// Ends the sign-in `name` at the service and forgets it, whatever the service answers.
    pub(crate) fn sign_out(&self, name: &str, may: MayDial<'_>) {
        // Loads it, should nobody have used it since the start.
        let _loaded = self.held().contains_key(name) || {
            let service = json_file::load_json::<Option<SignIn>>(&self.file(name)).value;
            let refresh = self.secrets.load_secret(&file_name(name)).ok().flatten();
            service.is_some_and(|service| {
                let own = Held { service, refresh, access: None };
                self.held().insert(name.to_owned(), own).is_none()
            })
        };
        let own = self.held().remove(name);
        if let Some(Held { service, refresh: Some(refresh), .. }) = own
            && may(&service.ends).is_ok()
        {
            let form = form_urlencoded::Serializer::new(String::new())
                .append_pair("client_id", &service.client)
                .append_pair("token", refresh.expose())
                .append_pair("token_type_hint", "refresh_token")
                .finish();
            let answered = self
                .line
                .agent()
                .post(&service.ends)
                .config()
                .timeout_global(Some(TRY))
                .build()
                .header("content-type", "application/x-www-form-urlencoded")
                .send(form);
            match answered {
                Ok(answer) if answer.status().is_success() => tracing::info!("Signed out."),
                Ok(answer) => tracing::warn!("Signed out here; the service: {}", answer.status()),
                Err(_unsent) => tracing::warn!("Signed out here; the service was not told."),
            }
        }
        self.forget(name);
    }

    /// Sends one request of `oauth2`.
    fn send(&self, request: HttpRequest) -> Result<HttpResponse, io::Error> {
        let agent = self.line.agent();
        let request = agent.configure_request(request).timeout_global(Some(TRY)).build();
        let answer = agent.run(request).map_err(io::Error::other)?;
        let (head, mut body) = answer.into_parts();
        let bytes = body.read_to_vec().map_err(io::Error::other)?;
        Ok(Response::from_parts(head, bytes))
    }
}

fn copy(secret: &Secret) -> Secret {
    Secret::new(secret.expose().to_owned())
}

/// How a request for tokens failed.
enum Asked {
    /// The service takes the grant no more.
    Ended,
    Failed(Fault),
}

/// Sorts `oauth2`'s error. Its own text may hold the answer's body, so none of it is kept.
fn sorted(error: &Failed) -> Asked {
    match error {
        RequestTokenError::ServerResponse(answer)
            if *answer.error() == BasicErrorResponseType::InvalidGrant =>
        {
            Asked::Ended
        }
        RequestTokenError::Request(_lost) => {
            Asked::Failed(fault(FaultKind::Unreachable, t!("sign_in.silent")))
        }
        _ => Asked::Failed(fault(FaultKind::Busy, t!("sign_in.busy"))),
    }
}

/// The client `oauth2` builds its requests with; `redirect` for the browser's part.
fn client(service: &SignIn, redirect: Option<String>) -> Result<Client, Fault> {
    let broken = |_error| fault(FaultKind::Failed, "The address of the sign-in is none");
    let client = BasicClient::new(ClientId::new(service.client.clone()))
        .set_auth_uri(AuthUrl::new(service.page.clone()).map_err(broken)?)
        .set_token_uri(TokenUrl::new(service.tokens.clone()).map_err(broken)?);
    Ok(match redirect {
        Some(redirect) => client.set_redirect_uri(RedirectUrl::new(redirect).map_err(broken)?),
        None => client,
    })
}

/// Has the user sign in (module doc). It returns once the browser came back.
pub(crate) fn sign_in(service: SignIn, own: &Own, work: &Work) -> Result<Blob, Fault> {
    for address in [&service.page, &service.tokens, &service.ends] {
        own.may_dial(address)?;
        own.may_tell(address, "sign-in", work)?;
    }
    let unstarted = |error: io::Error| fault(FaultKind::Failed, format!("{}", error.kind()));
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(unstarted)?;
    let port = listener.local_addr().map_err(unstarted)?.port();
    let client = client(&service, Some(format!("http://127.0.0.1:{port}{CALLBACK}")))?;
    let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
    let scopes = service.scope.split_whitespace().map(|scope| Scope::new(scope.to_owned()));
    let (address, state) = client
        .authorize_url(CsrfToken::new_random)
        .add_scopes(scopes)
        .set_pkce_challenge(challenge)
        .url();
    // Wakes the wait below out of `accept`.
    work.on_cancel(move || drop(TcpStream::connect((Ipv4Addr::LOCALHOST, port))));
    work.ask_app(Op::Open(Target::Url(address.into())))?;
    let (mut browser, came) = came_back(&listener, &state, work)?;
    drop(listener);
    let code = match came {
        Came::Code(code) => code,
        Came::Refused(why) => {
            say(&mut browser, t!("sign_in.page.none"), t!("sign_in.page.close"));
            let is_cancelled = why == "access_denied";
            let (kind, text) = if is_cancelled {
                (FaultKind::Declined, t!("sign_in.cancelled"))
            } else {
                (FaultKind::Failed, t!("sign_in.unfinished"))
            };
            return Err(fault(kind, text));
        }
    };
    let sign_ins = own.keep.sign_ins();
    let asked = client.exchange_code(code).set_pkce_verifier(verifier);
    let tokens = asked.request(&|request| sign_ins.send(request));
    let begun = tokens
        .map_err(|error| match sorted(&error) {
            Asked::Ended => fault(FaultKind::Failed, t!("sign_in.not_accepted")),
            Asked::Failed(fault) => fault,
        })
        .and_then(|tokens| own.keep.signed_in(service, &tokens));
    work.send(Event::SecretChanged(work.addon().to_owned()));
    match &begun {
        Ok(()) => say(&mut browser, t!("sign_in.page.done"), t!("sign_in.page.back")),
        Err(_) => say(&mut browser, t!("sign_in.page.failed"), t!("sign_in.page.back")),
    }
    begun.map(|()| Blob::default())
}

/// What the service sent the browser back with.
enum Came {
    Code(AuthorizationCode),
    Refused(String),
}

/// Waits for the redirect of this attempt (module doc).
fn came_back(
    listener: &TcpListener,
    state: &CsrfToken,
    work: &Work,
) -> Result<(TcpStream, Came), Fault> {
    loop {
        let accepted = listener.accept();
        work.check()?;
        let (mut browser, _) = accepted.map_err(|error| {
            fault(FaultKind::Failed, format!("The sign-in could not wait: {}", error.kind()))
        })?;
        match asked_for(&mut browser).and_then(|path| redirect(&path, state)) {
            Some(came) => return Ok((browser, came)),
            None => write(&mut browser, "404 Not Found", ""),
        }
    }
}

/// The path and query a request asks for; `None` for anything that is no `GET`.
fn asked_for(browser: &mut TcpStream) -> Option<String> {
    browser.set_read_timeout(Some(READ)).ok()?;
    browser.set_write_timeout(Some(READ)).ok()?;
    let mut head = Vec::new();
    let mut chunk = [0_u8; 1024];
    while !head.windows(4).any(|end| end == b"\r\n\r\n") {
        let read = browser.read(&mut chunk).ok().filter(|read| *read > 0)?;
        head.extend(chunk.get(..read)?);
        if head.len() > HEAD {
            return None;
        }
    }
    let head = String::from_utf8(head).ok()?;
    let mut line = head.lines().next()?.split(' ');
    (line.next()? == "GET").then_some(())?;
    line.next().map(str::to_owned)
}

/// The redirect in `path`, when it is this attempt's.
fn redirect(path: &str, state: &CsrfToken) -> Option<Came> {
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

/// Shows a page of a title and a line, in the browser's own light or dark colours.
fn say(browser: &mut TcpStream, title: &str, line: &str) {
    let page = format!(
        "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width\"><title>Backspin</title>\
         <style>:root{{color-scheme:light dark}}body{{font:16px/1.5 system-ui,sans-serif;\
         max-width:28rem;margin:20vh auto;padding:0 1rem}}h1{{font-size:1.5rem}}</style>\
         <h1>{title}</h1><p>{line}</p></html>"
    );
    write(browser, "200 OK", &page);
}

fn write(browser: &mut TcpStream, status: &str, body: &str) {
    let answer = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\
         Cache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    if let Err(error) = browser.write_all(answer.as_bytes()) {
        tracing::debug!("The browser went before its answer: {}", error.kind());
    }
}

#[cfg(test)]
mod tests {
    use ureq::http::Request;

    use super::*;

    /// Regression: a sign-in dialled whatever its service's name led to. Nothing goes out here: no
    /// computer has this address.
    #[test]
    fn a_sign_in_dials_only_where_an_add_on_may() {
        let scratch = crate::scratch::Scratch::new("sign-in-shut");
        let sign_ins = SignIns::new(scratch.paths.local_dir(), KeyStore::in_memory());
        let request = Request::post("http://0.0.0.0:9/token").body(Vec::new()).unwrap();
        let error = sign_ins.send(request).unwrap_err().to_string();
        assert!(error.contains("no address an add-on may reach"), "{error}");
    }

    #[test]
    fn only_the_callback_with_the_attempts_own_state_counts() {
        let state = CsrfToken::new("mine".to_owned());
        let code = |path: &str| match redirect(path, &state) {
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
            assert!(redirect(other, &state).is_none(), "{other}");
        }
        let refused = redirect("/callback?error=access_denied&state=mine", &state);
        assert!(matches!(refused, Some(Came::Refused(error)) if error == "access_denied"));
    }
}
