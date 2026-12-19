//! The calling process's GPU scheduling priority class (`D3DKMT_SCHEDULINGPRIORITYCLASS`): the
//! class the kernel's graphics scheduler gives every GPU context of the process, set by
//! `D3DKMTSetProcessSchedulingPriorityClass` and read by `D3DKMTGetProcessSchedulingPriorityClass`
//! \[docs\]. Both take a process handle; this module passes only the pseudo handle of the calling
//! process, so it never touches another process (rule `anticheat`, AC-01).
#![expect(unsafe_code, reason = "the D3DKMT thunks that set and read the process's GPU class")]

use std::fmt;

use windows::Wdk::Graphics::Direct3D::{
    D3DKMT_SCHEDULINGPRIORITYCLASS, D3DKMTGetProcessSchedulingPriorityClass,
    D3DKMTSetProcessSchedulingPriorityClass,
};
use windows::Win32::Foundation::{E_UNEXPECTED, HANDLE};
use windows::Win32::System::Threading::GetCurrentProcess;

use crate::error::{CallContext, GpuError};

/// A GPU scheduling priority class, in the kernel's order (`D3DKMT_SCHEDULINGPRIORITYCLASS_IDLE`
/// is 0, `_REALTIME` 5) \[docs\].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GpuClass {
    Idle = 0,
    BelowNormal = 1,
    Normal = 2,
    AboveNormal = 3,
    High = 4,
    Realtime = 5,
}

impl GpuClass {
    const ALL: [Self; 6] = [
        Self::Idle,
        Self::BelowNormal,
        Self::Normal,
        Self::AboveNormal,
        Self::High,
        Self::Realtime,
    ];

    fn raw(self) -> D3DKMT_SCHEDULINGPRIORITYCLASS {
        D3DKMT_SCHEDULINGPRIORITYCLASS(self as i32)
    }

    fn from_raw(raw: D3DKMT_SCHEDULINGPRIORITYCLASS) -> Option<Self> {
        Self::ALL.into_iter().find(|class| class.raw() == raw)
    }
}

impl fmt::Display for GpuClass {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Idle => "idle",
            Self::BelowNormal => "below normal",
            Self::Normal => "normal",
            Self::AboveNormal => "above normal",
            Self::High => "high",
            Self::Realtime => "realtime",
        })
    }
}

/// Gives the calling process's GPU contexts `class`.
pub fn set_gpu_class(class: GpuClass) -> Result<(), GpuError> {
    let process = this_process();
    // SAFETY: the pseudo handle of this process and a value of the documented enum.
    unsafe { D3DKMTSetProcessSchedulingPriorityClass(process, class.raw()) }
        .ok()
        .context("D3DKMTSetProcessSchedulingPriorityClass")
}

/// The calling process's GPU class.
pub fn gpu_class() -> Result<GpuClass, GpuError> {
    let process = this_process();
    let mut raw = D3DKMT_SCHEDULINGPRIORITYCLASS::default();
    // SAFETY: the pseudo handle of this process; `raw` is a valid local the call writes.
    unsafe { D3DKMTGetProcessSchedulingPriorityClass(process, &raw mut raw) }
        .ok()
        .context("D3DKMTGetProcessSchedulingPriorityClass")?;
    GpuClass::from_raw(raw).ok_or(GpuError::Call {
        call: "D3DKMTGetProcessSchedulingPriorityClass",
        source: windows::core::Error::new(E_UNEXPECTED, format!("unknown class {}", raw.0)),
    })
}

fn this_process() -> HANDLE {
    // SAFETY: no preconditions; the pseudo handle needs no closing.
    unsafe { GetCurrentProcess() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classes_keep_the_kernel_order() {
        for (index, class) in (0..).zip(GpuClass::ALL) {
            assert_eq!(class.raw(), D3DKMT_SCHEDULINGPRIORITYCLASS(index));
            assert_eq!(GpuClass::from_raw(class.raw()), Some(class));
        }
        assert_eq!(GpuClass::from_raw(D3DKMT_SCHEDULINGPRIORITYCLASS(6)), None);
        assert_eq!(GpuClass::BelowNormal.to_string(), "below normal");
    }
}
