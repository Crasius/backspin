//! The HTTP side of the S3 target: one `ureq` agent, one kept connection, the workspace's
//! timeouts (`crate::http`, Timeouts) and our own words for every failure (`crate::http`: no
//! redirect, no proxy, `https` unless the target is the loopback test server). A redirect is
//! sorted as "the bucket is somewhere else" (`super::answer`).
//!
//! # Hanging up
//! [`Wire::hang_up`] shuts the agent down, which closes its connections and fails a call
//! blocked on one in another thread at once \[docs: `ureq::Agent::shutdown`\], and puts a new
//! agent in its place for the calls after.
//!
//! # No secret in an error
//! `ureq`'s own error texts can hold the request's URL, which carries the signature. So the
//! text of a failure before an answer is `crate::http::transport_error`'s, built from the
//! error's kind alone, and every text passes [`Wire::scrubbed`], which blanks the keys should a
//! service have echoed one.

use std::io::{Cursor, Read};
use std::sync::{Mutex, PoisonError};

use rusty_s3::Credentials;
use ureq::http::request::Builder;
use ureq::http::{HeaderMap, Request};
use ureq::{Agent, Body, SendBody};

use super::answer::{describe, error_in, problem_of, retry_after};
use crate::http::{self, Timeouts, io_error, read_text, transport_error};
use crate::secret::S3Keys;
use crate::target::{Problem, TargetError};

/// What a request sends after its head.
pub(super) enum Payload<'a> {
    None,
    Bytes(&'a [u8]),
    /// A reader and the number of bytes it gives.
    Stream(&'a mut (dyn Read + Send), u64),
}

/// One request: its method, its signed URL, and the headers that were signed with it.
pub(super) struct Call<'a> {
    /// What the call does, for the error text ("Sending a part").
    pub what: &'static str,
    pub method: &'static str,
    pub url: String,
    pub headers: &'a [(&'a str, &'a str)],
    pub payload: Payload<'a>,
}

/// An answer with a status below 300.
pub(super) struct Answer {
    pub status: u16,
    pub headers: HeaderMap,
    body: Body,
}

impl Answer {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name)?.to_str().ok()
    }

    /// The body as text, for the XML answers.
    pub fn text(mut self, what: &str) -> Result<String, TargetError> {
        read_text(&mut self.body).ok_or_else(|| {
            TargetError::new(Problem::Unreachable, format!("{what}: the answer broke off"))
        })
    }

    /// Fills `into` from the body; how many bytes came.
    pub fn read_into(self, what: &str, into: &mut [u8]) -> Result<usize, TargetError> {
        let mut reader = self.body.into_reader();
        let mut filled = 0;
        while let Some(rest) = into.get_mut(filled..).filter(|rest| !rest.is_empty()) {
            match reader.read(rest) {
                Ok(0) => break,
                Ok(read) => filled += read,
                Err(error) => return Err(io_error(what, &error)),
            }
        }
        Ok(filled)
    }
}

/// The agent of one S3 target and the keys it signs with (module doc).
pub(super) struct Wire {
    agent: Mutex<Agent>,
    credentials: Credentials,
    https_only: bool,
    timeouts: Timeouts,
}

impl Wire {
    pub fn new(keys: &S3Keys, https_only: bool, timeouts: Timeouts) -> Self {
        Self {
            agent: Mutex::new(http::agent_bounded(https_only, timeouts)),
            credentials: Credentials::new(keys.access_key_id(), keys.secret_key()),
            https_only,
            timeouts,
        }
    }

    pub fn credentials(&self) -> &Credentials {
        &self.credentials
    }

    /// `text` without the keys, should it hold one (module doc, No secret in an error).
    pub fn scrubbed(&self, text: String) -> String {
        let keys = [self.credentials.key(), self.credentials.secret()];
        if keys.iter().any(|key| text.contains(key)) {
            keys.iter().fold(text, |text, key| text.replace(key, "[key]"))
        } else {
            text
        }
    }

    fn agent(&self) -> Agent {
        self.agent.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Closes every connection and fails the calls in flight (module doc, Hanging up).
    pub fn hang_up(&self) {
        let fresh = http::agent_bounded(self.https_only, self.timeouts);
        let old = {
            let mut agent = self.agent.lock().unwrap_or_else(PoisonError::into_inner);
            std::mem::replace(&mut *agent, fresh)
        };
        old.shutdown();
    }

    /// Sends `call`; an answer with a status of 300 or above is the failure it names.
    pub fn send(&self, call: Call<'_>) -> Result<Answer, TargetError> {
        let what = call.what;
        self.exchange(call)
            .map_err(|mut error| {
                error.what = self.scrubbed(error.what);
                error
            })
            .inspect_err(|error| tracing::debug!("{what} failed: {error}"))
    }

    fn exchange(&self, call: Call<'_>) -> Result<Answer, TargetError> {
        let Call { what, method, url, headers, payload } = call;
        let mut request = Request::builder().method(method).uri(url);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let agent = self.agent();
        let run = |request: Builder, body: SendBody<'_>| {
            let request = request.body(body).map_err(|_| {
                let why = format!("{what}: the request could not be built");
                TargetError::new(Problem::BadSetup, why)
            })?;
            agent.run(request).map_err(|error| transport_error(what, &error))
        };
        let response = match payload {
            Payload::None => run(request, SendBody::none()),
            Payload::Bytes(bytes) => {
                request = request.header("content-length", bytes.len());
                run(request, SendBody::from_reader(&mut Cursor::new(bytes)))
            }
            Payload::Stream(reader, len) => {
                request = request.header("content-length", len);
                run(request, SendBody::from_reader(reader))
            }
        }?;
        let (head, mut body) = response.into_parts();
        let status = head.status.as_u16();
        if status < 300 {
            return Ok(Answer { status, headers: head.headers, body });
        }
        let text = read_text(&mut body).unwrap_or_default();
        let wait = retry_after(head.headers.get("retry-after").and_then(|v| v.to_str().ok()));
        let mut error = error_in(what, status, &text).unwrap_or_else(|| {
            let problem = problem_of(status, None);
            TargetError::new(problem, describe(what, problem, status, (None, None)))
        });
        error.retry_after = wait;
        Err(error)
    }
}
