//! A small, bounded HTTP/1.1 response reader for the poll client: exactly what a GET to a local
//! JSON API needs and no more (rule `desktop`, Network: no HTTP crate in the recorder's crates). The status line and
//! headers end within [`MAX_HEAD`]; the body is framed by `Content-Length`, by
//! `Transfer-Encoding: chunked`, or with neither by the end of the connection, and a body over
//! [`MAX_BODY`] is refused. Riot does not document which framing the game client uses, so all
//! three read [untested against the game].
//!
//! The reader is pure: the client appends what the socket gives to a buffer and asks again
//! ([`parse_head`], then [`body`]) until the response is complete. A response keeps the
//! connection for the next request unless it says `Connection: close`, is HTTP/1.0 without
//! `keep-alive`, or ran to the end of the connection.
#![warn(clippy::string_slice, clippy::indexing_slicing)]

/// The status line and headers end within this many bytes (our own cap).
pub(crate) const MAX_HEAD: usize = 8 * 1024;
/// The largest body read (our own cap): a match's event list is a few hundred short objects.
pub(crate) const MAX_BODY: usize = 1024 * 1024;
/// The longest chunk-size line or trailer line.
const MAX_LINE: usize = 1024;

/// How the body ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Framing {
    Length(usize),
    Chunked,
    UntilClose,
}

/// A parsed status line and header block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ResponseHead {
    /// Bytes of the head, the blank line included; the body starts here.
    pub(crate) len: usize,
    pub(crate) status: u16,
    pub(crate) framing: Framing,
    /// The connection may carry the next request.
    pub(crate) keep_alive: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ResponseError {
    /// No blank line within [`MAX_HEAD`] bytes.
    HeadTooLarge,
    BodyTooLarge,
    Malformed,
}

/// Parses the head at the start of `buf`: `Ok(None)` while it is incomplete.
pub(crate) fn parse_head(buf: &[u8]) -> Result<Option<ResponseHead>, ResponseError> {
    let window = buf.get(..MAX_HEAD.min(buf.len())).unwrap_or(buf);
    let Some(end) = window.windows(4).position(|w| w == b"\r\n\r\n") else {
        return if buf.len() >= MAX_HEAD { Err(ResponseError::HeadTooLarge) } else { Ok(None) };
    };
    let text = buf.get(..end).ok_or(ResponseError::Malformed)?;
    let text = std::str::from_utf8(text).map_err(|_| ResponseError::Malformed)?;
    let mut lines = text.split("\r\n");
    let mut status_line = lines.next().ok_or(ResponseError::Malformed)?.splitn(3, ' ');
    let mut keep_alive = match status_line.next() {
        Some("HTTP/1.1") => true,
        Some("HTTP/1.0") => false,
        _ => return Err(ResponseError::Malformed),
    };
    let status = status_line.next().ok_or(ResponseError::Malformed)?;
    if status.len() != 3 || !status.bytes().all(|b| b.is_ascii_digit()) {
        return Err(ResponseError::Malformed);
    }
    let status: u16 = status.parse().map_err(|_| ResponseError::Malformed)?;
    let mut length = None;
    let mut chunked = false;
    for line in lines {
        if line.starts_with([' ', '\t']) {
            // Obsolete line folding (RFC 9112, 5.2).
            return Err(ResponseError::Malformed);
        }
        let (name, value) = line.split_once(':').ok_or(ResponseError::Malformed)?;
        let value = value.trim_matches([' ', '\t']);
        if name.eq_ignore_ascii_case("content-length") {
            let parsed = parse_length(value)?;
            if length.is_some_and(|known| known != parsed) {
                return Err(ResponseError::Malformed);
            }
            length = Some(parsed);
        } else if name.eq_ignore_ascii_case("transfer-encoding") {
            // Only `chunked` is read, and it must be the last coding (RFC 9112, 6.1).
            let last = value.rsplit(',').next().map(str::trim);
            if !last.is_some_and(|coding| coding.eq_ignore_ascii_case("chunked")) {
                return Err(ResponseError::Malformed);
            }
            chunked = true;
        } else if name.eq_ignore_ascii_case("connection") {
            for token in value.split(',').map(str::trim) {
                if token.eq_ignore_ascii_case("close") {
                    keep_alive = false;
                } else if token.eq_ignore_ascii_case("keep-alive") {
                    keep_alive = true;
                }
            }
        }
    }
    let framing = match (status, chunked, length) {
        // 1xx, 204 and 304 never carry a body (RFC 9112, 6.3).
        (100..=199 | 204 | 304, _, _) => Framing::Length(0),
        // Transfer-Encoding wins over Content-Length (RFC 9112, 6.3, rule 3).
        (_, true, _) => Framing::Chunked,
        (_, false, Some(len)) if len > MAX_BODY => return Err(ResponseError::BodyTooLarge),
        (_, false, Some(len)) => Framing::Length(len),
        (_, false, None) => Framing::UntilClose,
    };
    if framing == Framing::UntilClose {
        keep_alive = false;
    }
    Ok(Some(ResponseHead { len: end + 4, status, framing, keep_alive }))
}

fn parse_length(value: &str) -> Result<usize, ResponseError> {
    if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
        return Err(ResponseError::Malformed);
    }
    value.parse().map_err(|_| ResponseError::BodyTooLarge)
}

/// The body of the response whose head is `head`, once `buf` holds all of it: the body goes into
/// `out` and the bytes of the whole response are returned. `Ok(None)` while it is incomplete;
/// `closed` says the connection ended, which completes an [`Framing::UntilClose`] body.
pub(crate) fn body(
    buf: &[u8],
    head: &ResponseHead,
    closed: bool,
    out: &mut Vec<u8>,
) -> Result<Option<usize>, ResponseError> {
    out.clear();
    let rest = buf.get(head.len..).ok_or(ResponseError::Malformed)?;
    let used = match head.framing {
        Framing::Length(len) => {
            let Some(body) = rest.get(..len) else { return Ok(None) };
            out.extend_from_slice(body);
            len
        }
        Framing::Chunked => match chunked(rest, out)? {
            Some(used) => used,
            None => return Ok(None),
        },
        Framing::UntilClose if rest.len() > MAX_BODY => return Err(ResponseError::BodyTooLarge),
        Framing::UntilClose if closed => {
            out.extend_from_slice(rest);
            rest.len()
        }
        Framing::UntilClose => return Ok(None),
    };
    Ok(Some(head.len + used))
}

/// Decodes a chunked body at the start of `data` into `out` (RFC 9112, 7.1); the bytes it used,
/// trailers included, or `None` while it is incomplete. Chunk extensions and trailers are read
/// past and dropped.
fn chunked(data: &[u8], out: &mut Vec<u8>) -> Result<Option<usize>, ResponseError> {
    let mut at = 0;
    loop {
        let Some(line) = line_at(data, at)? else { return Ok(None) };
        let size = line.split(|b| *b == b';').next().unwrap_or_default();
        let size = std::str::from_utf8(size).map_err(|_| ResponseError::Malformed)?.trim();
        if size.is_empty() || size.len() > 8 || !size.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(ResponseError::Malformed);
        }
        let size = usize::from_str_radix(size, 16).map_err(|_| ResponseError::Malformed)?;
        at += line.len() + 2;
        if size == 0 {
            return trailers(data, at);
        }
        if out.len() + size > MAX_BODY {
            return Err(ResponseError::BodyTooLarge);
        }
        let Some(chunk) = data.get(at..at + size + 2) else { return Ok(None) };
        let (bytes, end) = chunk.split_at(size);
        if end != b"\r\n" {
            return Err(ResponseError::Malformed);
        }
        out.extend_from_slice(bytes);
        at += size + 2;
    }
}

/// Reads past the trailer lines after the last chunk up to the blank line; the bytes used.
fn trailers(data: &[u8], mut at: usize) -> Result<Option<usize>, ResponseError> {
    let start = at;
    loop {
        let Some(line) = line_at(data, at)? else { return Ok(None) };
        at += line.len() + 2;
        if line.is_empty() {
            return Ok(Some(at));
        }
        if at - start > MAX_HEAD {
            return Err(ResponseError::HeadTooLarge);
        }
    }
}

/// The line starting at `at` without its CRLF, `None` until the CRLF arrived.
fn line_at(data: &[u8], at: usize) -> Result<Option<&[u8]>, ResponseError> {
    let rest = data.get(at..).unwrap_or_default();
    let window = rest.get(..rest.len().min(MAX_LINE + 2)).unwrap_or(rest);
    match window.windows(2).position(|w| w == b"\r\n") {
        Some(end) => Ok(rest.get(..end)),
        None if rest.len() >= MAX_LINE + 2 => Err(ResponseError::Malformed),
        None => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn head(text: &str) -> Result<Option<ResponseHead>, ResponseError> {
        parse_head(text.as_bytes())
    }

    /// The body of a complete `response`, with the bytes it used.
    fn read(response: &[u8], closed: bool) -> Result<Option<(Vec<u8>, usize)>, ResponseError> {
        let Some(head) = parse_head(response)? else { return Ok(None) };
        let mut out = Vec::new();
        Ok(body(response, &head, closed, &mut out)?.map(|used| (out, used)))
    }

    #[test]
    fn a_length_framed_response_reads_its_body_and_keeps_the_connection() {
        let response = b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 13\r\n\r\n{\"Events\":[]}HTTP/1.1";
        let parsed = parse_head(response).unwrap().unwrap();
        assert_eq!(
            (parsed.status, parsed.framing, parsed.keep_alive),
            (200, Framing::Length(13), true)
        );
        let (body, used) = read(response, false).unwrap().unwrap();
        assert_eq!(body, b"{\"Events\":[]}");
        assert_eq!(&response[used..], b"HTTP/1.1", "the next response starts here");
        assert_eq!(read(&response[..60], false), Ok(None), "the head is not all there yet");
        assert_eq!(read(&response[..75], false), Ok(None), "the body is not all there yet");
    }

    #[test]
    fn a_chunked_body_with_extensions_and_trailers_decodes() {
        let response = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n\
                         4;name=value\r\n{\"a\"\r\n3\r\n:1}\r\n0\r\nX-Trailer: 1\r\n\r\nNEXT";
        let (body, used) = read(response, false).unwrap().unwrap();
        assert_eq!(body, b"{\"a\":1}");
        assert_eq!(&response[used..], b"NEXT");
        for cut in 48..response.len() - 4 {
            assert_eq!(read(&response[..cut], false), Ok(None), "cut at {cut}");
        }
    }

    #[test]
    fn a_body_without_framing_ends_with_the_connection() {
        let response = b"HTTP/1.1 200 OK\r\nConnection: keep-alive\r\n\r\n\"Riot Tuxedo#TXC1\"";
        let parsed = parse_head(response).unwrap().unwrap();
        assert_eq!((parsed.framing, parsed.keep_alive), (Framing::UntilClose, false));
        assert_eq!(read(response, false), Ok(None));
        let (body, _) = read(response, true).unwrap().unwrap();
        assert_eq!(body, b"\"Riot Tuxedo#TXC1\"");
    }

    #[test]
    fn version_connection_and_empty_statuses_set_how_the_response_is_read() {
        let close = head("HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 0\r\n\r\n");
        assert!(!close.unwrap().unwrap().keep_alive);
        let old = head("HTTP/1.0 200 OK\r\nContent-Length: 0\r\n\r\n").unwrap().unwrap();
        assert!(!old.keep_alive);
        let kept = head("HTTP/1.0 200 OK\r\nconnection: Keep-Alive\r\nContent-Length: 0\r\n\r\n");
        assert!(kept.unwrap().unwrap().keep_alive);
        let empty = head("HTTP/1.1 204 No Content\r\n\r\n").unwrap().unwrap();
        assert_eq!((empty.framing, empty.keep_alive), (Framing::Length(0), true));
        let missing = head("HTTP/1.1 404 \r\nContent-Length: 2\r\n\r\n").unwrap().unwrap();
        assert_eq!(missing.status, 404, "an empty reason phrase");
    }

    #[test]
    fn malformed_and_oversized_responses_are_errors() {
        let cases = [
            ("HTTP/2 200 OK\r\n\r\n", ResponseError::Malformed),
            ("HTTP/1.1 20 OK\r\n\r\n", ResponseError::Malformed),
            ("HTTP/1.1 2000 OK\r\n\r\n", ResponseError::Malformed),
            ("HTTP/1.1 200 OK\r\nno colon\r\n\r\n", ResponseError::Malformed),
            ("HTTP/1.1 200 OK\r\nA: b\r\n folded\r\n\r\n", ResponseError::Malformed),
            ("HTTP/1.1 200 OK\r\nContent-Length: -1\r\n\r\n", ResponseError::Malformed),
            (
                "HTTP/1.1 200 OK\r\nContent-Length: 5\r\nContent-Length: 6\r\n\r\n",
                ResponseError::Malformed,
            ),
            ("HTTP/1.1 200 OK\r\nTransfer-Encoding: gzip\r\n\r\n", ResponseError::Malformed),
            ("HTTP/1.1 200 OK\r\nContent-Length: 1048577\r\n\r\n", ResponseError::BodyTooLarge),
            (
                "HTTP/1.1 200 OK\r\nContent-Length: 99999999999999999999999\r\n\r\n",
                ResponseError::BodyTooLarge,
            ),
        ];
        for (response, error) in cases {
            assert_eq!(head(response), Err(error), "{response:?}");
        }
        let endless = format!("HTTP/1.1 200 OK\r\nX: {}", "a".repeat(MAX_HEAD));
        assert_eq!(head(&endless), Err(ResponseError::HeadTooLarge));
        assert_eq!(head("HTTP/1.1 200 OK\r\nContent-Le"), Ok(None));

        let bad_chunks: [&[u8]; 4] = [
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\n",
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nabc\r\n",
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n123456789\r\n",
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n100001\r\n",
        ];
        let errors = bad_chunks.map(|response| read(response, false));
        let expected = [
            Err(ResponseError::Malformed),
            Err(ResponseError::Malformed),
            Err(ResponseError::Malformed),
            Err(ResponseError::BodyTooLarge),
        ];
        assert_eq!(errors, expected);
        let mut endless_line = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec();
        endless_line.extend(std::iter::repeat_n(b'1', MAX_LINE + 2));
        assert_eq!(read(&endless_line, false), Err(ResponseError::Malformed));
        let mut long_until_close = b"HTTP/1.1 200 OK\r\n\r\n".to_vec();
        long_until_close.resize(long_until_close.len() + MAX_BODY + 1, b' ');
        assert_eq!(read(&long_until_close, false), Err(ResponseError::BodyTooLarge));
    }
}
