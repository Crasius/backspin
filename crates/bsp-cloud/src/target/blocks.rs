//! A range of a stored object for whoever reads it at a pace of their own ([`super::Target::open`]), at
//! a target that gives ranges alone ([`Blocks`]), and what a reader's failure was ([`failure_of`]).

use std::io::{self, Read};

use bsp_i18n::{Text, text};

use super::{ByteRange, Problem, RemoteRef, Target, TargetError};
use crate::http::io_error;

/// Bytes asked for at once (our own).
const BLOCK: usize = 1 << 20;

/// The range, one block of it in memory.
pub(super) struct Blocks<'a, T: ?Sized> {
    target: &'a T,
    remote: &'a RemoteRef,
    left: ByteRange,
    held: Vec<u8>,
    /// How much of `held` was read.
    at: usize,
}

impl<'a, T: Target + ?Sized> Blocks<'a, T> {
    pub(super) const fn new(target: &'a T, remote: &'a RemoteRef, range: ByteRange) -> Self {
        Self { target, remote, left: range, held: Vec::new(), at: 0 }
    }

    /// Fills `held` with the next block.
    fn next(&mut self) -> Result<(), TargetError> {
        let len = usize::try_from(self.left.len).unwrap_or(usize::MAX).min(BLOCK);
        self.at = 0;
        self.held.resize(len, 0);
        let read = self.target.read(self.remote, self.left, &mut self.held)?;
        self.held.truncate(read);
        if read == 0 {
            return Err(TargetError::new(Problem::PastEnd, text!("copy.ends_early")));
        }
        self.left = self.left.from(u64::try_from(read).unwrap_or(0));
        Ok(())
    }
}

impl<T: Target + ?Sized> Read for Blocks<'_, T> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        if self.at >= self.held.len() {
            if self.left.len == 0 || into.is_empty() {
                return Ok(0);
            }
            self.next().map_err(io::Error::other)?;
        }
        let there = self.held.get(self.at..).unwrap_or_default();
        let count = there.len().min(into.len());
        if let (Some(into), Some(there)) = (into.get_mut(..count), there.get(..count)) {
            into.copy_from_slice(there);
        }
        self.at += count;
        Ok(count)
    }
}

/// Why a reader of [`super::Target::open`] failed: the target's own word, or a broken line.
pub fn failure_of(what: Text, error: &io::Error) -> TargetError {
    let told = error.get_ref().and_then(|inner| inner.downcast_ref::<TargetError>());
    told.cloned().unwrap_or_else(|| io_error(what, error))
}
