//! COM apartment membership of a thread, undone on drop.

use std::marker::PhantomData;

use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};

use super::os_error;
use crate::error::AudioError;

/// This thread's place in the multithreaded apartment. WASAPI, the `MMDevice` API and the AAC
/// encoder MFT all work from the MTA, and process-loopback activation calls back on an MTA
/// thread. A thread that is already single-threaded (an app's UI thread) keeps its apartment;
/// the guard then does not uninitialise on drop. Not `Send`: COM membership is per thread.
pub(crate) struct Apartment {
    joined: bool,
    _per_thread: PhantomData<*const ()>,
}

impl Apartment {
    pub(crate) fn enter() -> Result<Self, AudioError> {
        // SAFETY: no reserved pointer; CoInitializeEx may be called on any thread.
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if hr == RPC_E_CHANGED_MODE {
            return Ok(Self { joined: false, _per_thread: PhantomData });
        }
        // S_OK and S_FALSE (already a member) both need a matching CoUninitialize.
        hr.ok().map_err(os_error("CoInitializeEx"))?;
        Ok(Self { joined: true, _per_thread: PhantomData })
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        if self.joined {
            // SAFETY: balances the successful CoInitializeEx of `enter` on this thread (the
            // guard is not Send); every COM object of the owner is released before the guard.
            unsafe { CoUninitialize() };
        }
    }
}
