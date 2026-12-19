//! Who may open the pipe: the security descriptor from the process token's user SID, and the
//! owner check a client makes before it trusts a server.
//!
//! The SID comes from `OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY)` and
//! `GetTokenInformation(TokenUser)` (asked twice: once for the size, once for the data), then
//! `ConvertSidToStringSidW`. The descriptor is built from SDDL:
//! `O:<sid>D:P(A;;GA;;;<sid>)S:(ML;;NWNR;;;ME)`:
//! - `O:<sid>`: the user owns the pipe (not the token's default owner, which is the
//!   Administrators group for an elevated process), so a client can check the owner.
//! - `D:P(A;;GA;;;<sid>)`: a protected DACL with one entry, full access for this user. Other
//!   users, services and `AppContainer` processes get nothing.
//! - `S:(ML;;NWNR;;;ME)`: a medium mandatory label with no-write-up and no-read-up, so a
//!   low-integrity process of the same user (a sandboxed browser tab) cannot read or write it.

use std::io;
use std::ptr::null_mut;

use windows::Win32::Foundation::{HANDLE, HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo,
    SDDL_REVISION_1, SE_KERNEL_OBJECT,
};
use windows::Win32::Security::{
    GetTokenInformation, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
    SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TokenUser,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::System::WindowsProgramming::GetUserNameW;
use windows::core::{PCWSTR, PWSTR};

use super::handle::OwnedHandle;
use super::pipe::Pipe;
use super::{to_io, wide};

/// The current user's SID as text (`S-1-5-21-...`).
pub(crate) fn current_user_sid() -> io::Result<String> {
    // SAFETY: returns the pseudo-handle of this process; it needs no closing.
    let process = unsafe { GetCurrentProcess() };
    let mut raw = HANDLE(null_mut());
    // SAFETY: `raw` is a valid out pointer; on success it holds a token handle we now own.
    unsafe { OpenProcessToken(process, TOKEN_QUERY, &raw mut raw) }.map_err(|e| to_io(&e))?;
    let token = OwnedHandle::new(raw);
    let mut len = 0_u32;
    // A size query: it fails with ERROR_INSUFFICIENT_BUFFER by design and sets `len`.
    // SAFETY: no buffer is passed; `len` is a valid out pointer.
    let sized = unsafe { GetTokenInformation(token.raw(), TokenUser, None, 0, &raw mut len) };
    if len == 0 {
        return Err(sized.err().map_or_else(io::Error::last_os_error, |e| to_io(&e)));
    }
    // u64 words: TOKEN_USER holds a pointer and needs 8-byte alignment.
    let words = usize::try_from(len).map_err(io::Error::other)?.div_ceil(8);
    let mut buf = vec![0_u64; words];
    // SAFETY: the buffer is 8-byte aligned and holds at least `len` bytes.
    unsafe {
        GetTokenInformation(
            token.raw(),
            TokenUser,
            Some(buf.as_mut_ptr().cast()),
            len,
            &raw mut len,
        )
    }
    .map_err(|e| to_io(&e))?;
    // SAFETY: on success the buffer starts with a TOKEN_USER whose SID points into the same
    // buffer, which lives until the end of this function.
    let user = unsafe { &*buf.as_ptr().cast::<TOKEN_USER>() };
    sid_to_string(user.User.Sid)
}

/// The current user's logon name, for the default pipe name.
pub(crate) fn current_user_name() -> io::Result<String> {
    // UNLEN (256) plus the terminating NUL.
    let mut buf = [0_u16; 257];
    let mut len = 257_u32;
    // SAFETY: the buffer has room for `len` UTF-16 units; `len` is a valid in/out pointer.
    unsafe { GetUserNameW(Some(PWSTR(buf.as_mut_ptr())), &raw mut len) }.map_err(|e| to_io(&e))?;
    // On success `len` counts the terminating NUL.
    let chars = usize::try_from(len.saturating_sub(1)).map_err(io::Error::other)?;
    String::from_utf16(buf.get(..chars).unwrap_or_default()).map_err(io::Error::other)
}

/// The security descriptor every instance of our pipe is created with (module doc).
#[derive(Debug)]
pub(crate) struct PipeSecurity {
    descriptor: PSECURITY_DESCRIPTOR,
}

impl PipeSecurity {
    pub(crate) fn for_user(sid: &str) -> io::Result<Self> {
        let sddl = wide(&format!("O:{sid}D:P(A;;GA;;;{sid})S:(ML;;NWNR;;;ME)"));
        let mut descriptor = PSECURITY_DESCRIPTOR(null_mut());
        // SAFETY: the string is NUL-terminated; on success `descriptor` holds a LocalAlloc'd
        // descriptor that Drop frees.
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                PCWSTR(sddl.as_ptr()),
                SDDL_REVISION_1,
                &raw mut descriptor,
                None,
            )
        }
        .map_err(|e| to_io(&e))?;
        Ok(Self { descriptor })
    }

    /// Attributes that point at the descriptor; valid while `self` lives.
    pub(super) fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES {
            nLength: u32::try_from(size_of::<SECURITY_ATTRIBUTES>())
                .expect("SECURITY_ATTRIBUTES is a few dozen bytes"),
            lpSecurityDescriptor: self.descriptor.0,
            bInheritHandle: false.into(),
        }
    }
}

impl Drop for PipeSecurity {
    fn drop(&mut self) {
        // LocalFree returns the handle only when it fails; a destructor cannot report it.
        // SAFETY: the descriptor came from ConvertStringSecurityDescriptorToSecurityDescriptorW,
        // which hands it to the caller to free with LocalFree, once.
        let _leaked_on_failure = unsafe { LocalFree(Some(HLOCAL(self.descriptor.0))) };
    }
}

/// The SID that owns the pipe `pipe` is connected to, as text.
pub(crate) fn pipe_owner_sid(pipe: &Pipe) -> io::Result<String> {
    let mut owner = PSID(null_mut());
    let mut descriptor = PSECURITY_DESCRIPTOR(null_mut());
    // SAFETY: the handle is a live pipe end opened with read access (READ_CONTROL); both out
    // pointers are valid. On success `descriptor` is LocalAlloc'd and `owner` points into it.
    let status = unsafe {
        GetSecurityInfo(
            pipe.raw(),
            SE_KERNEL_OBJECT,
            OWNER_SECURITY_INFORMATION,
            Some(&raw mut owner),
            None,
            None,
            None,
            Some(&raw mut descriptor),
        )
    };
    status.ok().map_err(|e| to_io(&e))?;
    let text = sid_to_string(owner);
    // SAFETY: frees the descriptor GetSecurityInfo allocated for the caller, once.
    let _leaked_on_failure = unsafe { LocalFree(Some(HLOCAL(descriptor.0))) };
    text
}

fn sid_to_string(sid: PSID) -> io::Result<String> {
    let mut text = PWSTR::null();
    // SAFETY: `sid` is valid for the call; on success `text` holds a LocalAlloc'd string.
    unsafe { ConvertSidToStringSidW(sid, &raw mut text) }.map_err(|e| to_io(&e))?;
    // SAFETY: on success the string is NUL-terminated.
    let owned = unsafe { text.to_string() };
    // SAFETY: the string came from ConvertSidToStringSidW, which hands it to the caller to free
    // with LocalFree, once.
    let _leaked_on_failure = unsafe { LocalFree(Some(HLOCAL(text.0.cast()))) };
    owned.map_err(io::Error::other)
}

#[cfg(test)]
mod tests {
    use windows::Win32::Security::Authorization::ConvertSecurityDescriptorToStringSecurityDescriptorW;
    use windows::Win32::Security::{
        DACL_SECURITY_INFORMATION, LABEL_SECURITY_INFORMATION, OBJECT_SECURITY_INFORMATION,
    };

    use super::*;
    use crate::platform::pipe::Instance;

    fn dacl_and_label(pipe: &Pipe) -> String {
        let mut descriptor = PSECURITY_DESCRIPTOR(null_mut());
        let info = DACL_SECURITY_INFORMATION | LABEL_SECURITY_INFORMATION;
        // SAFETY: a live pipe handle and valid out pointers; the descriptor is freed below.
        let status = unsafe {
            GetSecurityInfo(
                pipe.raw(),
                SE_KERNEL_OBJECT,
                info,
                None,
                None,
                None,
                None,
                Some(&raw mut descriptor),
            )
        };
        status.ok().unwrap();
        into_sddl(descriptor, info)
    }

    /// The text Windows writes for `sddl`'s DACL. It names a well-known account by its alias,
    /// such as `LA` for the built-in Administrator a CI runner signs in as, not by its SID.
    fn dacl_as_written(sddl: &str) -> String {
        let sddl = wide(sddl);
        let mut descriptor = PSECURITY_DESCRIPTOR(null_mut());
        // SAFETY: the string is NUL-terminated; on success `descriptor` holds a LocalAlloc'd
        // descriptor that into_sddl frees.
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                PCWSTR(sddl.as_ptr()),
                SDDL_REVISION_1,
                &raw mut descriptor,
                None,
            )
        }
        .unwrap();
        into_sddl(descriptor, DACL_SECURITY_INFORMATION)
    }

    /// The SDDL text of `descriptor`'s `info` parts; frees the descriptor, which `LocalAlloc` made.
    fn into_sddl(descriptor: PSECURITY_DESCRIPTOR, info: OBJECT_SECURITY_INFORMATION) -> String {
        let mut text = PWSTR::null();
        // SAFETY: the descriptor is valid; `text` receives a LocalAlloc'd string.
        unsafe {
            ConvertSecurityDescriptorToStringSecurityDescriptorW(
                descriptor,
                SDDL_REVISION_1,
                info,
                &raw mut text,
                None,
            )
        }
        .unwrap();
        // SAFETY: NUL-terminated on success.
        let sddl = unsafe { text.to_string() }.unwrap();
        // SAFETY: both were LocalAlloc'd for the caller and are freed once.
        let _freed = unsafe { LocalFree(Some(HLOCAL(text.0.cast()))) };
        // SAFETY: as above.
        let _freed = unsafe { LocalFree(Some(HLOCAL(descriptor.0))) };
        sddl
    }

    #[test]
    fn the_pipe_grants_only_the_current_user_and_blocks_lower_integrity() {
        let sid = current_user_sid().unwrap();
        assert!(sid.starts_with("S-1-5-"), "{sid}");
        let security = PipeSecurity::for_user(&sid).unwrap();
        let name = format!(r"\\.\pipe\Backspin.test.sd.{}", std::process::id());
        let pipe = Pipe::create_server(&name, Instance::First, 1, &security).unwrap();
        let sddl = dacl_and_label(&pipe);
        // Generic rights are mapped to the pipe's file rights when the object is created, and
        // the system marks the stored label's SACL as auto-inherited (`AI`).
        let dacl = dacl_as_written(&format!("D:P(A;;FA;;;{sid})"));
        assert_eq!(sddl, format!("{dacl}S:AI(ML;;NWNR;;;ME)"));
        assert_eq!(pipe_owner_sid(&pipe).unwrap(), sid);
    }
}
