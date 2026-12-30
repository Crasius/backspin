//! Drivers whose decoder is known to crash or to draw a wrong picture. A clip that would run on one
//! is refused with the sentence that helps ("update the graphics driver"), before a decoder is made.
//!
//! The list is what concerns our codecs and our way of decoding, an array of pictures, in the one
//! Chromium keeps for the same Windows interface (`gpu/config/gpu_driver_bug_list.json`, the entry's
//! number beside each line here; read on 30 December 2026). An entry that only turns off a feature we
//! do not use is left out. Every card has a newer driver than the ones named, or never had a good
//! one: nothing here waits for a check of ours.

use bsp_gpu::AdapterInfo;
use bsp_model::clip::VideoCodec;

/// The vendors' PCI ids.
const NVIDIA: u32 = 0x10de;
const AMD: u32 = 0x1002;
const INTEL: u32 = 0x8086;

/// A driver's version as Windows writes it: four numbers of 16 bits.
const fn version(a: u16, b: u16, c: u16, d: u16) -> u64 {
    (a as u64) << 48 | (b as u64) << 32 | (c as u64) << 16 | d as u64
}

/// NVIDIA's own number of a driver (`451.48` is 45148): the last five digits of Windows' version.
const fn nvidia(driver: u64) -> u64 {
    (driver >> 16 & 0xffff) % 10 * 10_000 + (driver & 0xffff)
}

/// Whether `codec` may not be decoded on `card` with the driver it has (module doc). A driver that
/// names no version is trusted: DXGI answers for every card this app decodes on.
pub(crate) fn is_faulty(card: &AdapterInfo, codec: VideoCodec) -> bool {
    let AdapterInfo { vendor, device, driver, .. } = *card;
    let major = driver >> 48;
    if driver == 0 {
        return false;
    }
    match vendor {
        // 328: crashes.
        NVIDIA => nvidia(driver) < 45_148,
        // 354.
        AMD => device == 0x98e4 && (24..=27).contains(&major),
        INTEL => {
            // Meteor Lake and Arrow Lake (`gpu_util.cc`, `GetIntelGpuSeriesType`).
            let is_core_ultra = matches!(device & 0xff00, 0x7d00 | 0xb600);
            // 352: no driver of this one works.
            device == 0x0166
                // 353.
                || (device == 0x8a56 && (26..=27).contains(&major))
                // 465: crashes.
                || (matches!(device, 0x9a49 | 0x9a78) && driver == version(27, 20, 100, 8439))
                // 450: artifacts in an array of pictures.
                || (is_core_ultra
                    && (version(32, 0, 101, 6079)..=version(32, 0, 101, 6971)).contains(&driver))
                // 420: crashes.
                || (codec == VideoCodec::Hevc
                    && (version(20, 19, 15, 4284)..=version(20, 19, 15, 5172)).contains(&driver))
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use bsp_model::units::ByteSize;

    use super::*;

    fn card(vendor: u32, device: u32, driver: u64) -> AdapterInfo {
        let dedicated_memory = ByteSize::from_bytes(0);
        AdapterInfo { name: "Card".to_owned(), luid: 1, vendor, device, dedicated_memory, driver }
    }

    #[test]
    fn a_driver_known_to_crash_is_refused_and_the_next_one_is_not() {
        let any = VideoCodec::Av1;
        // 451.22 and 451.48, 32.0.15.6109 (561.09).
        for (driver, wanted) in [
            (version(27, 21, 14, 5122), true),
            (version(27, 21, 14, 5148), false),
            (version(32, 0, 15, 6109), false),
        ] {
            assert_eq!(is_faulty(&card(NVIDIA, 0x2b85, driver), any), wanted, "{driver:#x}");
        }
        let artifacts =
            |device, build| is_faulty(&card(INTEL, device, version(32, 0, 101, build)), any);
        assert!(artifacts(0x7d55, 6079) && artifacts(0xb640, 6971));
        assert!(!artifacts(0x7d55, 6972) && !artifacts(0x56a0, 6500), "a fixed one, another card");
        let old = card(INTEL, 0x5916, version(20, 19, 15, 4300));
        assert!(is_faulty(&old, VideoCodec::Hevc) && !is_faulty(&old, VideoCodec::H264));
        assert!(is_faulty(&card(AMD, 0x98e4, version(26, 20, 1, 1)), any));
        assert!(!is_faulty(&card(AMD, 0x13c0, version(32, 0, 1, 1)), any));
        assert!(!is_faulty(&card(NVIDIA, 0x2b85, 0), any), "a driver without a version");
    }
}
