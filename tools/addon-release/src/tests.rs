//! The way of a version from its package to the list (`super`), signed with the keys of the tests in
//! the place of OpenSSL.

use std::path::PathBuf;

use backspin_contract::CONTRACT;
use bsp_signed::testing::{FOREIGN, PUBLISHED, Pair, RESERVE, by};

use super::*;

/// A folder of this test, removed at the end.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let folder =
            std::env::temp_dir().join(format!("bsp-release-{}-{name}", std::process::id()));
        let _stale = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("out")).unwrap();
        Self(folder)
    }

    /// The package `tags` of `version`, and its `release.json`.
    fn package(&self, version: &str) -> (PathBuf, PathBuf) {
        let folder = self.0.join("tags");
        fs::create_dir_all(folder.join("pictures")).unwrap();
        let package = format!(
            r#"{{"id":"tags","name":"Tags","version":"{version}","contract":{CONTRACT},"regions":["tags/list"],"needs_addons":[{{"addon":"organise","from":"1.0","why":"to sort"}}]}}"#
        );
        fs::write(folder.join(PACKAGE_FILE), package).unwrap();
        fs::write(folder.join("pictures").join("a.png"), "picture").unwrap();
        let release = self.0.join("release.json");
        fs::write(&release, r#"{"backspin":"0.8.0","news":{"en":"New","de":"Neu","es":"Nuevo"}}"#)
            .unwrap();
        (folder, release)
    }

    /// Everything the job does with `version`, signed by `pair`; the list that is out then.
    fn bring_out(&self, version: &str, list: &str, pair: &Pair) -> Result<List> {
        let (folder, release) = self.package(version);
        let sign = |file: &Path, to: &Path| write(to, &by(pair, &read(file, MOST_LIST)?));
        let out = self.0.join("out");
        prove(&folder, &release, &format!("addon/tags/v{version}"))?;
        sign(&folder.join(PROOF_FILE), &folder.join(SIGNATURE_FILE))?;
        seal(&folder, &release, list, &out)?;
        sign(&out.join(UNSIGNED), &out.join("addons.sig"))?;
        sign_list(&out.join(UNSIGNED), &out.join("addons.sig"), &out)?;
        list_in(&out.join(LIST_FILE))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _gone = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_version_comes_out_as_one_file_that_the_list_names() {
    let folder = Folder::new("comes-out");
    let first = folder.bring_out("1.0.0", "first", &PUBLISHED).unwrap();
    assert_eq!(first.number, 1);
    let list = folder.0.join("out").join(LIST_FILE);
    let next = folder.bring_out("1.1.0", list.to_str().unwrap(), &PUBLISHED).unwrap();
    assert_eq!(next.number, 2);

    let tags = &next.addons["tags"];
    assert_eq!(
        (tags.version.to_string(), tags.file.as_str()),
        ("1.1.0".to_owned(), "tags-1.1.0.bspaddon")
    );
    assert_eq!((tags.contract, tags.backspin.to_string()), (CONTRACT, "0.8.0".to_owned()));
    assert_eq!((tags.news["de"].as_str(), tags.needs[0].addon.as_str()), ("Neu", "organise"));
    assert!(tags.offers.contains("tags/list"));
    let sealed = fs::read(folder.0.join("out").join(&tags.file)).unwrap();
    assert_eq!(Signed::of(&sealed), Signed { bytes: tags.bytes, sha256: tags.sha256.clone() });
    let mut zip = zip::ZipArchive::new(Cursor::new(sealed)).unwrap();
    let count = zip.len();
    let name = |at| zip.by_index(at).unwrap().name().unwrap().into_owned();
    let names: Vec<_> = (0..count).map(name).collect();
    assert_eq!(names, ["proof.json", "proof.sig", "addon.json", "pictures/a.png"]);

    let again = folder.bring_out("1.1.0", list.to_str().unwrap(), &PUBLISHED).unwrap_err();
    assert!(again.contains("is out already"), "{again}");
}

#[test]
fn nothing_comes_out_that_a_backspin_would_refuse() {
    let folder = Folder::new("refused");
    let why = folder.bring_out("1.0.0", "first", &FOREIGN).unwrap_err();
    assert!(why.contains("crates/bsp-signed/keys"), "{why}");
    let (package, release) = folder.package("1.0.0");
    for tag in ["addon/tags/v1.0.1", "addon/other/v1.0.0", "v1.0.0"] {
        assert!(prove(&package, &release, tag).unwrap_err().contains("addon/tags/v1.0.0"));
    }
    let proves = || prove(&package, &release, "addon/tags/v1.0.0");
    assert_eq!(proves(), Ok(()));
    let says = |text: &str| fs::write(&release, text).unwrap();
    says(r#"{"backspin":"0.8.0","news":{"en":"New","de":" ","es":"Nuevo"}}"#);
    assert!(proves().unwrap_err().contains("en, de, es"));
    says(r#"{"backspin":"99.0.0","news":{"en":"New","de":"Neu","es":"Nuevo"}}"#);
    assert!(proves().unwrap_err().contains("is not out"));
    let (package, release) = folder.package("1.0.0");
    fs::write(package.join(COMPILED_FILE), "code").unwrap();
    assert!(prove(&package, &release, "addon/tags/v1.0.0").unwrap_err().contains("machine code"));

    // A file came to it after it was signed.
    let folder = Folder::new("changed");
    folder.bring_out("1.0.0", "first", &PUBLISHED).unwrap();
    let package = folder.0.join("tags");
    fs::write(package.join("more"), "").unwrap();
    let why = seal(&package, &folder.0.join("release.json"), "first", &folder.0.join("out"));
    assert!(why.unwrap_err().contains("`more` was not signed"));
}

/// The daily key was stolen: the reserve says so, in a list that still names what there is.
#[test]
fn the_reserve_key_calls_the_daily_one_back() {
    let folder = Folder::new("call-back");
    folder.bring_out("1.0.0", "first", &PUBLISHED).unwrap();
    let out = folder.0.join("out");
    let key = folder.0.join("daily.der");
    let before = [0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00];
    fs::write(&key, [&before[..], &PUBLISHED.1].concat()).unwrap();
    call_back(&out.join(LIST_FILE), &key, &out).unwrap();
    let list = fs::read(out.join(UNSIGNED)).unwrap();
    fs::write(out.join("addons.sig"), by(&RESERVE, &list)).unwrap();
    sign_list(&out.join(UNSIGNED), &out.join("addons.sig"), &out).unwrap();
    let own = keys().list(&fs::read(out.join(LIST_FILE)).unwrap()).unwrap();
    assert_eq!((own.number, own.addons.len()), (2, 1));
    let left = Keys::without(Some(&own.called_back));
    let list = signed_list(&list, &by(&PUBLISHED, &list));
    assert_eq!(left.list(&list), Err(Refusal::CalledBack));
}
