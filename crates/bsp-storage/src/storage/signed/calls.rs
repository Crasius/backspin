//! The calls to the store of a place whose addresses the add-on signs (`super`, The addresses): where
//! an object is read from, and what the store's answers mean.

use backspin_contract::storage::ReadAddress;
use bsp_cloud::http::{Line, read_text, retry_after, transport_error};
use bsp_cloud::target::{ByteRange, Cut, Problem, RemoteRef, TargetError};
use bsp_cloud::verify::bare_etag;
use bsp_i18n::{Kept, Text, kept, text};
use ureq::SendBody;
use ureq::http::{Request, Response};

use super::{SignedTarget, lock};

/// Which address of an object a call wants.
#[derive(Clone, Copy)]
pub(super) enum Wanted<'a> {
    /// Any that holds.
    Held,
    /// One the add-on says now, with what the store has now.
    New,
    /// Any but this one, which the store refused.
    Not(&'a str),
}

impl Wanted<'_> {
    fn will_do(self, address: &str) -> bool {
        match self {
            Self::Held => true,
            Self::New => false,
            Self::Not(refused) => refused != address,
        }
    }
}

/// The call that reads.
pub(super) const READ: Text = text!("storage.call.read");

#[expect(clippy::multiple_inherent_impl, reason = "the target's part for its store")]
impl SignedTarget {
    /// The address `object` is read from: the one at hand while it holds, if it will do.
    pub(super) fn read_address(
        &self,
        object: &str,
        wanted: Wanted<'_>,
    ) -> Result<ReadAddress, TargetError> {
        let slot = self.shared.slot(object);
        let mut held = lock(&slot.0);
        if let Some((address, until)) = &*held
            && wanted.will_do(&address.url)
            && self.shared.0.clock.now() < *until
        {
            return Ok(address.clone());
        }
        let address: ReadAddress = self.call(text!("storage.call.ask"), "read", (object,))?;
        self.checked(&address.url)?;
        *held = Some((address.clone(), self.shared.until(address.holds)));
        Ok(address)
    }

    /// Sends `request` to the store with `body`; an answer of 300 or above is the failure it
    /// names, with its status. `cut` ends the call. The answer comes with its line, which goes back once
    /// it is read.
    pub(super) fn store(
        &self,
        what: Text,
        request: ureq::http::request::Builder,
        (body, cut): (SendBody<'_>, Option<&Cut>),
    ) -> Result<(Response<ureq::Body>, Line), (u16, TargetError)> {
        let request = request.body(body).map_err(|_error| (0, self.foreign()))?;
        let server = request.uri().authority().map_or("", |own| own.as_str()).to_owned();
        let line = self.store.line(&server);
        if let Some(cut) = cut {
            cut.holds(line.ends());
        }
        let answer = line.agent().run(request);
        let mut answer = answer.map_err(|error| (0, transport_error(what, &error)))?;
        let status = answer.status();
        if status.is_success() {
            return Ok((answer, line));
        }
        // Its text may name what was signed, so it is only read to keep the connection.
        let _unread = read_text(answer.body_mut());
        let (problem, words): (_, Kept) = match status.as_u16() {
            400 => (Problem::Damaged, text!("storage.store.not_taken").into()),
            // The address ran out, 401 or 403 by the store; the caller asks for a new one.
            401 | 403 => (Problem::Busy, text!("storage.store.address_over").into()),
            404 => (Problem::Missing, kept!("storage.store.missing", name = &self.name)),
            412 => (Problem::Replaced, text!("storage.store.replaced").into()),
            416 => (Problem::PastEnd, text!("storage.store.ends_before").into()),
            408 | 429 | 500.. => (Problem::Busy, text!("storage.store.busy").into()),
            _ => (Problem::Rejected, text!("storage.store.refused").into()),
        };
        let words = kept!("storage.store.answered", why = words, status = status.as_u16());
        let mut error = TargetError::of_call(problem, what, words);
        let wait = answer.headers().get("retry-after").and_then(|value| value.to_str().ok());
        error.retry_after = retry_after(wait);
        Err((status.as_u16(), error))
    }

    /// What a read came to; an object that is gone is told.
    pub(super) fn told_of<T>(&self, read: Result<T, TargetError>) -> Result<T, TargetError> {
        if read.as_ref().is_err_and(|error| error.is(Problem::Missing)) {
            (self.shared.0.gone)();
        }
        read
    }

    /// The answer to a request for `range`, which is not empty, and its line; `cut` ends the call.
    pub(super) fn range_of(
        &self,
        remote: &RemoteRef,
        range: ByteRange,
        cut: Option<&Cut>,
    ) -> Result<(Response<ureq::Body>, Line), TargetError> {
        let last = range.start.saturating_add(range.len).saturating_sub(1);
        let get = |url: &str| {
            let mut request =
                Request::get(url).header("range", format!("bytes={}-{last}", range.start));
            if let Some(etag) = &remote.etag {
                request = request.header("if-match", format!("\"{}\"", bare_etag(etag)));
            }
            self.store(READ, request, (SendBody::none(), cut))
        };
        let address = self.read_address(&remote.object, Wanted::Held)?.url;
        let answer = match get(&address) {
            // The address ran out before its time: a new one, once. Of several reads that find it
            // so, the first asks for it.
            Err((401 | 403, _refused)) => {
                get(&self.read_address(&remote.object, Wanted::Not(&address))?.url)
            }
            answer => answer,
        };
        answer.map_err(|(_status, error)| error)
    }
}
