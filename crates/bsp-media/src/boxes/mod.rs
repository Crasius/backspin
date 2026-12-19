//! ISO base media file format boxes at the byte level (ISO/IEC 14496-12, 4.2): a big-endian
//! writer that back-patches box sizes ([`BoxBuf`]) and a bounds-checked reader for box bodies
//! ([`Reader`], [`children`]). The box layouts themselves live with their writers (`write/`) and
//! parsers (`read/`).

mod read;
mod write;

pub(crate) use read::{Reader, children, parse_header};
pub(crate) use write::BoxBuf;

/// A four-character box or brand code.
pub(crate) type FourCc = [u8; 4];

/// Seconds from the MP4 epoch (1904-01-01 UTC) to the Unix epoch.
pub(crate) const MP4_EPOCH_OFFSET_SECS: i64 = 2_082_844_800;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_boxes_round_trip_with_patched_sizes() {
        let mut w = BoxBuf::new();
        let outer = w.open(*b"moov");
        let inner = w.open_full(*b"mvhd", 1, 0x00_0001);
        w.u64(7);
        w.close(inner).unwrap();
        let free = w.open(*b"free");
        w.bytes(b"abc");
        w.close(free).unwrap();
        w.close(outer).unwrap();
        let bytes = w.as_slice();
        assert_eq!(bytes.len(), 8 + (12 + 8) + (8 + 3));

        let mut r = Reader::new(bytes);
        let header = parse_header(&mut r).unwrap();
        assert_eq!((header.kind, header.size), (*b"moov", Some(39)));
        let body = r.bytes(31).unwrap();
        let kids: Vec<_> = children(body).collect::<Result<_, _>>().unwrap();
        assert_eq!(kids.len(), 2);
        assert_eq!(kids[0].0, *b"mvhd");
        let mut mvhd = Reader::new(kids[0].1);
        assert_eq!((mvhd.full_header().unwrap(), mvhd.u64().unwrap()), ((1, 1), 7));
        assert_eq!(kids[1], (*b"free", &b"abc"[..]));
    }

    #[test]
    fn children_of_garbage_end_in_an_error_not_a_panic() {
        // A size smaller than the header, a size past the end, and a header cut short.
        for bytes in
            [&[0, 0, 0, 4, b'a', b'b', b'c', b'd'][..], &[0, 0, 0, 99, 1, 2, 3, 4], &[0, 0]]
        {
            assert!(children(bytes).any(|c| c.is_err()), "{bytes:?}");
        }
        assert_eq!(children(&[]).count(), 0);
    }
}
