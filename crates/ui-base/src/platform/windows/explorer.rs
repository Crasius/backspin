//! Explorer through the shell's own calls, never through a command line: a path with spaces,
//! commas or any other character reaches the shell as it is, since nothing quotes or parses it.
//!
//! - **Show in folder** ([`show`]): `SHOpenFolderAndSelectItems` with the file's full item id and
//!   no children, which opens its folder with the file selected and reuses an Explorer window
//!   that already shows that folder \[docs\]. `explorer /select,<path>` broke on spaces: Rust
//!   quoted the whole argument, `"/select,C:\...\a b.mp4"`, which Explorer does not parse.
//! - **Show a batch** ([`show_selected`]): the same call with the folder's full item id and one
//!   child id per file, which opens one window on the folder with every file selected (a batch of
//!   exports). The shell selects children of the one folder it opens \[docs\], so a file elsewhere
//!   is left out ([`selection`]); the call with more than one item is untested by us.
//! - **Open a folder** ([`open`]): `ShellExecuteW` with the folder as its file.
//! - **Open a web page** ([`open_link`]): the same call with an `https://` address, which the shell
//!   hands to the default browser \[docs\]; About's publisher link. Only a plain `https://` address
//!   passes ([`is_web_address`]): no other scheme, no space, quote or control character, so the
//!   call never starts a program or opens a file. A test build (`test-support`) checks the address
//!   the same way but keeps it (`opened_links`) instead of calling the shell, so no walkthrough
//!   opens a browser; About's link and the Settings sidebar's support link go through it.
//!
//! All run on a short-lived thread in a single-threaded apartment (the shell's calls want COM
//! \[docs\]), so the UI thread never waits for Explorer. A path that does not exist fails at
//! once on the calling thread; a shell call that fails later has nobody left to tell.

#![expect(unsafe_code, reason = "shell calls that open Explorer; each unsafe block makes one call")]

use std::io;
use std::os::windows::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};
use std::thread;

use ::windows::Win32::Foundation::E_INVALIDARG;
use ::windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
};
use ::windows::Win32::UI::Shell::Common::ITEMIDLIST;
use ::windows::Win32::UI::Shell::{
    ILCreateFromPathW, ILFindLastID, ILFree, SHOpenFolderAndSelectItems,
};
use ::windows::core::PCWSTR;
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// What the shell does with the path.
enum Ask {
    Select,
    Open,
    /// Select these files, each a [`shell_path`] in the folder.
    SelectMany(Vec<Vec<u16>>),
}

/// Opens the folder of `file` in Explorer with the file selected.
pub fn show(file: &Path) -> io::Result<()> {
    hand_over(file, Ask::Select)
}

/// Opens `folder` in Explorer.
pub fn open(folder: &Path) -> io::Result<()> {
    hand_over(folder, Ask::Open)
}

/// Opens the web page `address` in the default browser; an address that is not a plain
/// `https://` one ([`is_web_address`]) fails at once with `InvalidInput`.
pub fn open_link(address: &str) -> io::Result<()> {
    if !is_web_address(address) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "not an https:// address"));
    }
    hand_link(address)
}

/// Hands the checked `address` to the shell.
#[cfg(not(any(test, feature = "test-support")))]
fn hand_link(address: &str) -> io::Result<()> {
    let target: Vec<u16> = address.encode_utf16().chain(std::iter::once(0)).collect();
    thread::Builder::new()
        .name("ui-base link".to_owned())
        .spawn(move || in_apartment(&target, &Ask::Open))
        .map(drop)
}

/// The tests' hand-over (module doc of `platform`, [`super::super::open_link`]): no browser
/// opens; the address is kept on this thread, or refused while [`refuse_links`] says so.
#[cfg(any(test, feature = "test-support"))]
fn hand_link(address: &str) -> io::Result<()> {
    if LINKS_REFUSED.get() {
        return Err(io::Error::other("no default browser is set"));
    }
    OPENED_LINKS.with_borrow_mut(|opened| opened.push(address.to_owned()));
    Ok(())
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static OPENED_LINKS: std::cell::RefCell<Vec<String>> =
        const { std::cell::RefCell::new(Vec::new()) };
    static LINKS_REFUSED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The addresses a test build's [`open_link`] took on this thread, in order.
#[cfg(any(test, feature = "test-support"))]
pub fn opened_links() -> Vec<String> {
    OPENED_LINKS.with_borrow(Clone::clone)
}

/// Whether a test build's [`open_link`] refuses on this thread from now on, as a shell without a
/// browser does.
#[cfg(any(test, feature = "test-support"))]
pub fn refuse_links(is_refused: bool) {
    LINKS_REFUSED.set(is_refused);
}

/// Whether `address` is an `https://` address with a host and nothing the shell could read as
/// more than one: no whitespace, quote, angle bracket or control character.
fn is_web_address(address: &str) -> bool {
    let Some(rest) = address.strip_prefix("https://") else { return false };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let is_plain = |c: char| !(c.is_whitespace() || c.is_control() || "\"'<>`^{}|\\".contains(c));
    !host.is_empty() && address.chars().all(is_plain)
}

/// Opens `folder` in Explorer with each of `files` that stands in it selected; fails at once when
/// the folder is gone or none of the files is there ([`selection`]).
pub fn show_selected(folder: &Path, files: &[PathBuf]) -> io::Result<()> {
    std::fs::metadata(folder)?;
    let chosen = selection(folder, files, Path::is_file)?;
    hand_over(folder, Ask::SelectMany(chosen))
}

/// The files the shell selects in `folder`, as shell paths: the ones directly in it that `exists`
/// says are there, each once, in the order given. A file in another folder is left out, since the
/// shell selects only children of the folder it opens. None left is `NotFound`.
fn selection(
    folder: &Path,
    files: &[PathBuf],
    exists: impl Fn(&Path) -> bool,
) -> io::Result<Vec<Vec<u16>>> {
    let folder = shell_path(folder);
    let folder = trimmed(&folder);
    let mut chosen: Vec<Vec<u16>> = Vec::with_capacity(files.len());
    for file in files {
        let path = shell_path(file);
        let in_folder =
            file.parent().is_some_and(|parent| same(trimmed(&shell_path(parent)), folder));
        let is_new = !chosen.iter().any(|seen| same(seen, &path));
        if in_folder && is_new && exists(file) {
            chosen.push(path);
        }
    }
    if chosen.is_empty() {
        return Err(io::Error::new(io::ErrorKind::NotFound, "none of the files is in the folder"));
    }
    Ok(chosen)
}

/// A shell path without its NUL and its trailing separators, for comparing folders.
fn trimmed(path: &[u16]) -> &[u16] {
    let is_end = |unit: &u16| [0, u16::from(b'\\'), u16::from(b'/')].contains(unit);
    let end = path.iter().rposition(|unit| !is_end(unit)).map_or(0, |last| last + 1);
    path.get(..end).unwrap_or_default()
}

/// Whether two paths name the same item: Windows compares names without case. ASCII folding only
/// (our own simplification): a name that differs only in a non-ASCII letter's case counts as
/// another, which at worst selects a file twice.
fn same(a: &[u16], b: &[u16]) -> bool {
    let unify = |unit: u16| match u8::try_from(unit) {
        Ok(b'/') => u16::from(b'\\'),
        Ok(byte) => u16::from(byte.to_ascii_lowercase()),
        Err(_) => unit,
    };
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| unify(*x) == unify(*y))
}

fn hand_over(path: &Path, ask: Ask) -> io::Result<()> {
    // The one failure the user can act on, told at once: the file or folder is gone.
    std::fs::metadata(path)?;
    let target = shell_path(path);
    thread::Builder::new()
        .name("ui-base explorer".to_owned())
        .spawn(move || in_apartment(&target, &ask))
        .map(drop)
}

/// `path` as the shell takes it: UTF-16 with its NUL, every character as it is, and without the
/// `\\?\` prefix of a canonical drive path, which the shell's parser does not take.
fn shell_path(path: &Path) -> Vec<u16> {
    let wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    let verbatim: Vec<u16> = r"\\?\".encode_utf16().collect();
    let is_drive = wide.get(verbatim.len() + 1) == Some(&u16::from(b':'));
    let start = if wide.starts_with(&verbatim) && is_drive { verbatim.len() } else { 0 };
    wide[start..].iter().copied().chain(std::iter::once(0)).collect()
}

fn in_apartment(target: &[u16], ask: &Ask) {
    // SAFETY: this fresh thread enters a single-threaded apartment and leaves it below.
    let entered =
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
    if entered.is_err() {
        return;
    }
    // The module doc says why a late failure is not reported.
    let _late_failure = match ask {
        Ask::Select => select(target),
        Ask::Open => open_with_shell(target),
        Ask::SelectMany(files) => select_many(target, files),
    };
    // SAFETY: balances the successful CoInitializeEx above on the same thread.
    unsafe { CoUninitialize() };
}

fn select(target: &[u16]) -> ::windows::core::Result<()> {
    // SAFETY: `target` is NUL-terminated and outlives the call.
    let item = unsafe { ILCreateFromPathW(PCWSTR(target.as_ptr())) };
    if item.is_null() {
        return Err(E_INVALIDARG.into());
    }
    // SAFETY: `item` is the file's full item id; no children means "select this item".
    let shown = unsafe { SHOpenFolderAndSelectItems(item, None, 0) };
    // SAFETY: frees the id ILCreateFromPathW allocated, once, after its last use.
    unsafe { ILFree(Some(item.cast_const())) };
    shown
}

/// An item id list the shell allocated, freed on drop.
struct ItemIds(*mut ITEMIDLIST);

impl ItemIds {
    fn of(path: &[u16]) -> ::windows::core::Result<Self> {
        // SAFETY: `path` is NUL-terminated and outlives the call.
        let ids = unsafe { ILCreateFromPathW(PCWSTR(path.as_ptr())) };
        if ids.is_null() { Err(E_INVALIDARG.into()) } else { Ok(Self(ids)) }
    }

    /// The list's last id: the item relative to its folder, inside this list's memory.
    fn last(&self) -> *const ITEMIDLIST {
        // SAFETY: `self.0` is a valid list until drop; the result points into it.
        unsafe { ILFindLastID(self.0.cast_const()) }.cast_const()
    }
}

impl Drop for ItemIds {
    fn drop(&mut self) {
        // SAFETY: frees the list ILCreateFromPathW allocated, once, after its last use.
        unsafe { ILFree(Some(self.0.cast_const())) };
    }
}

fn select_many(folder: &[u16], files: &[Vec<u16>]) -> ::windows::core::Result<()> {
    let folder = ItemIds::of(folder)?;
    // A file the shell cannot name any more is left out, as `selection` leaves out a gone one.
    let lists: Vec<ItemIds> = files.iter().filter_map(|file| ItemIds::of(file).ok()).collect();
    let children: Vec<*const ITEMIDLIST> = lists.iter().map(ItemIds::last).collect();
    if children.is_empty() {
        return Err(E_INVALIDARG.into());
    }
    // SAFETY: the folder's full list and the children's relative ids live in `folder` and
    // `lists`, both alive until after the call.
    unsafe { SHOpenFolderAndSelectItems(folder.0.cast_const(), Some(&children), 0) }
}

fn open_with_shell(target: &[u16]) -> ::windows::core::Result<()> {
    let verb: Vec<u16> = "open\0".encode_utf16().collect();
    // SAFETY: both strings are NUL-terminated and outlive the call; no window, parameters or
    // directory.
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            target.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    // ShellExecuteW reports success as a value above 32 [docs].
    if result.addr() > 32 { Ok(()) } else { Err(E_INVALIDARG.into()) }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn text(wide: &[u16]) -> String {
        let (last, body) = wide.split_last().unwrap();
        assert_eq!(*last, 0, "NUL-terminated");
        String::from_utf16(body).unwrap()
    }

    /// Regression: a clip name with spaces did not reach Explorer whole.
    #[test]
    fn a_path_reaches_the_shell_as_it_is() {
        let clip = r"C:\Users\me\Videos\Backspin\the-finals\THE FINALS 2026-11-07 20-03-09, 4 kills – Ünïcode.mp4";
        assert_eq!(text(&shell_path(Path::new(clip))), clip, "no quotes, no prefix, no change");
        let folder = r"D:\Clip folder, with spaces\";
        assert_eq!(text(&shell_path(Path::new(folder))), folder);
    }

    #[test]
    fn a_canonical_drive_path_loses_only_its_verbatim_prefix() {
        let canonical = PathBuf::from(r"\\?\D:\Clips\a b.mp4");
        assert_eq!(text(&shell_path(&canonical)), r"D:\Clips\a b.mp4");
        let unc = PathBuf::from(r"\\?\UNC\server\share\a b.mp4");
        assert_eq!(text(&shell_path(&unc)), r"\\?\UNC\server\share\a b.mp4", "kept whole");
    }

    /// A batch of exports: one window on the folder with each file once; files elsewhere, gone
    /// or named twice are left out, and the folder's case and trailing separator do not matter.
    #[test]
    fn the_selection_holds_each_present_file_of_the_folder_once() {
        let folder = Path::new(r"D:\Clips\Exports\");
        let files: Vec<PathBuf> = [
            r"D:\Clips\Exports\THE FINALS 2026-11-15 21-30-15 Triple kill - Discord.mp4",
            r"d:\clips\exports\Ace, round won - Discord.mp4",
            r"D:\Clips\EXPORTS\THE FINALS 2026-11-15 21-30-15 Triple kill - Discord.mp4",
            r"D:\Clips\Exports\Sub\Nested - Discord.mp4",
            r"D:\Clips\Elsewhere - Discord.mp4",
            r"D:\Clips\Exports\Gone - Discord.mp4",
        ]
        .map(PathBuf::from)
        .to_vec();
        let exists = |file: &Path| !file.ends_with("Gone - Discord.mp4");
        let chosen: Vec<String> =
            selection(folder, &files, exists).unwrap().iter().map(|wide| text(wide)).collect();
        assert_eq!(
            chosen,
            [
                r"D:\Clips\Exports\THE FINALS 2026-11-15 21-30-15 Triple kill - Discord.mp4",
                r"d:\clips\exports\Ace, round won - Discord.mp4",
            ]
        );
        let none = selection(folder, &files[3..5], |_| true).unwrap_err();
        assert_eq!(none.kind(), io::ErrorKind::NotFound, "nothing of the folder: nothing opens");
    }

    /// No Explorer opens in a test: a missing path fails before any thread or shell call.
    #[test]
    fn a_missing_path_fails_at_once() {
        let gone = std::env::temp_dir().join("ui-base explorer, gone 2026 Ü").join("a b.mp4");
        assert_eq!(show(&gone).unwrap_err().kind(), io::ErrorKind::NotFound);
        assert_eq!(open(gone.parent().unwrap()).unwrap_err().kind(), io::ErrorKind::NotFound);
        let batch = show_selected(gone.parent().unwrap(), std::slice::from_ref(&gone));
        assert_eq!(batch.unwrap_err().kind(), io::ErrorKind::NotFound);
    }

    /// Only a plain `https://` address reaches the shell: no other scheme, no file, nothing it
    /// could split (module doc).
    #[test]
    fn only_a_plain_https_address_opens() {
        assert!(is_web_address("https://northbyte.sh/"));
        assert!(is_web_address("https://example.org/a?b=c#d"));
        for wrong in [
            "http://northbyte.sh/",
            "file:///C:/Windows/notepad.exe",
            r"C:\Windows\notepad.exe",
            "https://",
            "https:///path",
            "https://a b",
            "https://a\"b",
            "https://a\n",
            "HTTPS://northbyte.sh/",
        ] {
            assert!(!is_web_address(wrong), "{wrong}");
            assert_eq!(
                open_link(wrong).unwrap_err().kind(),
                io::ErrorKind::InvalidInput,
                "{wrong}"
            );
        }
    }
}
