//! The RAM's speed, from the firmware's own list of the PC's parts (SMBIOS): Windows' API for the
//! amount of RAM does not say it.

use windows_sys::Win32::System::SystemInformation::{GetSystemFirmwareTable, RSMB};

/// The speed the RAM runs at, in MHz as it is sold ("DDR4-3600"); `None` where the firmware does
/// not say.
pub fn memory_mhz() -> Option<u32> {
    // SAFETY: no buffer and a size of 0 only ask for the size.
    let size = unsafe { GetSystemFirmwareTable(RSMB, 0, std::ptr::null_mut(), 0) };
    let mut table = vec![0_u8; usize::try_from(size).ok()?];
    // SAFETY: the buffer is a local of `size` bytes, which the call does not write past.
    let written = unsafe { GetSystemFirmwareTable(RSMB, 0, table.as_mut_ptr(), size) };
    // Windows' own header of 8 bytes comes first.
    speed(table.get(8..usize::try_from(written).ok()?)?)
}

/// The slowest speed among the RAM modules listed in `structures`: they all run at that one.
fn speed(mut structures: &[u8]) -> Option<u32> {
    const MEMORY_DEVICE: u8 = 17;
    let mut slowest: Option<u32> = None;
    // Each: its kind, the length of its fields, the fields, then texts that end in two zeros.
    while let Some(fields) = structures.get(1).and_then(|len| structures.get(..usize::from(*len)))
        && fields.len() >= 4
    {
        if fields.first() == Some(&MEMORY_DEVICE) {
            slowest = slowest.into_iter().chain(module(fields)).min();
        }
        let texts = structures.get(fields.len()..).unwrap_or_default();
        let Some(end) = texts.windows(2).position(|pair| pair == [0, 0]) else { break };
        structures = texts.get(end + 2..).unwrap_or_default();
    }
    slowest
}

/// The speed one module runs at, or else its own; `None` for an empty slot.
fn module(fields: &[u8]) -> Option<u32> {
    let word = |at: usize| {
        let bytes = fields.get(at..at + 2)?.try_into().ok()?;
        Some(u16::from_le_bytes(bytes)).filter(|word| *word != 0)
    };
    // A speed that does not fit its word stands in a wider field further on.
    let mhz = |at: usize, wide: usize| match word(at)? {
        u16::MAX => Some(u32::from_le_bytes(fields.get(wide..wide + 4)?.try_into().ok()?)),
        speed => Some(u32::from(speed)),
    };
    word(0x0C)?;
    mhz(0x20, 0x58).or_else(|| mhz(0x15, 0x54))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A structure of `kind` with `body` after its header, and its empty text table.
    fn structure(kind: u8, body: &[u8]) -> Vec<u8> {
        let mut bytes = vec![kind, u8::try_from(body.len() + 4).unwrap(), 0, 0];
        bytes.extend_from_slice(body);
        bytes.extend_from_slice(&[0, 0]);
        bytes
    }

    /// A RAM slot of SMBIOS 2.7: its size, the module's own speed and the one it runs at.
    fn slot(size: u16, rated: u16, runs_at: u16) -> Vec<u8> {
        let mut body = [0_u8; 0x22 - 4];
        body[0x0C - 4..0x0E - 4].copy_from_slice(&size.to_le_bytes());
        body[0x15 - 4..0x17 - 4].copy_from_slice(&rated.to_le_bytes());
        body[0x20 - 4..0x22 - 4].copy_from_slice(&runs_at.to_le_bytes());
        structure(17, &body)
    }

    #[test]
    fn the_ram_runs_at_its_configured_speed_and_an_empty_slot_says_nothing() {
        let bios = [1, 4, 0, 0, b'A', b'M', b'I', 0, b'x', 0, 0];
        let table =
            [bios.to_vec(), slot(0, 0, 0), slot(16384, 2133, 3600), slot(16384, 2133, 3600)]
                .concat();
        assert_eq!(speed(&table), Some(3600));
        assert_eq!(speed(&slot(16384, 2133, 0)), Some(2133), "only the module's own is known");
        assert_eq!(speed(&slot(0, 0, 0)), None);
    }

    /// A table cut off or broken anywhere is read as far as it goes.
    #[test]
    fn a_broken_table_says_nothing() {
        let table = slot(16384, 2133, 3600);
        for end in 0..0x20 {
            assert_eq!(speed(&table[..end]), None, "{end}");
        }
        assert_eq!(speed(&[17, 0, 0, 0, 17, 1, 0, 0]), None);
    }
}
