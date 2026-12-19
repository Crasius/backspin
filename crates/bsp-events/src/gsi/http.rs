//! A small, bounded HTTP/1.1 request-head parser for the GSI listener: exactly what CS2's POSTs
//! need and no more (rule `desktop`, Network: no HTTP crate in the recorder's crates). Request line and headers at most
//! 8 KiB, bodies by `Content-Length` only (at most 1 MiB), keep-alive by the HTTP/1.1 default or
//! the `Connection` header, `Expect: 100-continue` honoured (HTTP clients built on curl send it
//! for large bodies and wait for the interim response). Chunked bodies are refused.
#![warn(clippy::string_slice, clippy::indexing_slicing)]

/// The request line and headers end within this many bytes.
pub(crate) const MAX_HEAD: usize = 8 * 1024;
/// The largest body the listener reads; GSI payloads of our config are a few KB.
pub(crate) const MAX_BODY: usize = 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Method {
    Post,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Persistence {
    KeepAlive,
    Close,
}

/// A parsed request line and header block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RequestHead {
    /// Bytes of the head, the blank line included; the body starts here.
    pub(crate) len: usize,
    pub(crate) method: Method,
    pub(crate) content_length: Option<usize>,
    pub(crate) persistence: Persistence,
    pub(crate) expect_continue: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HeadError {
    /// No blank line within [`MAX_HEAD`] bytes.
    TooLarge,
    Malformed,
    /// A `Transfer-Encoding` header: only `Content-Length` bodies are read.
    UnsupportedEncoding,
    BadContentLength,
}

/// Parses the head at the start of `buf`: `Ok(None)` while it is incomplete.
pub(crate) fn parse_head(buf: &[u8]) -> Result<Option<RequestHead>, HeadError> {
    let window = buf.get(..MAX_HEAD.min(buf.len())).unwrap_or(buf);
    let Some(end) = window.windows(4).position(|w| w == b"\r\n\r\n") else {
        return if buf.len() >= MAX_HEAD { Err(HeadError::TooLarge) } else { Ok(None) };
    };
    let text = buf.get(..end).ok_or(HeadError::Malformed)?;
    let text = std::str::from_utf8(text).map_err(|_| HeadError::Malformed)?;
    let mut lines = text.split("\r\n");
    let request_line = lines.next().ok_or(HeadError::Malformed)?;
    let mut parts = request_line.split(' ');
    let (Some(method), Some(target), Some(version), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(HeadError::Malformed);
    };
    let mut persistence = match version {
        "HTTP/1.1" => Persistence::KeepAlive,
        "HTTP/1.0" => Persistence::Close,
        _ => return Err(HeadError::Malformed),
    };
    if method.is_empty() || target.is_empty() {
        return Err(HeadError::Malformed);
    }
    let mut content_length = None;
    let mut expect_continue = false;
    for line in lines {
        if line.starts_with([' ', '\t']) {
            // Obsolete line folding (RFC 9112, 5.2).
            return Err(HeadError::Malformed);
        }
        let (name, value) = line.split_once(':').ok_or(HeadError::Malformed)?;
        let value = value.trim_matches([' ', '\t']);
        if name.eq_ignore_ascii_case("content-length") {
            let length = parse_length(value)?;
            if content_length.is_some_and(|known| known != length) {
                return Err(HeadError::BadContentLength);
            }
            content_length = Some(length);
        } else if name.eq_ignore_ascii_case("transfer-encoding") {
            return Err(HeadError::UnsupportedEncoding);
        } else if name.eq_ignore_ascii_case("connection") {
            for token in value.split(',').map(str::trim) {
                if token.eq_ignore_ascii_case("close") {
                    persistence = Persistence::Close;
                } else if token.eq_ignore_ascii_case("keep-alive") {
                    persistence = Persistence::KeepAlive;
                }
            }
        } else if name.eq_ignore_ascii_case("expect") {
            expect_continue = value.eq_ignore_ascii_case("100-continue");
        }
    }
    let method = if method == "POST" { Method::Post } else { Method::Other };
    Ok(Some(RequestHead { len: end + 4, method, content_length, persistence, expect_continue }))
}

fn parse_length(value: &str) -> Result<usize, HeadError> {
    if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
        return Err(HeadError::BadContentLength);
    }
    value.parse().map_err(|_| HeadError::BadContentLength)
}

/// The responses the listener sends; bodies are always empty.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Status {
    Ok,
    Continue,
    BadRequest,
    Unauthorized,
    MethodNotAllowed,
    LengthRequired,
    PayloadTooLarge,
    HeaderTooLarge,
    NotImplemented,
}

impl Status {
    pub(crate) fn for_error(error: HeadError) -> Self {
        match error {
            HeadError::TooLarge => Self::HeaderTooLarge,
            HeadError::Malformed | HeadError::BadContentLength => Self::BadRequest,
            HeadError::UnsupportedEncoding => Self::NotImplemented,
        }
    }

    /// The status line and headers.
    pub(crate) fn response(self, persistence: Persistence) -> &'static [u8] {
        match (self, persistence) {
            (Self::Continue, _) => b"HTTP/1.1 100 Continue\r\n\r\n",
            (Self::Ok, Persistence::KeepAlive) => b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n",
            (Self::Ok, Persistence::Close) => {
                b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            }
            (Self::BadRequest, Persistence::KeepAlive) => {
                b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n"
            }
            (Self::BadRequest, Persistence::Close) => {
                b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            }
            (Self::Unauthorized, Persistence::KeepAlive) => {
                b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\n\r\n"
            }
            (Self::Unauthorized, Persistence::Close) => {
                b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            }
            (Self::MethodNotAllowed, _) => {
                b"HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            }
            (Self::LengthRequired, _) => {
                b"HTTP/1.1 411 Length Required\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            }
            (Self::PayloadTooLarge, _) => {
                b"HTTP/1.1 413 Content Too Large\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            }
            (Self::HeaderTooLarge, _) => {
                b"HTTP/1.1 431 Request Header Fields Too Large\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            }
            (Self::NotImplemented, _) => {
                b"HTTP/1.1 501 Not Implemented\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn head(text: &str) -> Result<Option<RequestHead>, HeadError> {
        parse_head(text.as_bytes())
    }

    #[test]
    fn a_gsi_post_parses_with_its_length_and_keep_alive() {
        let request = "POST / HTTP/1.1\r\nHost: 127.0.0.1:52317\r\nContent-Type: application/json\r\n\
                       Content-Length: 42\r\n\r\n{\"provider\"";
        let parsed = head(request).unwrap().unwrap();
        assert_eq!(parsed.method, Method::Post);
        assert_eq!(parsed.content_length, Some(42));
        assert_eq!(parsed.persistence, Persistence::KeepAlive);
        assert!(!parsed.expect_continue);
        assert_eq!(&request.as_bytes()[parsed.len..], b"{\"provider\"");
    }

    #[test]
    fn an_incomplete_head_asks_for_more_and_an_endless_one_is_refused() {
        assert_eq!(head("POST / HTTP/1.1\r\nContent-Len"), Ok(None));
        let endless = format!("POST / HTTP/1.1\r\nX: {}", "a".repeat(MAX_HEAD));
        assert_eq!(head(&endless), Err(HeadError::TooLarge));
    }

    #[test]
    fn connection_expect_and_version_set_how_the_request_is_served() {
        let close = head("POST / HTTP/1.1\r\nConnection: close\r\nContent-Length: 0\r\n\r\n");
        assert_eq!(close.unwrap().unwrap().persistence, Persistence::Close);
        let old = head("POST / HTTP/1.0\r\nContent-Length: 0\r\n\r\n").unwrap().unwrap();
        assert_eq!(old.persistence, Persistence::Close);
        let kept = head("POST / HTTP/1.0\r\nconnection: Keep-Alive\r\n\r\n").unwrap().unwrap();
        assert_eq!(kept.persistence, Persistence::KeepAlive);
        let wait = head("POST / HTTP/1.1\r\nExpect: 100-continue\r\nContent-Length: 5\r\n\r\n");
        assert!(wait.unwrap().unwrap().expect_continue);
        let get = head("GET / HTTP/1.1\r\n\r\n").unwrap().unwrap();
        assert_eq!((get.method, get.content_length), (Method::Other, None));
    }

    #[test]
    fn malformed_heads_and_lengths_are_errors() {
        let cases = [
            ("POST /\r\n\r\n", HeadError::Malformed),
            ("POST / HTTP/2\r\n\r\n", HeadError::Malformed),
            ("POST / HTTP/1.1 extra\r\n\r\n", HeadError::Malformed),
            ("POST / HTTP/1.1\r\nno colon\r\n\r\n", HeadError::Malformed),
            ("POST / HTTP/1.1\r\nA: b\r\n folded\r\n\r\n", HeadError::Malformed),
            ("POST / HTTP/1.1\r\nContent-Length: -1\r\n\r\n", HeadError::BadContentLength),
            ("POST / HTTP/1.1\r\nContent-Length: +5\r\n\r\n", HeadError::BadContentLength),
            (
                "POST / HTTP/1.1\r\nContent-Length: 99999999999999999999999\r\n\r\n",
                HeadError::BadContentLength,
            ),
            (
                "POST / HTTP/1.1\r\nContent-Length: 5\r\nContent-Length: 6\r\n\r\n",
                HeadError::BadContentLength,
            ),
            (
                "POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n",
                HeadError::UnsupportedEncoding,
            ),
        ];
        for (request, error) in cases {
            assert_eq!(head(request), Err(error), "{request:?}");
        }
        assert_eq!(parse_head(b"POST / HTTP/1.1\r\nX: \xff\r\n\r\n"), Err(HeadError::Malformed));
    }
}
