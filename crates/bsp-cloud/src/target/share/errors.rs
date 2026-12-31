//! A share's failures in the target contract's classes (`super`, module doc, Errors).
//!
//! Windows reports a share's trouble as Win32 codes inside `io::Error`; [`of_io`] sorts them by
//! what the user can do about it: wait (the server is not reachable, a file is in use), make room, fix the
//! access (Windows refused it, the user name or password is wrong, or Windows already holds another
//! sign-in to that server), or nothing (the file is not there).
//! The sentence is ours with the system's text after it; it names the path, never a password.

use std::io;

use bsp_i18n::{Kept, kept};

use crate::target::{Problem, TargetError};

/// Win32 codes by what they mean for a share \[docs: System Error Codes\].
mod code {
    pub(super) const FILE_NOT_FOUND: i32 = 2;
    pub(super) const PATH_NOT_FOUND: i32 = 3;
    pub(super) const ACCESS_DENIED: i32 = 5;
    pub(super) const SHARING_VIOLATION: i32 = 32;
    pub(super) const LOCK_VIOLATION: i32 = 33;
    pub(super) const HANDLE_DISK_FULL: i32 = 39;
    pub(super) const REM_NOT_LIST: i32 = 51;
    pub(super) const BAD_NETPATH: i32 = 53;
    pub(super) const NETWORK_BUSY: i32 = 54;
    pub(super) const UNEXP_NET_ERR: i32 = 59;
    pub(super) const NETNAME_DELETED: i32 = 64;
    pub(super) const NETWORK_ACCESS_DENIED: i32 = 65;
    pub(super) const BAD_NET_NAME: i32 = 67;
    pub(super) const INVALID_PASSWORD: i32 = 86;
    pub(super) const FILE_EXISTS: i32 = 80;
    pub(super) const DISK_FULL: i32 = 112;
    pub(super) const SEM_TIMEOUT: i32 = 121;
    pub(super) const ALREADY_EXISTS: i32 = 183;
    pub(super) const NO_NET_OR_BAD_PATH: i32 = 1203;
    pub(super) const SESSION_CREDENTIAL_CONFLICT: i32 = 1219;
    pub(super) const NO_NETWORK: i32 = 1222;
    pub(super) const NETWORK_UNREACHABLE: i32 = 1231;
    pub(super) const HOST_UNREACHABLE: i32 = 1232;
    pub(super) const LOGON_FAILURE: i32 = 1326;
    pub(super) const ACCOUNT_RESTRICTION: i32 = 1327;
    pub(super) const ACCOUNT_DISABLED: i32 = 1331;
    pub(super) const ACCOUNT_LOCKED_OUT: i32 = 1909;
    pub(super) const NOT_CONNECTED: i32 = 2250;
}

/// What a failed call on the share means (module doc); `what` says which call, in words.
pub(crate) fn of_io(error: &io::Error, what: impl Into<Kept>) -> TargetError {
    let why = match error.raw_os_error() {
        Some(code::DISK_FULL | code::HANDLE_DISK_FULL) => kept!("share.full"),
        Some(code::SESSION_CREDENTIAL_CONFLICT) => kept!("share.other_user"),
        Some(code::LOGON_FAILURE | code::INVALID_PASSWORD) => kept!("share.wrong_login"),
        Some(code::FILE_EXISTS | code::ALREADY_EXISTS) => kept!("why.taken"),
        _ => error.to_string().into(),
    };
    TargetError::of_call(problem_of(error), what, why)
}

/// The class of `error` (module doc).
pub(crate) fn problem_of(error: &io::Error) -> Problem {
    match error.raw_os_error() {
        Some(code::FILE_NOT_FOUND | code::PATH_NOT_FOUND) => Problem::Missing,
        Some(code::FILE_EXISTS | code::ALREADY_EXISTS) => Problem::Taken,
        Some(code::DISK_FULL | code::HANDLE_DISK_FULL) => Problem::Full,
        Some(
            code::ACCESS_DENIED
            | code::NETWORK_ACCESS_DENIED
            | code::INVALID_PASSWORD
            | code::SESSION_CREDENTIAL_CONFLICT
            | code::LOGON_FAILURE
            | code::ACCOUNT_RESTRICTION..=code::ACCOUNT_DISABLED
            | code::ACCOUNT_LOCKED_OUT,
        ) => Problem::KeysRefused,
        Some(
            code::REM_NOT_LIST
            | code::BAD_NETPATH
            | code::UNEXP_NET_ERR
            | code::NETNAME_DELETED
            | code::BAD_NET_NAME
            | code::SEM_TIMEOUT
            | code::NO_NET_OR_BAD_PATH
            | code::NO_NETWORK
            | code::NETWORK_UNREACHABLE
            | code::HOST_UNREACHABLE
            | code::NOT_CONNECTED,
        ) => Problem::Unreachable,
        Some(code::SHARING_VIOLATION | code::LOCK_VIOLATION | code::NETWORK_BUSY) => Problem::Busy,
        _ => match error.kind() {
            io::ErrorKind::NotFound => Problem::Missing,
            io::ErrorKind::PermissionDenied => Problem::KeysRefused,
            io::ErrorKind::TimedOut | io::ErrorKind::ConnectionReset => Problem::Unreachable,
            _ => Problem::Busy,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn os(code: i32) -> io::Error {
        io::Error::from_raw_os_error(code)
    }

    /// Each failure the user can act on lands in the class that acts on it (module doc).
    #[test]
    fn a_shares_failures_sort_by_what_the_owner_can_do() {
        for (code, problem) in [
            (code::BAD_NETPATH, Problem::Unreachable),
            (code::BAD_NET_NAME, Problem::Unreachable),
            (code::HOST_UNREACHABLE, Problem::Unreachable),
            (code::ACCESS_DENIED, Problem::KeysRefused),
            (code::LOGON_FAILURE, Problem::KeysRefused),
            (code::ACCOUNT_LOCKED_OUT, Problem::KeysRefused),
            (code::SESSION_CREDENTIAL_CONFLICT, Problem::KeysRefused),
            (code::DISK_FULL, Problem::Full),
            (code::HANDLE_DISK_FULL, Problem::Full),
            (code::SHARING_VIOLATION, Problem::Busy),
            (code::FILE_NOT_FOUND, Problem::Missing),
            (code::PATH_NOT_FOUND, Problem::Missing),
        ] {
            assert_eq!(problem_of(&os(code)), problem, "Win32 code {code}");
        }
        let full = of_io(&os(code::DISK_FULL), "Writing the clip");
        assert_eq!(full.what.said(), "Writing the clip: the share is full");
        let wrong = of_io(&os(code::LOGON_FAILURE), "Connecting");
        assert_eq!(wrong.what.said(), "Connecting: the user name or password is wrong");
        let other = io::Error::other("odd");
        assert_eq!(problem_of(&other), Problem::Busy, "tried again later");
    }
}
