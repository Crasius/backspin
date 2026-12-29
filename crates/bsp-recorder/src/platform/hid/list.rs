//! The present HID collections with their ids (parent module doc, The list). Each collection is
//! opened with no access right at all and closed at once; nothing here reads a report.

use std::io;

use bsp_input::analog::HidId;
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_GET_DEVICE_INTERFACE_LIST_PRESENT, CM_Get_Device_Interface_List_SizeW,
    CM_Get_Device_Interface_ListW, CR_BUFFER_SMALL, CR_SUCCESS,
};
use windows::Win32::Devices::HumanInterfaceDevice::{
    HIDD_ATTRIBUTES, HIDP_BUTTON_CAPS, HIDP_CAPS, HIDP_STATUS_SUCCESS, HIDP_VALUE_CAPS,
    HidD_FreePreparsedData, HidD_GetAttributes, HidD_GetHidGuid, HidD_GetPreparsedData,
    HidD_GetProductString, HidP_GetButtonCaps, HidP_GetCaps, HidP_GetValueCaps, HidP_Input,
    PHIDP_PREPARSED_DATA,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::core::PCWSTR;

use super::super::{OwnedHandle, size_u32};
use crate::input::analog::Collection;

/// The access a collection is opened with for its ids and its name: none.
pub(super) const NO_ACCESS: u32 = 0;
/// How often the list is asked for again when it grew between its size and its read.
const LIST_TRIES: usize = 3;

/// A collection's parsed report descriptor; freed when dropped.
struct Preparsed(PHIDP_PREPARSED_DATA);

impl Preparsed {
    fn of(file: &OwnedHandle) -> Option<Self> {
        let mut parsed = PHIDP_PREPARSED_DATA::default();
        // SAFETY: `file` is an open HID collection; `parsed` is a valid local the call fills.
        unsafe { HidD_GetPreparsedData(file.0, &raw mut parsed) }.then_some(Self(parsed))
    }
}

impl Drop for Preparsed {
    fn drop(&mut self) {
        // SAFETY: the data came from `HidD_GetPreparsedData` and is freed once, here.
        let _freed = unsafe { HidD_FreePreparsedData(self.0) };
    }
}

/// Every present HID collection whose ids `wanted` accepts.
pub(super) fn collections(wanted: &dyn Fn(HidId) -> bool) -> io::Result<Vec<Collection>> {
    let paths = interface_paths()?;
    let paths = paths.split(|unit| *unit == 0).filter(|path| !path.is_empty());
    Ok(paths.filter_map(|path| describe(path, wanted)).collect())
}

/// The paths of the present HID collections, each NUL-terminated, in one buffer.
fn interface_paths() -> io::Result<Vec<u16>> {
    // SAFETY: no arguments; the call cannot fail.
    let class = unsafe { HidD_GetHidGuid() };
    let present = CM_GET_DEVICE_INTERFACE_LIST_PRESENT;
    let failed = |call: &str, code: u32| io::Error::other(format!("{call} failed with {code}"));
    for _ in 0..LIST_TRIES {
        let mut len = 0_u32;
        // SAFETY: `len` and `class` are valid locals; no device id filters the list.
        let sized = unsafe {
            CM_Get_Device_Interface_List_SizeW(
                &raw mut len,
                &raw const class,
                PCWSTR::null(),
                present,
            )
        };
        if sized != CR_SUCCESS {
            return Err(failed("CM_Get_Device_Interface_List_SizeW", sized.0));
        }
        let mut paths = vec![0_u16; usize::try_from(len).unwrap_or(0).max(1)];
        // SAFETY: `class` is a valid local and `paths` a writable buffer of the size the call
        // gets with it.
        let listed = unsafe {
            CM_Get_Device_Interface_ListW(&raw const class, PCWSTR::null(), &mut paths, present)
        };
        if listed == CR_SUCCESS {
            return Ok(paths);
        }
        // A device arrived between the two calls: ask again.
        if listed != CR_BUFFER_SMALL {
            return Err(failed("CM_Get_Device_Interface_ListW", listed.0));
        }
    }
    Err(io::Error::other("the list of HID devices kept growing"))
}

/// The collection at `path` when `wanted` accepts its ids (parent module doc, The list).
fn describe(path: &[u16], wanted: &dyn Fn(HidId) -> bool) -> Option<Collection> {
    let name: Vec<u16> = path.iter().copied().chain(std::iter::once(0)).collect();
    let share = FILE_SHARE_READ | FILE_SHARE_WRITE;
    // SAFETY: the path is NUL-terminated and outlives the call; no security attributes and no
    // template.
    let opened = unsafe {
        CreateFileW(
            PCWSTR(name.as_ptr()),
            NO_ACCESS,
            share,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        )
    };
    let file = OwnedHandle(opened.ok()?);
    let mut attributes =
        HIDD_ATTRIBUTES { Size: size_u32::<HIDD_ATTRIBUTES>(), ..HIDD_ATTRIBUTES::default() };
    // SAFETY: `file` is an open HID collection; `attributes` is a valid local with its size set.
    if !unsafe { HidD_GetAttributes(file.0, &raw mut attributes) } {
        return None;
    }
    let parsed = Preparsed::of(&file)?;
    let mut caps = HIDP_CAPS::default();
    // SAFETY: `parsed` is live preparsed data; `caps` is a valid local the call fills.
    if unsafe { HidP_GetCaps(parsed.0, &raw mut caps) } != HIDP_STATUS_SUCCESS {
        return None;
    }
    let id = HidId {
        vendor: attributes.VendorID,
        product: attributes.ProductID,
        usage_page: caps.UsagePage,
        usage: caps.Usage,
    };
    if !wanted(id) {
        return None;
    }
    Some(Collection {
        path: String::from_utf16_lossy(path),
        id,
        name: product_name(&file),
        input_reports: input_reports(&parsed, &caps),
        report_len: usize::from(caps.InputReportByteLength),
    })
}

/// The device's product string; empty when it has none.
fn product_name(file: &OwnedHandle) -> String {
    let mut text = [0_u16; 128];
    let bytes = u32::try_from(size_of_val(&text)).unwrap_or(0);
    // SAFETY: `file` is an open HID collection; `text` is a writable buffer of `bytes` bytes.
    if !unsafe { HidD_GetProductString(file.0, text.as_mut_ptr().cast(), bytes) } {
        return String::new();
    }
    let len = text.iter().position(|unit| *unit == 0).unwrap_or(text.len());
    String::from_utf16_lossy(text.get(..len).unwrap_or_default())
}

/// The ids of the input reports the descriptor declares values or buttons for, sorted; 0 for
/// reports without an id.
fn input_reports(parsed: &Preparsed, caps: &HIDP_CAPS) -> Vec<u8> {
    let mut ids = Vec::new();
    let mut count = caps.NumberInputValueCaps;
    if count > 0 {
        let mut values = vec![HIDP_VALUE_CAPS::default(); usize::from(count)];
        // SAFETY: `values` holds `count` writable entries; `parsed` is live preparsed data.
        let status =
            unsafe { HidP_GetValueCaps(HidP_Input, values.as_mut_ptr(), &raw mut count, parsed.0) };
        if status == HIDP_STATUS_SUCCESS {
            ids.extend(values.iter().take(usize::from(count)).map(|value| value.ReportID));
        }
    }
    let mut count = caps.NumberInputButtonCaps;
    if count > 0 {
        let mut buttons = vec![HIDP_BUTTON_CAPS::default(); usize::from(count)];
        // SAFETY: `buttons` holds `count` writable entries; `parsed` is live preparsed data.
        let status = unsafe {
            HidP_GetButtonCaps(HidP_Input, buttons.as_mut_ptr(), &raw mut count, parsed.0)
        };
        if status == HIDP_STATUS_SUCCESS {
            ids.extend(buttons.iter().take(usize::from(count)).map(|button| button.ReportID));
        }
    }
    ids.sort_unstable();
    ids.dedup();
    ids
}
