//! The HTTP side of the S3 target: the kept connections of its place, the workspace's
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
use ureq::http::{HeaderMap, Request, StatusCode};
use ureq::{Body, SendBody};

use super::answer::{describe, error_in, problem_of};
use crate::http::{
    Calls, Line, Lines, Ranged, fetch_range, read_range, read_text, retry_after, transport_error,
};
use crate::secret::S3Keys;
use crate::target::{ByteRange, Cut, Problem, RemoteRef, Sink, TargetError};

/// What a request sends after its head.
pub(super) enum Payload<'a> {
    None,
    /// Nothing, and what ends the call.
    Until(&'a Cut),
    Bytes(&'a [u8]),
    /// A reader, the number of bytes it gives, and what ends the call.
    Stream(&'a mut (dyn Read + Send), u64, Option<&'a Cut>),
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

/// An answer with a status below 300. It holds its line until it is read or dropped.
pub(super) struct Answer {
    status: StatusCode,
    headers: HeaderMap,
    body: Body,
    line: Line,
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

    /// Fills `into` with the bytes of `asked` from that place on; how many came.
    pub fn read_range(
        self,
        what: Text,
        asked: (&RemoteRef, u64),
        into: &mut [u8],
    ) -> Result<usize, TargetError> {
        let Self { status, headers, body, line } = self;
        let read = read_range(what, (status, &headers), body, (asked, into));
        drop(line);
        read
    }

    /// Hands the bytes of the `asked` range to `into` as they come.
    pub fn fetch_range(
        self,
        what: Text,
        asked: (&RemoteRef, ByteRange),
        into: &mut dyn Sink,
    ) -> Result<u64, TargetError> {
        let Self { status, headers, body, line } = self;
        let fetched = fetch_range(what, (status, &headers), body, (asked, into));
        drop(line);
        fetched
    }

    /// The bytes of the `asked` range, read as they are wanted.
    pub fn opened(self, what: Text, asked: (&RemoteRef, ByteRange)) -> Result<Opened, TargetError> {
        let Self { status, headers, body, line } = self;
        let bytes = Ranged::new(what, (status, &headers), body, asked)?;
        Ok(Opened { bytes, _line: line })
    }
}

/// Bytes that are being read. The line goes back after them.
pub(super) struct Opened {
    bytes: Ranged,
    _line: Line,
}

impl Read for Opened {
    fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
        self.bytes.read(into)
    }
}

/// The calls of one S3 target and the keys it signs them with (module doc).
pub(super) struct Wire {
    calls: Calls,
    /// Host and port of its endpoint.
    server: String,
    credentials: Credentials,
}

impl Wire {
    pub fn new(keys: &S3Keys, server: String, lines: &Lines) -> Self {
        let credentials = Credentials::new(keys.access_key_id(), keys.secret_key());
        Self { calls: lines.calls(), server, credentials }
    }

    /// The same over other lines.
    pub fn over(self, lines: &Lines) -> Self {
        Self { calls: lines.calls(), ..self }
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

    /// Fails the calls in flight ([`Calls::hang_up`]).
    pub fn hang_up(&self) {
        self.calls.hang_up();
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
        let line = self.calls.line(&self.server);
        let run = |request: Builder, body: SendBody<'_>| {
            let request = request.body(body).map_err(|_| {
                TargetError::of_call(Problem::BadSetup, what, text!("why.no_request"))
            })?;
            line.agent().run(request).map_err(|error| transport_error(what, &error))
        };
        let response = match payload {
            Payload::None => run(request, SendBody::none()),
            Payload::Until(cut) => {
                cut.holds(line.ends());
                run(request, SendBody::none())
            }
            Payload::Bytes(bytes) => {
                request = request.header("content-length", bytes.len());
                run(request, SendBody::from_reader(&mut Cursor::new(bytes)))
            }
            Payload::Stream(reader, len, cut) => {
                if let Some(cut) = cut {
                    cut.holds(line.ends());
                }
                request = request.header("content-length", len);
                run(request, SendBody::from_reader(reader))
            }
        }?;
        let (head, mut body) = response.into_parts();
        if head.status.as_u16() < 300 {
            return Ok(Answer { status: head.status, headers: head.headers, body, line });
        }
        let status = head.status.as_u16();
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
