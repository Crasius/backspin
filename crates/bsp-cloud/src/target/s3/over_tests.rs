//! A changed file beside a video that an earlier build sent under a name others may have.

use super::super::store::{Act, Store, Ways};
use super::*;
use crate::secret::S3Keys;
use crate::settings::S3Target as S3Settings;
use crate::target::{ObjectPlan, Piece, Recorded, RemoteStat, Target as _};
use crate::verify::Md5;
use bsp_i18n::text;
use bsp_model::units::ByteSize;

fn target(endpoint: &str) -> S3Target {
    let place = S3Settings {
        endpoint: endpoint.to_owned(),
        bucket: "bucket".to_owned(),
        prefix: "clips".to_owned(),
        ..S3Settings::default()
    };
    let keys = S3Keys::new("test-access".to_owned(), "test-secret-0001".to_owned()).unwrap();
    S3Target::new(&place, &keys, false).unwrap()
}

/// What replaces an object says which one, where the service documents that. Nothing is asked for then.
#[test]
fn a_write_names_the_object_it_replaces_where_that_is_documented() {
    let own = RemoteStat { etag: "\"tag\"".to_owned(), ..RemoteStat::default() };
    let own = Over::One(own);
    for endpoint in
        ["https://s3.eu-central-1.amazonaws.com", "https://account.r2.cloudflarestorage.com"]
    {
        let named = condition(&target(endpoint), text!("call.object"), ("clips/a.json", &own));
        assert_eq!(named, Ok(Some(("if-match", "\"tag\""))), "{endpoint}");
        let what = text!("call.object");
        let new = condition(&target(endpoint), what, ("clips/a.json", &Over::Nothing));
        assert_eq!(new, Ok(Some(("if-none-match", "*"))), "{endpoint}");
    }
}

/// Elsewhere the object is looked at right before, and another one stays.
#[test]
fn a_file_goes_in_the_place_of_the_one_that_is_meant() {
    let store = Store::start(Ways::Md5);
    let target = target(&store.endpoint());
    let put = |bytes: &[u8], over: Option<&Recorded>| {
        let plan = ObjectPlan {
            name: "clips/cs2/clip.json".to_owned(),
            is_full_name: true,
            size: ByteSize::from_bytes(bytes.len() as u64),
            part_size: ByteSize::from_bytes(1000),
            checksum: false,
            over: over.map(|own| Over::One(own.stat.clone())),
        };
        let session = target.begin(&plan, None).unwrap();
        let mut body = bytes;
        let (len, md5) = (bytes.len() as u64, Some(Md5::of(bytes)));
        let piece = Piece { number: 1, len, md5, crc64nvme: None, body: &mut body, cut: None };
        let sent = target.send(&session, piece)?;
        let stat = RemoteStat { size: plan.size, etag: sent.etag, ..RemoteStat::default() };
        Ok::<_, TargetError>(Recorded { object: plan.name, stat })
    };
    let first = put(b"one", None).unwrap();
    let second = put(b"two", Some(&first)).unwrap();
    assert_eq!(put(b"three", Some(&first)).unwrap_err().problem, Problem::Taken);
    assert_eq!(*store.object("clips/cs2/clip.json").unwrap(), b"two");
    store.meets(|_| Act::Serve);
    target.delete(&second).unwrap();
    assert_eq!(put(b"three", Some(&second)).unwrap_err().problem, Problem::Missing);
}
