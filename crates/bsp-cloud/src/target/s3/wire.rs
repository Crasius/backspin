//! The HTTP side of the S3 target: one `ureq` agent, one kept connection, the workspace's
//! timeouts (`crate::http`, Timeouts) and our own words for every failure (`crate::http`: no
//! redirect, no proxy, `https` unless the target is the loopback test server). A redirect is
//! sorted as "the bucket is somewhere else" (`super::answer`).
//!
//! # No secret in an error
//! `ureq`'s own error texts can hold the request's URL, which carries the signature. So the
//! text of a failure before an answer is `crate::http::transport_error`'s, built from the
//! error's kind alone, and every text passes [`Wire::scrubbed`], which blanks the keys should a
//! service have echoed one.

use std::io::{Cursor, Read};

use bsp_i18n::{Kept, Text, text};
use rusty_s3::Credentials;
use ureq::http::request::Builder;
use ureq::http::{HeaderMap, Request};
use ureq::{Body, SendBody};

use super::answer::{describe, error_in, problem_of};
use crate::http::{Line, read_into, read_text, retry_after, transport_error};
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
    pub what: Text,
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
    pub fn text(mut self, what: Text) -> Result<String, TargetError> {
        read_text(&mut self.body).ok_or_else(|| {
            TargetError::of_call(Problem::Unreachable, what, text!("why.answer_broke_off"))
        })
    }

    /// Fills `into` from the body; how many bytes came.
    pub fn read_into(self, what: Text, into: &mut [u8]) -> Result<usize, TargetError> {
        read_into(what, self.body, into)
    }
}

/// The agent of one S3 target and the keys it signs with (module doc).
pub(super) struct Wire {
    line: Line,
    credentials: Credentials,
}

impl Wire {
    pub fn new(keys: &S3Keys, line: Line) -> Self {
        Self { line, credentials: Credentials::new(keys.access_key_id(), keys.secret_key()) }
    }

    pub fn credentials(&self) -> &Credentials {
        &self.credentials
    }

    /// `what` without the keys, should it hold one (module doc, No secret in an error). A key can
    /// only be in what the service sent, which is the same in every language.
    pub fn scrubbed(&self, what: Kept) -> Kept {
        let text = what.source();
        let keys = [self.credentials.key(), self.credentials.secret()];
        if keys.iter().any(|key| text.contains(key)) {
            keys.iter().fold(text, |text, key| text.replace(key, "[key]")).into()
        } else {
            what
        }
    }

    /// Closes every connection and fails the calls in flight (`crate::http`, Hanging up).
    pub fn hang_up(&self) {
        self.line.hang_up();
    }

    /// Sends `call`; an answer with a status of 300 or above is the failure it names.
    pub fn send(&self, call: Call<'_>) -> Result<Answer, TargetError> {
        let what = call.what;
        self.exchange(call)
            .map_err(|mut error| {
                error.what = self.scrubbed(error.what);
                error
            })
            .inspect_err(|error| tracing::debug!("{} failed: {error}", what.source()))
    }

    fn exchange(&self, call: Call<'_>) -> Result<Answer, TargetError> {
        let Call { what, method, url, headers, payload } = call;
        let mut request = Request::builder().method(method).uri(url);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let agent = self.line.agent();
        let run = |request: Builder, body: SendBody<'_>| {
            let request = request.body(body).map_err(|_| {
                TargetError::of_call(Problem::BadSetup, what, text!("why.no_request"))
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
