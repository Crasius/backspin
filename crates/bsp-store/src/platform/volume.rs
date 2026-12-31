//! A folder's drive: its size and kind ([`disk`]), for the first start's setup, its free space
//! (`GetDiskFreeSpaceExW`), for the Storage page's head ("612 GB free on this drive."), and whether it
//! is an SSD (`IOCTL_STORAGE_QUERY_PROPERTY`), for the replay buffer's SSD mode.
//!
//! The folder may not exist yet (a new install, a folder the recorder creates with its first
//! clip), and both calls need a path that exists, so they ask for the nearest folder of the path
//! that does: it sits on the same drive unless a mount point lies between.
//!
//! # SSD
//! [`ssd_check`] asks the disk under the folder's volume two questions: whether it incurs a seek
//! penalty (`StorageDeviceSeekPenaltyProperty`; a hard disk does, an SSD does not) and on which
//! bus it sits (`StorageDeviceProperty`, `BusType`). A drive counts as an SSD with no seek penalty
//! on a bus that is not USB, SD or MMC: an external or card drive may be slow or pulled while the
//! ring writes to it. The volume is opened with no access rights, which the query allows
//! \[docs: `IOCTL_STORAGE_QUERY_PROPERTY`\], so it needs no administrator. A drive that does not
//! answer (a spanned volume, a driver without the property) is not an SSD here.

use std::fs::OpenOptions;
use std::io;
use std::mem::{offset_of, size_of};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};

use bsp_model::units::ByteSize;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    BusTypeMmc, BusTypeSd, BusTypeUnknown, BusTypeUsb, FILE_SHARE_READ, FILE_SHARE_WRITE,
    GetDiskFreeSpaceExW, GetVolumeNameForVolumeMountPointW, GetVolumePathNameW,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::{
    DEVICE_SEEK_PENALTY_DESCRIPTOR, IOCTL_STORAGE_QUERY_PROPERTY, PropertyStandardQuery,
    STORAGE_DEVICE_DESCRIPTOR, STORAGE_PROPERTY_ID, STORAGE_PROPERTY_QUERY, StorageDeviceProperty,
    StorageDeviceSeekPenaltyProperty,
};
use windows::core::HSTRING;

/// The bytes the current user may still write on the drive of `dir` (quotas included), read at
/// `dir` or its nearest existing parent (module doc).
pub fn free_space(dir: &Path) -> io::Result<ByteSize> {
    let existing = nearest_existing(dir)?;
    let wide = HSTRING::from(existing.as_os_str());
    let mut free = 0_u64;
    // SAFETY: `wide` is a valid null-terminated wide string that outlives the call; `free` is a
    // live local the call writes; the other out parameters are optional and left out.
    unsafe { GetDiskFreeSpaceExW(&wide, Some(&raw mut free), None, None) }
        .map_err(|error| super::to_io(&error))?;
    Ok(ByteSize::from_bytes(free))
}

/// What a drive is built of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiskKind {
    Ssd,
    Hdd,
}

/// A folder's drive: its kind, where it says one (an external drive may not), and its whole size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Disk {
    pub kind: Option<DiskKind>,
    pub size: ByteSize,
}

/// The drive of `dir`, read at `dir` or its nearest existing parent. Opens it, which can wait.
pub fn disk(dir: &Path) -> io::Result<Disk> {
    let wide = HSTRING::from(nearest_existing(dir)?.as_os_str());
    let mut size = 0_u64;
    // SAFETY: as in `free_space`, with the drive's size as the out parameter.
    unsafe { GetDiskFreeSpaceExW(&wide, None, Some(&raw mut size), None) }
        .map_err(|error| super::to_io(&error))?;
    let kind = answers(dir).ok().and_then(|(seek_penalty, bus)| kind(seek_penalty, bus));
    Ok(Disk { kind, size: ByteSize::from_bytes(size) })
}

/// The kind a disk's answers name: a seek penalty is a hard disk's, on any bus.
fn kind(seek_penalty: bool, bus: i32) -> Option<DiskKind> {
    if seek_penalty {
        Some(DiskKind::Hdd)
    } else {
        classify(false, bus).is_ok().then_some(DiskKind::Ssd)
    }
}

/// `Ok` when the drive of `dir` is an SSD (module doc, SSD), read at `dir` or its nearest
/// existing parent. An [`io::ErrorKind::Unsupported`] error says why it is not one; any other
/// error means the drive did not answer.
pub fn ssd_check(dir: &Path) -> io::Result<()> {
    let (seek_penalty, bus) = answers(dir)?;
    classify(seek_penalty, bus)
}

/// Whether the disk under `dir` incurs a seek penalty, and its bus (module doc, SSD).
fn answers(dir: &Path) -> io::Result<(bool, i32)> {
    let volume = volume_device(nearest_existing(dir)?)?;
    let share = FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0;
    // No access rights: the query needs none (module doc).
    let device = OpenOptions::new().access_mode(0).share_mode(share).open(&volume)?;
    let handle = HANDLE(device.as_raw_handle());
    let seek = query(handle, StorageDeviceSeekPenaltyProperty)?;
    let penalty = field(&seek, offset_of!(DEVICE_SEEK_PENALTY_DESCRIPTOR, IncursSeekPenalty), 1)?;
    let descriptor = query(handle, StorageDeviceProperty)?;
    let bus = field(&descriptor, offset_of!(STORAGE_DEVICE_DESCRIPTOR, BusType), 4)?;
    let bus = i32::from_le_bytes(bus.try_into().map_err(|_| io::Error::other("bus type"))?);
    Ok((penalty.first().is_some_and(|&byte| byte != 0), bus))
}

/// Whether `path` lies on an SSD; a drive that does not say what it is counts as none.
pub fn is_on_ssd(path: &Path) -> bool {
    ssd_check(path).is_ok()
}

/// The decision of [`ssd_check`] from the disk's answers.
fn classify(seek_penalty: bool, bus: i32) -> io::Result<()> {
    let not_ssd = |why: &str| Err(io::Error::new(io::ErrorKind::Unsupported, why.to_owned()));
    if seek_penalty {
        not_ssd("the drive has a seek penalty (a hard disk)")
    } else if [BusTypeUsb, BusTypeSd, BusTypeMmc].iter().any(|external| external.0 == bus) {
        not_ssd("the drive sits on a USB, SD or MMC bus")
    } else if bus == BusTypeUnknown.0 {
        not_ssd("the drive's bus is unknown")
    } else {
        Ok(())
    }
}

fn nearest_existing(dir: &Path) -> io::Result<&Path> {
    dir.ancestors().find(|folder| folder.is_dir()).ok_or_else(|| {
        io::Error::new(io::ErrorKind::NotFound, format!("no folder of {} exists", dir.display()))
    })
}

/// The device path of the volume `dir` is on: `\\?\Volume{GUID}`, without the trailing
/// backslash, which would open the volume's root folder instead.
fn volume_device(dir: &Path) -> io::Result<PathBuf> {
    let wide = HSTRING::from(dir.as_os_str());
    let mut mount = [0_u16; 1024];
    // SAFETY: `wide` is a valid null-terminated wide string and `mount` a live buffer whose
    // length the binding passes; both outlive the call.
    unsafe { GetVolumePathNameW(&wide, &mut mount) }.map_err(|error| super::to_io(&error))?;
    let mount = HSTRING::from_wide(until_nul(&mount));
    let mut name = [0_u16; 64];
    // SAFETY: as above; a volume GUID path is 49 characters with its terminator.
    unsafe { GetVolumeNameForVolumeMountPointW(&mount, &mut name) }
        .map_err(|error| super::to_io(&error))?;
    let name = String::from_utf16(until_nul(&name)).map_err(io::Error::other)?;
    Ok(PathBuf::from(name.trim_end_matches('\\')))
}

fn until_nul(wide: &[u16]) -> &[u16] {
    let end = wide.iter().position(|&unit| unit == 0).unwrap_or(wide.len());
    wide.get(..end).unwrap_or_default()
}

/// The standard query of `property` on `device`: the bytes the driver returned.
fn query(device: HANDLE, property: STORAGE_PROPERTY_ID) -> io::Result<Vec<u8>> {
    let request = STORAGE_PROPERTY_QUERY {
        PropertyId: property,
        QueryType: PropertyStandardQuery,
        AdditionalParameters: [0],
    };
    // Room for the descriptor's fixed part and the strings drivers append; a smaller reply is
    // fine, a longer one is cut, and only fixed fields are read.
    let mut reply = vec![0_u8; 1024];
    let mut returned = 0_u32;
    let request_len = u32::try_from(size_of::<STORAGE_PROPERTY_QUERY>()).unwrap_or(0);
    let reply_len = u32::try_from(reply.len()).unwrap_or(0);
    // SAFETY: `device` is an open handle that outlives the call; `request` and `reply` are live
    // buffers of the lengths passed; the call is synchronous (no OVERLAPPED), so nothing writes
    // to them after it returns. The reply is read as bytes, never as a Rust struct with `bool`
    // fields a driver could fill with any byte.
    unsafe {
        DeviceIoControl(
            device,
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some(std::ptr::from_ref(&request).cast()),
            request_len,
            Some(reply.as_mut_ptr().cast()),
            reply_len,
            Some(&raw mut returned),
            None,
        )
    }
    .map_err(|error| super::to_io(&error))?;
    reply.truncate(usize::try_from(returned).unwrap_or(0));
    Ok(reply)
}

/// The `len` bytes at `offset` of a reply, or an error when the driver returned fewer.
fn field(reply: &[u8], offset: usize, len: usize) -> io::Result<&[u8]> {
    reply.get(offset..offset + len).ok_or_else(|| io::Error::other("a short storage reply"))
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::path::{Path, PathBuf};

    use windows::Win32::Foundation::ERROR_GEN_FAILURE;

    use super::{DiskKind, classify, disk, free_space, kind, ssd_check};

    #[test]
    fn a_folder_that_does_not_exist_yet_reads_its_drive() {
        let temp = std::env::temp_dir();
        let here = free_space(&temp).unwrap();
        assert!(here.as_bytes() > 0, "the temp folder's drive has room: {here:?}");
        let later = free_space(&temp.join("bsp-store-free-space-not-made").join("clips")).unwrap();
        assert!(later.as_bytes() > 0, "read at the temp folder: {later:?}");
    }

    #[test]
    fn a_path_with_no_folder_is_an_error() {
        assert!(free_space(Path::new("relative-only")).is_err());
        assert!(ssd_check(Path::new("relative-only")).is_err());
    }

    #[test]
    fn only_a_drive_without_seek_penalty_on_an_internal_bus_is_an_ssd() {
        // Bus numbers of STORAGE_BUS_TYPE: SATA 11, NVMe 17, USB 7, SD 12, MMC 13, unknown 0.
        let cases = [
            ("NVMe", false, 17, true),
            ("SATA SSD", false, 11, true),
            ("SATA hard disk", true, 11, false),
            ("USB stick", false, 7, false),
            ("SD card", false, 12, false),
            ("eMMC", false, 13, false),
            ("unknown bus", false, 0, false),
        ];
        for (name, seek_penalty, bus, ssd) in cases {
            let answer = classify(seek_penalty, bus);
            assert_eq!(answer.is_ok(), ssd, "{name}");
            if let Err(error) = answer {
                assert_eq!(error.kind(), io::ErrorKind::Unsupported, "{name}: {error}");
            }
        }
    }

    #[test]
    fn a_drive_says_its_kind_and_its_size() {
        assert_eq!(kind(true, 11), Some(DiskKind::Hdd));
        assert_eq!(kind(true, 7), Some(DiskKind::Hdd), "a hard disk on USB is one still");
        assert_eq!(kind(false, 17), Some(DiskKind::Ssd));
        assert_eq!(kind(false, 7), None, "a stick or an SSD: it does not say");
        let temp = std::env::temp_dir();
        let disk = disk(&temp).unwrap();
        assert!(disk.size.as_bytes() > free_space(&temp).unwrap().as_bytes());
        assert_eq!(disk.kind == Some(DiskKind::Ssd), ssd_check(&temp).is_ok());
    }

    #[test]
    fn the_system_drive_answers_the_ssd_question() {
        // The answer is yes or a reason, unless the disk's driver lacks the property (module doc):
        // a virtual machine's disk fails the query with ERROR_GEN_FAILURE [measured]. A call made
        // wrong fails with another code.
        let windows = std::env::var_os("SystemRoot")
            .map_or_else(|| PathBuf::from("C:\\Windows"), PathBuf::from);
        let answer = ssd_check(&windows);
        let lacks_property = ERROR_GEN_FAILURE.0.cast_signed();
        let answered = answer.as_ref().err().is_none_or(|e| {
            e.kind() == io::ErrorKind::Unsupported || e.raw_os_error() == Some(lacks_property)
        });
        assert!(answered, "{answer:?}");
    }
}
