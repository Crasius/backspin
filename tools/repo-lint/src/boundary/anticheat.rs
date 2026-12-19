//! RL016 anti-cheat-api (AC-01 to AC-03, `.agents/rules/anticheat.md`): code under `crates/`,
//! shipped and test alike, never names a Win32 API that reaches into another process, injects or
//! hooks, synthesises input or writes to an input device. The recorder sees a game only through
//! Windows.Graphics.Capture, WASAPI and the game's official APIs, so it stays safe under every
//! anti-cheat. Identifiers are matched as code tokens; strings and comments are blanked by the
//! lexer and never match.
//!
//! Input devices (AC-03): the press depth of a keyboard with analog keys is read from
//! its HID collection, and nothing is ever sent to it. So the two HID calls that send a report
//! are denied everywhere ([`DENIED`]), and a file that names any HID call (`HidD_*`, `HidP_*`)
//! may not name what opens or uses a handle for writing either ([`HID_WRITES`]): such a file
//! opens its device with `GENERIC_READ` alone.

use crate::finding::{Finding, Rule};
use crate::tree::Source;

/// The deny list: the APIs an anti-cheat treats as tampering, with their `A`/`W` and `Nt`/`Zw`
/// forms where Windows has them.
pub const DENIED: &[&str] = &[
    "SetWindowsHookEx",
    "SetWindowsHookExA",
    "SetWindowsHookExW",
    "SetWinEventHook",
    "CreateRemoteThread",
    "CreateRemoteThreadEx",
    "NtCreateThreadEx",
    "QueueUserAPC",
    "WriteProcessMemory",
    "ReadProcessMemory",
    "NtReadVirtualMemory",
    "NtWriteVirtualMemory",
    "ZwReadVirtualMemory",
    "VirtualAllocEx",
    "VirtualProtectEx",
    "VirtualQueryEx",
    "DebugActiveProcess",
    "DebugSetProcessKillOnExit",
    "OpenThread",
    "SuspendThread",
    "NtSuspendProcess",
    "SendInput",
    "keybd_event",
    "mouse_event",
    "BlockInput",
    "DuplicateHandle",
    "NtOpenProcess",
    "OpenProcess",
    "NtQuerySystemInformation",
    "ZwQuerySystemInformation",
    "MiniDumpWriteDump",
    "HidD_SetOutputReport",
    "HidD_SetFeature",
];

/// What a file that names a HID call may not name (module doc, Input devices): the access
/// rights that let a handle write, and the calls that write through one or send a device a
/// control code.
pub const HID_WRITES: &[&str] = &[
    "GENERIC_WRITE",
    "GENERIC_ALL",
    "FILE_GENERIC_WRITE",
    "FILE_WRITE_DATA",
    "WriteFile",
    "WriteFileEx",
    "DeviceIoControl",
];

/// The APIs a `repo-lint: expect(RL016)` waiver may clear, each with what its reason must name
/// (AC-02): the recorder reads a game's image path through a `PROCESS_QUERY_LIMITED_INFORMATION`
/// handle, or without a handle from the kernel's process table by `SystemProcessIdInformation`.
/// Every other access right and information class reads more of a process than its image name.
pub const WAIVABLE: &[(&str, &str)] = &[
    ("OpenProcess", "PROCESS_QUERY_LIMITED_INFORMATION"),
    ("NtQuerySystemInformation", "SystemProcessIdInformation"),
];
pub const WAIVER_SCOPE: &str = "RL016 waives only OpenProcess with PROCESS_QUERY_LIMITED_INFORMATION and NtQuerySystemInformation with SystemProcessIdInformation, named in the waiver's reason; the other APIs never pass (AC-02)";

/// Whether a waiver with `reason` may clear `finding`: every waivable rule's finding, and of
/// RL016 only a [`WAIVABLE`] API's whose reason names its access right or information class (the
/// message opens with the API name, see `check`).
pub fn is_waivable(finding: &Finding, reason: &str) -> bool {
    finding.rule != Rule::AntiCheatApi
        || finding.message.split_once(' ').is_some_and(|(api, _)| {
            WAIVABLE.iter().any(|(name, term)| *name == api && names_whole(reason, term))
        })
}

/// Whether `text` names `term` as a whole word.
fn names_whole(text: &str, term: &str) -> bool {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).any(|word| word == term)
}

/// Whether `path` (repo-relative, forward slashes) lies in a workspace crate under `crates/`.
pub fn is_crate_path(path: &str) -> bool {
    path.strip_prefix("crates/").is_some_and(|rest| rest.contains('/'))
}

/// Whether the identifier `name` is on the deny list.
pub fn is_denied(name: &str) -> bool {
    DENIED.contains(&name)
}

/// Whether the identifier `name` is a call of Windows' HID library.
pub fn is_hid_call(name: &str) -> bool {
    name.starts_with("HidD_") || name.starts_with("HidP_")
}

/// Whether `name` sends a report to a HID device.
fn sends_report(name: &str) -> bool {
    is_denied(name) && is_hid_call(name)
}

pub fn check(path: &str, source: &Source, findings: &mut Vec<Finding>) {
    if !is_crate_path(path) {
        return;
    }
    let reads_hid = source.tokens.iter().any(|token| is_hid_call(&token.text));
    for token in &source.tokens {
        let name = token.text.as_str();
        let message = if sends_report(name) {
            format!(
                "{name} sends a report to an input device, the channel a keyboard's configurator \
                 uses for actuation points, remaps and macros; a device is opened for reading \
                 only and nothing is ever sent to it. No waiver clears this (AC-03)"
            )
        } else if is_denied(name) {
            format!(
                "{name} reaches into another process, hooks or synthesises input, which \
                 anti-cheats flag; see games only through Windows.Graphics.Capture, WASAPI and \
                 official game APIs. Only OpenProcess with PROCESS_QUERY_LIMITED_INFORMATION and \
                 NtQuerySystemInformation with SystemProcessIdInformation may carry a waiver \
                 that names that access right or class (AC-01 to AC-03)"
            )
        } else if reads_hid && HID_WRITES.contains(&name) {
            format!(
                "{name} opens or uses a handle for writing in a file that reads a HID device; an \
                 input device is opened with GENERIC_READ alone and nothing is ever sent to it. \
                 No waiver clears this (AC-03)"
            )
        } else {
            continue;
        };
        findings.push(Finding::at(Rule::AntiCheatApi, path, token.line, message));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines_of(path: &str, text: &str) -> Vec<usize> {
        let mut findings = Vec::new();
        check(path, &Source::parse(text.to_owned()), &mut findings);
        findings.into_iter().filter_map(|finding| finding.line).collect()
    }

    #[test]
    fn denied_names_match_whole_identifiers_with_their_suffixed_forms() {
        assert!(is_denied("OpenProcess"));
        assert!(is_denied("SetWindowsHookExW"));
        assert!(is_denied("NtReadVirtualMemory"));
        assert!(is_denied("keybd_event"));
        assert!(!is_denied("OpenProcessToken"));
        assert!(!is_denied("open_process"));
        assert!(!is_denied("SendInputs"));
        assert!(!is_denied("GetForegroundWindow"));
    }

    #[test]
    fn code_tokens_match_and_strings_and_comments_do_not() {
        let text = "use windows::Win32::System::Threading::{OpenProcess, PROCESS_ACCESS_RIGHTS};\n\
            // OpenProcess is described here only\n\
            let name = \"WriteProcessMemory\";\n\
            unsafe { SendInput(&inputs, size) };\n\
            fn open_process_token() {}\n";
        assert_eq!(lines_of("crates/bsp-recorder/src/game.rs", text), [1, 4]);
    }

    /// AC-03: nothing is ever sent to an input device.
    #[test]
    fn the_hid_calls_that_send_a_report_are_denied_and_the_ones_that_read_are_not() {
        assert!(is_denied("HidD_SetOutputReport") && is_denied("HidD_SetFeature"));
        for read in ["HidD_GetAttributes", "HidD_GetPreparsedData", "HidD_SetNumInputBuffers"] {
            assert!(!is_denied(read) && is_hid_call(read), "{read}");
        }
        let text = "unsafe { HidD_GetAttributes(handle, &raw mut attributes) };\n\
            unsafe { HidD_SetFeature(handle, report.as_ptr().cast(), len) };\n\
            // HidD_SetOutputReport is described here only\n\
            unsafe { HidD_SetOutputReport(handle, report.as_ptr().cast(), len) };\n";
        assert_eq!(lines_of("crates/bsp-recorder/src/platform/hid.rs", text), [2, 4]);
        let mut findings = Vec::new();
        check("crates/bsp-recorder/src/a.rs", &Source::parse(text.to_owned()), &mut findings);
        let waived = |finding| is_waivable(finding, "PROCESS_QUERY_LIMITED_INFORMATION");
        assert!(findings.iter().all(|finding| !waived(finding)), "no waiver clears a write");
    }

    #[test]
    fn a_file_that_reads_a_hid_device_opens_nothing_for_writing() {
        let open = "let file = CreateFileW(path, GENERIC_READ.0 | GENERIC_WRITE.0, share);\n\
            unsafe { WriteFile(file, Some(&bytes), None, None) };\n\
            unsafe { DeviceIoControl(file, code, None, 0, None, 0, None, None) };\n";
        let hid = format!("{open}unsafe {{ HidP_GetCaps(parsed, &raw mut caps) }};\n");
        assert_eq!(lines_of("crates/bsp-recorder/src/platform/hid.rs", &hid), [1, 2, 3]);
        // A pipe or a file of ours is written as before: the rule holds for HID files only.
        assert_eq!(lines_of("crates/bsp-ipc/src/platform/pipe.rs", open), Vec::<usize>::new());
        // Reading, and sharing the device with programs that write to it, is what is allowed.
        let read = "let share = FILE_SHARE_READ | FILE_SHARE_WRITE;\n\
            let file = CreateFileW(path, GENERIC_READ.0, share);\n\
            unsafe { HidD_SetNumInputBuffers(file, 512) };\n\
            unsafe { ReadFile(file, Some(&mut buffer), None, Some(overlapped)) };\n";
        assert_eq!(lines_of("crates/bsp-recorder/src/platform/hid.rs", read), Vec::<usize>::new());
    }

    #[test]
    fn test_code_under_crates_is_checked_and_other_paths_are_not() {
        let text = "#[cfg(test)]\nmod tests {\n    fn t() { let _ = VirtualQueryEx; }\n}\n";
        assert_eq!(lines_of("crates/bsp-capture/src/lib.rs", text), [3]);
        assert_eq!(lines_of("crates/bsp-capture/tests/flow.rs", text), [3]);
        assert_eq!(
            lines_of("tools/repo-lint/src/boundary/anticheat.rs", text),
            Vec::<usize>::new()
        );
        assert!(!is_crate_path("crates/Cargo.toml"));
    }
}
