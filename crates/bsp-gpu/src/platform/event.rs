//! One event query: whether the card is past a point of the immediate context's work, asked
//! without flushing or waiting.
#![expect(unsafe_code, reason = "ending a D3D11 query")]

use windows::Win32::Graphics::Direct3D11::{D3D11_QUERY_EVENT, ID3D11Query};
use windows::core::BOOL;

use super::device::{DeviceRemoval, GpuDevice};
use super::timer::{create_query, get_data, get_data_with};
use crate::error::GpuError;

pub(crate) struct EventQuery(ID3D11Query);

impl EventQuery {
    pub(crate) fn new(device: &GpuDevice) -> Result<Self, GpuError> {
        create_query(device, D3D11_QUERY_EVENT).map(Self)
    }

    /// Puts the point behind everything queued so far.
    pub(crate) fn mark(&self, device: &GpuDevice) {
        // SAFETY: an event query of this device, which has only an end.
        unsafe { device.context().End(&self.0) };
    }

    /// Whether the card is past the point, as far as the driver knows by itself: it learns of it with
    /// the next work it is given.
    pub(crate) fn is_past(&self, device: &GpuDevice) -> bool {
        let mut passed = BOOL(0);
        is_past(get_data(device, &self.0, &mut passed), || device.removal())
    }

    /// [`Self::is_past`], with the work that is queued sent and the card asked.
    pub(crate) fn is_past_now(&self, device: &GpuDevice) -> bool {
        let mut passed = BOOL(0);
        is_past(get_data_with(device, &self.0, &mut passed, 0), || device.removal())
    }
}

/// What the answer to a query says: one that cannot be read is no answer, unless the device is gone,
/// which does nothing any more.
fn is_past<E>(answer: Result<bool, E>, removal: impl FnOnce() -> Option<DeviceRemoval>) -> bool {
    answer.unwrap_or_else(|_unread| removal().is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Regression: a query that could not be read counted as the card's answer, and Windows got a
    /// surface back that was still to be read.
    #[test]
    fn only_an_answer_or_the_devices_end_says_that_the_card_is_past() {
        for (answer, removal, past) in [
            (Ok(true), None, true),
            (Ok(false), None, false),
            (Err(()), None, false),
            (Err(()), Some(DeviceRemoval::Hung), true),
        ] {
            assert_eq!(is_past(answer, || removal), past, "{answer:?} {removal:?}");
        }
    }
}
