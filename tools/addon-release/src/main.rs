//! Brings one of our add-ons out alone, in the job of its tag (docs/release.md, An add-on alone).
//!
//! - **It never sees a private key.** It writes what is to be signed, OpenSSL signs in between, and it
//!   goes on only when the signature counts by the public keys of this source. So nothing comes out
//!   that a Backspin of this source would refuse.
//! - **What the tag says is what comes out**: the id and the version of the package are the tag's.
//! - **`release.json`** beside the add-on's source says what its package does not ([`Release`]).

#![expect(clippy::print_stdout, clippy::print_stderr, reason = "a command line tool")]

use std::collections::BTreeMap;
use std::fs;
use std::io::{Cursor, Write as _};
use std::path::Path;
use std::process::ExitCode;

use backspin_contract::package::{COMPILED_FILE, PACKAGE_FILE, Package};
use bsp_signed::{
    CalledBack, Keys, LIST_FILE, List, MOST_LIST, MOST_PROOF, Offer, PACKED, PROOF_FILE, Proof,
    Refusal, SIGNATURE_FILE, Signed, bounded, offered, signable, signed_list,
};
use semver::Version;
use serde::Deserialize;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

const HELP: &str = "\
addon-release brings one of our add-ons out alone (docs/release.md)

  addon-release prove <package> <release.json> <tag>        write proof.json into the package
  addon-release seal <package> <release.json> <list> <to>   write the signed package as one file into
                                                            <to>, and the next list as addons.json;
                                                            <list> is `first` where there is none yet
  addon-release list <addons.json> <signature> <to>         write the signed list into <to>
  addon-release call-back <list> <daily.der> <to>           write the next list as addons.json, which
                                                            says that this public key counts no more,
                                                            for the reserve key to sign
";

/// The next list before it is signed.
const UNSIGNED: &str = "addons.json";
/// Each language of the app has the news of each version.
const LANGUAGES: [&str; 3] = ["en", "de", "es"];

type Result<T = ()> = std::result::Result<T, String>;

/// What an add-on's folder says of the version that comes out next.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Release {
    /// The oldest Backspin that takes it: where its game's rules or its data use something new, the
    /// one that has it.
    backspin: Version,
    /// What changed, a sentence or two for the user, by the language.
    news: BTreeMap<String, String>,
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let done = match args[..] {
        ["prove", package, release, tag] => prove(package.as_ref(), release.as_ref(), tag),
        ["seal", package, release, list, to] => {
            seal(package.as_ref(), release.as_ref(), list, to.as_ref())
        }
        ["list", list, signature, to] => sign_list(list.as_ref(), signature.as_ref(), to.as_ref()),
        ["call-back", list, key, to] => call_back(list.as_ref(), key.as_ref(), to.as_ref()),
        _ => Err(HELP.to_owned()),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("addon-release: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Writes the proof of the package in `folder`, which is the one of `tag`.
fn prove(folder: &Path, release: &Path, tag: &str) -> Result {
    let Package { id, version, .. } = package(folder)?;
    let named = format!("addon/{id}/v{version}");
    if tag != named {
        return Err(format!("the tag {tag} is not {named}, which the package is"));
    }
    if folder.join(COMPILED_FILE).exists() {
        return Err(format!("no package that comes alone has machine code: `{COMPILED_FILE}`"));
    }
    let Release { backspin, .. } = Release::read(release)?;
    let proof = Proof::of(folder, backspin).map_err(|error| at(folder, &error))?;
    write(&folder.join(PROOF_FILE), &proof)
}

/// Writes the package in `folder`, which is signed by now, as one file into `to`, and beside it the
/// list after `list` to be signed.
fn seal(folder: &Path, release: &Path, list: &str, to: &Path) -> Result {
    let keys = keys();
    let read = |name: &str| read(&folder.join(name), MOST_PROOF);
    let (bytes, signature) = (read(PROOF_FILE)?, read(SIGNATURE_FILE)?);
    let proof = keys.proof(&bytes, &signature).map_err(|why| refused("the proof", why))?;
    let files = signable(folder).map_err(|error| at(folder, &error))?;
    proof.holds(folder, &files)?;
    let sealed = zipped(folder, &proof)?;

    let before = if list == "first" { List::empty() } else { list_in(list.as_ref())? };
    let Package { id, name, version, contract, setup, .. } = package(folder)?;
    let version = Version::parse(&version).map_err(|error| format!("{version}: {error}"))?;
    let Signed { bytes, sha256 } = Signed::of(&sealed);
    let file = format!("{id}-{version}.{PACKED}");
    let (Release { news, .. }, offers) = (Release::read(release)?, offered(&setup));
    let (backspin, needs) = (proof.backspin, setup.needs_addons);
    write(&to.join(&file), &sealed)?;
    let offer =
        Offer { name, version, backspin, contract, file, bytes, sha256, news, needs, offers };
    unsigned(&before.with(&id, offer)?, to)
}

/// Writes the list after the one in `list`, by which the daily key in the file `key` counts no more.
fn call_back(list: &Path, key: &Path, to: &Path) -> Result {
    let gone = bsp_signed::key(&read(key, MOST_PROOF)?);
    let gone = gone.ok_or_else(|| format!("{}: there is no key in it", key.display()))?;
    unsigned(&list_in(list)?.calling_back(&gone), to)
}

/// The signed list in `file`.
fn list_in(file: &Path) -> Result<List> {
    keys().list(&read(file, MOST_LIST)?).map_err(|why| refused("the list that is out", why))
}

fn unsigned(list: &List, to: &Path) -> Result {
    let list = serde_json::to_vec(list).map_err(|error| error.to_string())?;
    write(&to.join(UNSIGNED), &list)
}

/// Writes the file with the list in `list` and its `signature` into the folder `to`.
fn sign_list(list: &Path, signature: &Path, to: &Path) -> Result {
    let file = signed_list(&read(list, MOST_LIST)?, &read(signature, MOST_PROOF)?);
    let is_small = u64::try_from(file.len()).is_ok_and(|own| own <= MOST_LIST);
    if !is_small {
        return Err(format!("the list is larger than a Backspin reads, {MOST_LIST} bytes"));
    }
    let own = keys().list(&file).map_err(|why| refused("the list", why))?;
    println!("list {} with {} add-ons", own.number, own.addons.len());
    write(&to.join(LIST_FILE), &file)
}

impl Release {
    fn read(file: &Path) -> Result<Self> {
        let own: Self = json(file)?;
        let is_told =
            |language: &&str| own.news.get(*language).is_some_and(|own| !own.trim().is_empty());
        if own.news.len() != LANGUAGES.len() || !LANGUAGES.iter().all(is_told) {
            let languages = LANGUAGES.join(", ");
            return Err(format!("{}: `news` has to say it in {languages}", file.display()));
        }
        let now = env!("CARGO_PKG_VERSION");
        if Version::parse(now).is_ok_and(|now| own.backspin > now) {
            return Err(format!("{}: Backspin {} is not out", file.display(), own.backspin));
        }
        Ok(own)
    }
}

/// The package as one file: its proof first, then what that names.
fn zipped(folder: &Path, proof: &Proof) -> Result<Vec<u8>> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let names = [PROOF_FILE, SIGNATURE_FILE].into_iter();
    for name in names.chain(proof.files.keys().map(String::as_str)) {
        let bytes = fs::read(folder.join(name)).map_err(|error| at(&folder.join(name), &error))?;
        let written = zip.start_file(name, SimpleFileOptions::default());
        written.map_err(|error| error.to_string())?;
        zip.write_all(&bytes).map_err(|error| error.to_string())?;
    }
    zip.finish().map(Cursor::into_inner).map_err(|error| error.to_string())
}

/// The keys of this source. What was called back is on the users' PCs and in the list alone.
fn keys() -> Keys {
    Keys::without(Some(&CalledBack::default()))
}

fn refused(what: &str, why: Refusal) -> String {
    let why = match why {
        Refusal::Damaged => "does not read",
        Refusal::Unknown => "is signed by no key in crates/bsp-signed/keys",
        Refusal::CalledBack => "is signed by a key that counts no more",
        Refusal::Newer => "says something a Backspin of this source does not take",
    };
    format!("{what} {why}")
}

fn package(folder: &Path) -> Result<Package> {
    json(&folder.join(PACKAGE_FILE))
}

fn json<T: for<'de> Deserialize<'de>>(file: &Path) -> Result<T> {
    let bytes = fs::read(file).map_err(|error| at(file, &error))?;
    serde_json::from_slice(&bytes).map_err(|error| at(file, &error))
}

fn read(file: &Path, most: u64) -> Result<Vec<u8>> {
    bounded(file, most).map_err(|error| at(file, &error))
}

fn write(file: &Path, bytes: &[u8]) -> Result {
    fs::write(file, bytes).map_err(|error| at(file, &error))
}

fn at(file: &Path, error: &dyn std::error::Error) -> String {
    format!("{}: {error}", file.display())
}

#[cfg(test)]
mod tests;
