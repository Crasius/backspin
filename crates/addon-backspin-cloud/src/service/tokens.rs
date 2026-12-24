//! The sign-in's two tokens (RFC 6749, the contract's Desktop section).
//!
//! - **The refresh token** lies in Windows' Credential Manager alone, under [`NAME`], a name no
//!   target id can spell, so it never meets an S3 target's keys (`bsp_cloud::KeyStore`).
//! - **The access token** lives in this process and is never written.
//!
//! **One refresh at a time.** A refresh spends the refresh token, and a spent one presented later
//! ends the whole sign-in. So the refresh runs under one lock: whoever needs a token waits for the
//! one on its way. The new refresh token is stored before the access token that came with it is
//! handed out; one the store did not take is kept in memory and offered to it again.
//!
//! **A refresh is not cut.** It is the one call a game that starts does not end: its lost answer
//! could cost the sign-in. It runs on a line of its own that is closed after it, and a try takes
//! [`TRY`] at most. A lost answer is asked for again at once, within the 30 seconds in which the
//! service takes the spent token once more.
//!
//! **`invalid_grant`** means the sign-in ended: both tokens go, and nothing signs in again until
//! the user asks.
//!
//! The requests are `oauth2`'s, a maintained client whose licence the project takes and which has
//! no HTTP client of its own here: it hands each request to the workspace's `ureq`. Its revocation
//! takes an `https` address only and cannot meet a test's service, so the one form of
//! [`Tokens::sign_out`] is written here.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use bsp_cloud::KeyStore;
use bsp_cloud::http::{Line, transport_error};
use bsp_cloud::secret::Secret;
use bsp_cloud::target::{Problem, TargetError};
use bsp_model::time::{Clock, TimeSpan, Timestamp};
use oauth2::basic::{BasicClient, BasicErrorResponse, BasicErrorResponseType, BasicTokenResponse};
use oauth2::url::form_urlencoded;
use oauth2::{
    AuthUrl, AuthorizationCode, ClientId, EndpointNotSet, EndpointSet, HttpRequest, HttpResponse,
    PkceCodeVerifier, RedirectUrl, RefreshToken, RequestTokenError, TokenResponse as _, TokenUrl,
};
use ureq::http::Response;

use super::{News, Refused, Tell};
use crate::hosts::Hosts;

/// The refresh token's name in the key store (module doc).
pub(crate) const NAME: &str = "backspin-cloud.sign-in";
/// The app's id at the service.
const CLIENT: &str = "backspin-desktop";
/// The longest one request for tokens takes (our own).
const TRY: Duration = Duration::from_secs(5);
/// An access token is renewed this long before it runs out (our own).
const EARLY: TimeSpan = TimeSpan::from_secs(60);
/// What an access token lasts when the service does not say.
const LASTS: Duration = Duration::from_secs(600);

/// The client of the sign-in with the service's two addresses.
pub(super) type Client =
    BasicClient<EndpointSet, EndpointNotSet, EndpointNotSet, EndpointNotSet, EndpointSet>;

/// An access token. It has no `Debug` (`bsp_cloud::secret`).
pub(crate) struct Access {
    token: Secret,
    /// It is not used from here on.
    until: Timestamp,
}

impl Access {
    /// The token itself, for the header of a call. Never format it anywhere else.
    pub(super) fn token(&self) -> &str {
        self.token.expose()
    }
}

#[derive(Default)]
struct Held {
    refresh: Option<Secret>,
    access: Option<Arc<Access>>,
    /// The key store did not take the refresh token yet.
    is_unsaved: bool,
}

/// The tokens (module doc).
pub(crate) struct Tokens {
    hosts: Hosts,
    keys: KeyStore,
    clock: Arc<dyn Clock>,
    line: Line,
    held: Mutex<Held>,
    /// Read without waiting for a refresh on its way.
    is_signed_in: AtomicBool,
    tell: Tell,
}

impl Tokens {
    /// The tokens of the sign-in `keys` holds, if it holds one.
    pub(crate) fn new(hosts: Hosts, keys: KeyStore, clock: Arc<dyn Clock>, tell: Tell) -> Self {
        let refresh = keys.load_secret(NAME).unwrap_or_else(|error| {
            tracing::warn!("The sign-in could not be read: {error}");
            None
        });
        Self {
            line: Line::new(hosts.https_only(), hosts.timeouts()),
            hosts,
            keys,
            clock,
            is_signed_in: AtomicBool::new(refresh.is_some()),
            held: Mutex::new(Held { refresh, ..Held::default() }),
            tell,
        }
    }

    pub(crate) fn hosts(&self) -> &Hosts {
        &self.hosts
    }

    pub(crate) fn is_signed_in(&self) -> bool {
        self.is_signed_in.load(Ordering::Acquire)
    }

    fn held(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// An access token that is good now, refreshed when the last one ran out (module doc).
    pub(crate) fn access(&self) -> Result<Arc<Access>, Refused> {
        let mut held = self.held();
        self.save(&mut held);
        if let Some(access) = &held.access
            && self.clock.now() < access.until
        {
            return Ok(Arc::clone(access));
        }
        let Some(refresh) = &held.refresh else { return Err(Refused::signed_out()) };
        let spent = RefreshToken::new(refresh.expose().to_owned());
        match self.refreshed(&spent) {
            Ok(tokens) => self.take(&mut held, &tokens),
            Err(Asked::Ended) => {
                tracing::info!("The sign-in at Backspin Cloud ended.");
                self.forget(&mut held);
                drop(held);
                (self.tell)(News::SignInEnded);
                Err(Refused::signed_out())
            }
            Err(Asked::Failed(error)) => Err(error.into()),
        }
    }

    /// The service did not take `access`: the next [`Self::access`] brings a new one.
    pub(super) fn refused(&self, access: &Arc<Access>) {
        self.held().access.take_if(|held| Arc::ptr_eq(held, access));
    }

    /// Takes the code of a browser's sign-in for the first tokens.
    pub(super) fn exchange(
        &self,
        client: &Client,
        code: AuthorizationCode,
        verifier: PkceCodeVerifier,
    ) -> Result<(), String> {
        let asked = client.exchange_code(code).set_pkce_verifier(verifier);
        let answered = asked.request(&|request| self.send(request));
        self.line.hang_up();
        let tokens = answered.map_err(|error| match sorted(&error) {
            Asked::Ended => "The sign-in was not accepted. Start it again.".to_owned(),
            Asked::Failed(error) => format!("The sign-in did not finish: {error}."),
        })?;
        let mut held = self.held();
        self.take(&mut held, &tokens).map_err(|refused| format!("{}.", refused.error))?;
        if held.is_unsaved {
            self.forget(&mut held);
            return Err("Windows' Credential Manager did not take the sign-in.".to_owned());
        }
        Ok(())
    }

    /// The client `oauth2` builds its requests with; `redirect` for the browser's part.
    pub(super) fn client(&self, redirect: Option<String>) -> Result<Client, TargetError> {
        let broken =
            |_error| TargetError::new(Problem::BadSetup, "the service's address cannot be called");
        let sign_in = AuthUrl::new(self.hosts.service("/connect/authorize")).map_err(broken)?;
        let tokens = TokenUrl::new(self.hosts.service("/connect/token")).map_err(broken)?;
        let client = BasicClient::new(ClientId::new(CLIENT.to_owned()))
            .set_auth_uri(sign_in)
            .set_token_uri(tokens);
        Ok(match redirect {
            Some(redirect) => client.set_redirect_uri(RedirectUrl::new(redirect).map_err(broken)?),
            None => client,
        })
    }

    fn refreshed(&self, spent: &RefreshToken) -> Result<BasicTokenResponse, Asked> {
        let client = self.client(None).map_err(Asked::Failed)?;
        let ask = || client.exchange_refresh_token(spent).request(&|request| self.send(request));
        let answered = match ask() {
            // The service may have answered and spent the token (module doc).
            Err(RequestTokenError::Request(_lost)) => ask(),
            answered => answered,
        };
        self.line.hang_up();
        answered.map_err(|error| sorted(&error))
    }

    /// Keeps the tokens of an answer: the refresh token stored first (module doc).
    fn take(&self, held: &mut Held, tokens: &BasicTokenResponse) -> Result<Arc<Access>, Refused> {
        let Some(refresh) = tokens.refresh_token() else {
            let what = "the service's answer holds no refresh token";
            return Err(TargetError::new(Problem::Busy, what).into());
        };
        held.refresh = Some(Secret::new(refresh.secret().clone()));
        held.is_unsaved = true;
        self.save(held);
        let lasts = tokens.expires_in().unwrap_or(LASTS);
        let lasts = TimeSpan::from_secs(i64::try_from(lasts.as_secs()).unwrap_or(0));
        let access = Arc::new(Access {
            token: Secret::new(tokens.access_token().secret().clone()),
            until: self.clock.now() + (lasts - EARLY).max(TimeSpan::ZERO),
        });
        held.access = Some(Arc::clone(&access));
        self.is_signed_in.store(true, Ordering::Release);
        Ok(access)
    }

    /// Offers a refresh token the key store does not hold yet to it.
    fn save(&self, held: &mut Held) {
        let Some(refresh) = held.refresh.as_ref().filter(|_| held.is_unsaved) else { return };
        match self.keys.store_secret(NAME, refresh) {
            Ok(()) => held.is_unsaved = false,
            Err(error) => tracing::warn!("The sign-in could not be stored: {error}"),
        }
    }

    /// Deletes both tokens here.
    fn forget(&self, held: &mut Held) {
        *held = Held::default();
        self.is_signed_in.store(false, Ordering::Release);
        if let Err(error) = self.keys.forget_secret(NAME) {
            tracing::warn!("The ended sign-in stays in the Credential Manager: {error}");
        }
    }

    /// Ends the refresh token at the service, then deletes both tokens, whatever it answered.
    pub(crate) fn sign_out(&self) {
        let mut held = self.held();
        if let Some(refresh) = &held.refresh {
            let form = form_urlencoded::Serializer::new(String::new())
                .append_pair("client_id", CLIENT)
                .append_pair("token", refresh.expose())
                .append_pair("token_type_hint", "refresh_token")
                .finish();
            let answered = self
                .line
                .agent()
                .post(self.hosts.service("/connect/revoke"))
                .config()
                .timeout_global(self.hosts.within(TRY))
                .build()
                .header("content-type", "application/x-www-form-urlencoded")
                .send(form);
            self.line.hang_up();
            match answered {
                Ok(answer) if answer.status().is_success() => tracing::info!("Signed out."),
                Ok(answer) => {
                    tracing::warn!("Signed out here; the service said {}.", answer.status());
                }
                Err(error) => {
                    let why = transport_error("Signing out", &error);
                    tracing::warn!("Signed out here; the service was not told: {why}");
                }
            }
        }
        self.forget(&mut held);
    }

    /// Sends one request of `oauth2` on the workspace's client.
    fn send(&self, request: HttpRequest) -> Result<HttpResponse, TargetError> {
        let what = "Signing in";
        let agent = self.line.agent();
        let request =
            agent.configure_request(request).timeout_global(self.hosts.within(TRY)).build();
        let answer = agent.run(request).map_err(|error| transport_error(what, &error))?;
        let (head, mut body) = answer.into_parts();
        let bytes = body.read_to_vec().map_err(|error| transport_error(what, &error))?;
        Ok(Response::from_parts(head, bytes))
    }
}

/// How a request for tokens failed.
enum Asked {
    /// The service takes the grant no more.
    Ended,
    Failed(TargetError),
}

/// Sorts `oauth2`'s error. Its own text may hold the answer's body, so none of it is kept.
fn sorted(error: &RequestTokenError<TargetError, BasicErrorResponse>) -> Asked {
    match error {
        RequestTokenError::ServerResponse(answer)
            if *answer.error() == BasicErrorResponseType::InvalidGrant =>
        {
            Asked::Ended
        }
        RequestTokenError::Request(error) => Asked::Failed(error.clone()),
        _ => Asked::Failed(TargetError::new(Problem::Busy, "the service cannot sign you in now")),
    }
}

#[cfg(test)]
mod tests {
    use bsp_cloud::TargetId;

    use super::*;

    #[test]
    fn the_sign_ins_name_is_no_target_id() {
        assert!(TargetId::new(NAME).is_none(), "an S3 target can never be named like it");
    }
}
