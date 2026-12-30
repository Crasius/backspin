//! Memory that begins at a page's border ([`Pages`]): a file read without the system's cache can be
//! read right into it.

/// No sector of a drive is larger.
pub(crate) const PAGE: usize = 4 << 10;

/// Bytes from a page's border on; none before the first use.
#[derive(Default)]
pub(crate) struct Pages {
    /// One page longer than it is used.
    bytes: Vec<u8>,
}

impl Pages {
    /// `len` bytes of it, the same ones each time; what they hold is what was put there.
    pub(crate) fn of(&mut self, len: usize) -> &mut [u8] {
        if self.bytes.len() < len + PAGE {
            self.bytes = vec![0; len + PAGE];
        }
        let from = self.bytes.as_ptr().align_offset(PAGE).min(PAGE);
        self.bytes.get_mut(from..from + len).unwrap_or_default()
    }

    /// The first `len` bytes; none when there are not as many.
    pub(crate) fn first(&self, len: usize) -> &[u8] {
        let from = self.bytes.as_ptr().align_offset(PAGE).min(PAGE);
        self.bytes.get(from..from + len).unwrap_or_default()
    }
}

/// Whether a file can be read right into `bytes`, from `at` on, without the system's cache.
pub(crate) fn is_direct(bytes: &[u8], at: u64) -> bool {
    bytes.len() >= PAGE
        && bytes.as_ptr().align_offset(PAGE) == 0
        && u64::try_from(PAGE).is_ok_and(|page| at.is_multiple_of(page))
}
