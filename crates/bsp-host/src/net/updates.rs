//! Loads what there is of our add-ons from our place on the web: the list of their versions
//! (`bsp_signed::List`) and a package of it.
//!
//! - **Only when the user asks.** Nothing here runs by itself, and a request says nothing of the user,
//!   their PC or their add-ons: it asks for a file by its name.
//! - **One address is in the program** ([`PLACE`]). It may send the request on, so the files can lie
//!   anywhere, but only to an address nobody can listen in on.
//! - **Nothing that comes from there is believed.** The list counts by its signature. A package is
//!   taken to the length the list names and no further, and is let go of when its SHA-256 is another;
//!   then it counts by its own proof, as one from a disk does (`crate::install`).
//! - **An earlier list does not come back.** The last one is kept as it came and read by the same
//!   rules, and the higher number of the two counts.

use std::fs;
use std::io::{self, Read as _, Write as _};
use std::path::Path;

use bsp_i18n::t;
use bsp_signed::{LIST_FILE, List, MOST_LIST, Offer, bounded, hex};
use bsp_store::packages::proof;
use bsp_store::{AppPaths, atomic};
use ring::digest;
use ureq::SendBody;
use ureq::http::Request;

use super::http::{Address, Lines};

/// Where the list and the packages lie.
const PLACE: &str = "https://backspin-clips.com/addons/";
const MOST_REDIRECTS: usize = 5;
/// Our own: enough that a package takes few turns, and nothing beside the package itself.
const PIECE: usize = 64 << 10;

/// What a look at the list brought.
pub(crate) struct Looked {
    pub(crate) list: List,
    /// Whether a key counts no more that counted until now.
    pub(crate) is_calling_back: bool,
}

/// Loads the list and keeps what this PC has to know of it from now on: the list itself, so that no
/// earlier one counts here any more, and the keys it calls back. The error is for the user.
pub(crate) fn look(lines: &Lines, paths: &AppPaths) -> Result<Looked, String> {
    let mut file = Vec::new();
    load(LIST_FILE, MOST_LIST, lines, &mut |piece| file.write_all(piece))?;
    let not_ours =
        |why: &dyn std::fmt::Debug| lost(LIST_FILE, format!("it does not count: {why:?}"));
    let list = proof::keys(paths).list(&file).map_err(|why| not_ours(&why))?;
    let is_calling_back = proof::call_back(paths, &list.called_back).unwrap_or_else(|error| {
        // It is said again with the next look, and holds as soon as it is kept.
        tracing::error!("what was called back is not kept: {error}");
        false
    });
    let kept = paths.addon_list_file();
    let before = bounded(&kept, MOST_LIST).ok();
    let before = before.and_then(|file| proof::keys(paths).list(&file).ok());
    if let Some(before) = before.filter(|before| before.number > list.number) {
        tracing::warn!("the list {} is older than {}, which was here", list.number, before.number);
        return Ok(Looked { list: before, is_calling_back });
    }
    if let Err(error) = atomic::write(&kept, &file) {
        tracing::error!("the list of add-ons is not kept: {error}");
    }
    Ok(Looked { list, is_calling_back })
}

/// Loads the package of `offer` into the new file `to`; `tell` hears each hundredth of it. The error is
/// for the user.
pub(crate) fn package(
    offer: &Offer,
    to: &Path,
    lines: &Lines,
    tell: &dyn Fn(u8),
) -> Result<(), String> {
    let name = offer.name.as_str();
    let not_kept = |error: &io::Error| {
        tracing::error!("{name} was not written: {error}");
        match error.kind() {
            io::ErrorKind::StorageFull => t!("install.no_room", name),
            _ => t!("install.not_copied", name),
        }
    };
    let mut file = fs::File::create(to).map_err(|error| not_kept(&error))?;
    let (mut sum, mut length, mut told) = (digest::Context::new(&digest::SHA256), 0_u64, 0);
    let mut failed = None;
    let loaded = load(&offer.file, offer.bytes, lines, &mut |piece| {
        sum.update(piece);
        length += piece.len() as u64;
        file.write_all(piece).inspect_err(|error| failed = Some(not_kept(error)))?;
        let hundredth = u8::try_from(length * 100 / offer.bytes.max(1)).unwrap_or(100);
        if hundredth > told {
            told = hundredth;
            tell(told);
        }
        Ok(())
    });
    if let Some(why) = failed {
        return Err(why);
    }
    loaded?;
    if length != offer.bytes || hex(sum.finish().as_ref()) != offer.sha256 {
        tracing::warn!("what came as {} is another file", offer.file);
        return Err(t!("updates.other_file", name));
    }
    Ok(())
}

/// Gives the file `name` of our place to `took`, piece by piece, and no more than `most` bytes of it.
fn load(
    name: &str,
    most: u64,
    lines: &Lines,
    took: &mut dyn FnMut(&[u8]) -> io::Result<()>,
) -> Result<(), String> {
    let mut url = format!("{PLACE}{name}");
    for _ in 0..=MOST_REDIRECTS {
        let address = Address::read(&url).map_err(|fault| lost(name, &fault.text))?;
        if !address.is_secret() {
            return Err(lost(name, "it is sent on to an address without TLS"));
        }
        let dialled = lines.world.dialled(address.uri());
        let line = lines.kept.calls().line(dialled.authority().map_or("", |own| own.as_str()));
        let request = Request::get(dialled).header("user-agent", "Backspin").body(SendBody::none());
        let request = request.map_err(|error| lost(name, error))?;
        let mut answer = line.agent().run(request).map_err(|error| {
            tracing::warn!("{name} did not come: {error}");
            t!("updates.unreachable", host = address.host.as_str())
        })?;
        let status = answer.status().as_u16();
        if matches!(status, 301..=303 | 307 | 308) {
            let to = answer.headers().get("location").and_then(|own| own.to_str().ok());
            url = address.on(to.ok_or_else(|| lost(name, "it is sent on to nowhere"))?);
            continue;
        }
        if status != 200 {
            return Err(lost(name, format!("{} answers {status}", address.host)));
        }
        let mut body = answer.body_mut().as_reader().take(most.saturating_add(1));
        let (mut piece, mut length) = (vec![0; PIECE], 0);
        loop {
            let read = body.read(&mut piece).map_err(|error| {
                tracing::warn!("{name} broke off after {length} bytes: {error}");
                t!("updates.unreachable", host = address.host.as_str())
            })?;
            length += read as u64;
            if read == 0 {
                return Ok(());
            }
            if length > most {
                return Err(lost(name, "it is longer than it says"));
            }
            took(&piece[..read]).map_err(|error| lost(name, error))?;
        }
    }
    Err(lost(name, "it is sent on and on"))
}

/// Something at our place is not as it has to be: `why` is for the log.
fn lost(name: &str, why: impl std::fmt::Display) -> String {
    tracing::warn!("{name} cannot be loaded: {why}");
    t!("updates.not_loaded").to_owned()
}
