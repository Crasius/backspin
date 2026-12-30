//! What an NVENC session opens with beyond the config: the preset and the parts of it that decide
//! how much of the encode runs beside the encoder itself (`setup`, Preset and tuning). The
//! recorder opens [`NvencChoice::OURS`] and nothing else; the measurement of the others
//! (`tests/nvenc_gpu/variants_measure.rs`, feature `test-support`) says why.

use super::nvenc_sys::{
    Guid, NV_ENC_PRESET_P1_GUID, NV_ENC_PRESET_P2_GUID, NV_ENC_PRESET_P3_GUID,
    NV_ENC_PRESET_P4_GUID, NV_ENC_PRESET_P5_GUID, NV_ENC_PRESET_P6_GUID, NV_ENC_PRESET_P7_GUID,
};
use super::nvenc_sys_config::{BSP_ENABLE_AQ, BSP_ENABLE_TEMPORAL_AQ, NvEncRcParams};

/// The encoder's preset and what is changed in it; `None` leaves the preset's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NvencChoice {
    /// P1 (fastest) to P7 (best quality).
    pub preset: u8,
    /// `multiPass`: 0 one pass, 1 a first pass at a quarter of the resolution, 2 at the full one.
    pub multi_pass: Option<u32>,
    /// `enableAQ`: the quantizer follows the picture's detail.
    pub spatial_aq: Option<bool>,
    /// `enableTemporalAQ`: it follows what stays still too.
    pub temporal_aq: Option<bool>,
    /// The session opens for a QP delta map (`setup`, QP delta map).
    pub qp_map: bool,
}

impl NvencChoice {
    /// What the recorder opens.
    pub const OURS: Self =
        Self { preset: 4, multi_pass: None, spatial_aq: None, temporal_aq: None, qp_map: true };

    pub(super) const fn preset_guid(self) -> Guid {
        match self.preset {
            1 => NV_ENC_PRESET_P1_GUID,
            2 => NV_ENC_PRESET_P2_GUID,
            3 => NV_ENC_PRESET_P3_GUID,
            5 => NV_ENC_PRESET_P5_GUID,
            6 => NV_ENC_PRESET_P6_GUID,
            7 => NV_ENC_PRESET_P7_GUID,
            _ => NV_ENC_PRESET_P4_GUID,
        }
    }

    /// Changes the preset's rate control as chosen.
    pub(super) fn apply(self, rc: &mut NvEncRcParams) {
        if let Some(passes) = self.multi_pass {
            rc.multi_pass = passes;
        }
        for (asked, bit) in
            [(self.spatial_aq, BSP_ENABLE_AQ), (self.temporal_aq, BSP_ENABLE_TEMPORAL_AQ)]
        {
            match asked {
                Some(true) => rc.flags |= bit,
                Some(false) => rc.flags &= !bit,
                None => {}
            }
        }
    }
}
