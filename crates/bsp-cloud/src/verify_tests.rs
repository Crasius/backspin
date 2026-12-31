use crate::TargetId;

use super::*;
use crate::Objects;

fn stat(size: u64, etag: &str, crc64nvme: Option<u64>) -> RemoteStat {
    let size = ByteSize::from_bytes(size);
    RemoteStat { size, etag: etag.to_owned(), crc64nvme, ..RemoteStat::default() }
}

fn sent(size: u64, etag: &str, crc64nvme: Option<u64>) -> Sent {
    Sent { size: ByteSize::from_bytes(size), etag: Some(etag.to_owned()), crc64nvme }
}

#[test]
fn an_md5_is_hex_in_an_etag_and_base64_in_a_header() {
    // RFC 1321, appendix A.5.
    let empty = Md5::of(b"");
    assert_eq!(empty.to_string(), "d41d8cd98f00b204e9800998ecf8427e");
    assert_eq!(empty.to_base64(), "1B2M2Y8AsgTpgAmY7PhCfg==");
    assert_eq!(Md5::of(b"abc").to_string(), "900150983cd24fb0d6963f7d28e17f72");
    assert_eq!(Md5::from_hex("900150983CD24FB0D6963F7D28E17F72"), Some(Md5::of(b"abc")));
    for not_hex in ["", "900150983cd24fb0d6963f7d28e17f7", "g00150983cd24fb0d6963f7d28e17f72"] {
        assert_eq!(Md5::from_hex(not_hex), None, "{not_hex}");
    }
    let json = serde_json::to_string(&empty).unwrap();
    assert_eq!(json, "\"d41d8cd98f00b204e9800998ecf8427e\"");
    assert_eq!(serde_json::from_str::<Md5>(&json).unwrap(), empty);
}

#[test]
fn the_expected_etag_is_the_md5_for_one_piece_and_the_md5_of_md5s_with_a_count_for_parts() {
    let (a, b) = (Md5::of(b"first part"), Md5::of(b"second part"));
    assert_eq!(expected_etag(&[a], true), a.to_string());
    let both: Vec<u8> = a.as_bytes().iter().chain(b.as_bytes()).copied().collect();
    assert_eq!(expected_etag(&[a, b], false), format!("{}-2", Md5::of(&both)));
    // A multipart upload of one part is still a multipart object.
    assert_eq!(expected_etag(&[a], false), format!("{}-1", Md5::of(a.as_bytes())));
    assert_eq!(bare_etag(" W/\"ABCDEF\" "), "abcdef");
}

#[test]
fn a_copy_is_verified_only_with_the_size_the_etag_and_the_checksum_that_were_sent() {
    let etag = expected_etag(&[Md5::of(b"x"), Md5::of(b"y")], false);
    let quoted = format!("\"{etag}\"");
    let plain = sent(10, &etag, None);
    assert_eq!(judge(&plain, &stat(10, &quoted, None)), Verdict::Verified);
    assert_eq!(judge(&plain, &stat(10, &quoted, Some(5))), Verdict::Verified, "unasked checksum");
    assert_eq!(judge(&plain, &stat(11, &quoted, None)), Verdict::Wrong(Mismatch::Size));
    let other = format!("\"{}\"", expected_etag(&[Md5::of(b"x"), Md5::of(b"z")], false));
    assert_eq!(judge(&plain, &stat(10, &other, None)), Verdict::Wrong(Mismatch::Etag));
    let single = format!("\"{}\"", Md5::of(b"other bytes"));
    assert_eq!(judge(&plain, &stat(10, &single, None)), Verdict::Wrong(Mismatch::Etag));
    let opaque_kinds =
        ["\"a1b2c3\"", "\"9b2cf535f27731c974343645a3985328-0\"", "\"sse-kms-opaque-tag\"", ""];
    for opaque in opaque_kinds {
        let verdict = judge(&plain, &stat(10, opaque, None));
        assert_eq!(verdict, Verdict::Unverified(Doubt::OtherKindOfEtag), "{opaque}");
    }
    let checked = sent(10, &etag, Some(77));
    assert_eq!(judge(&checked, &stat(10, &quoted, Some(77))), Verdict::Verified);
    assert_eq!(judge(&checked, &stat(10, &quoted, Some(78))), Verdict::Wrong(Mismatch::Checksum));
    let sealed = judge(&checked, &stat(10, &other, Some(77)));
    assert_eq!(
        sealed,
        Verdict::Verified,
        "under a KMS key an ETag has the form of a sum and is none"
    );
    let missing = judge(&checked, &stat(10, &quoted, None));
    assert_eq!(missing, Verdict::Unverified(Doubt::ChecksumMissing));
}

#[test]
fn a_video_leaves_this_pc_only_when_every_condition_of_the_removal_holds() {
    let s3 = TargetTraits {
        reads_ranges: true,
        proves_copy: true,
        keeps_bytes: true,
        resumes: true,
        needs_sign_in: false,
        daily_count: false,
    };
    let modified = WallTime::from_unix_millis(1_794_500_000_000);
    let copy = CloudCopy {
        beside: std::collections::BTreeMap::new(),
        sent: std::collections::BTreeMap::new(),
        objects: Objects::default(),
        target: TargetId::new("b2").unwrap(),
        object: "clips/cs2/a.mp4".to_owned(),
        size: ByteSize::from_bytes(10),
        file_modified: modified,
        etag: "\"900150983cd24fb0d6963f7d28e17f72\"".to_owned(),
        crc64nvme: Some(9),
        uploaded: modified,
        verified: true,
        left: Vec::new(),
    };
    let file = FileStamp { size: copy.size, modified };
    let held = stat(10, "900150983CD24FB0D6963F7D28E17F72", Some(9));
    let remove = AfterUpload::Remove;
    assert_eq!(removal(s3, remove, &copy, file, &held), Ok(()));

    // A video platform re-encodes; a target without ranged reads cannot play the clip.
    for lacking in [
        TargetTraits { keeps_bytes: false, ..s3 },
        TargetTraits { proves_copy: false, ..s3 },
        TargetTraits { reads_ranges: false, ..s3 },
    ] {
        assert_eq!(removal(lacking, remove, &copy, file, &held), Err(Keep::TargetCannotProve));
    }
    assert_eq!(removal(s3, AfterUpload::Keep, &copy, file, &held), Err(Keep::OwnerKeeps));
    let unverified = CloudCopy { verified: false, ..copy.clone() };
    assert_eq!(removal(s3, remove, &unverified, file, &held), Err(Keep::NotVerified));
    let longer = FileStamp { size: ByteSize::from_bytes(11), modified };
    assert_eq!(removal(s3, remove, &copy, longer, &held), Err(Keep::FileChanged));
    let later =
        FileStamp { size: copy.size, modified: WallTime::from_unix_millis(1_794_500_000_001) };
    assert_eq!(removal(s3, remove, &copy, later, &held), Err(Keep::FileChanged));
    for changed in [
        stat(11, &copy.etag, Some(9)),
        stat(10, "\"d41d8cd98f00b204e9800998ecf8427e\"", Some(9)),
        stat(10, &copy.etag, Some(8)),
        stat(10, &copy.etag, None),
    ] {
        let kept = removal(s3, remove, &copy, file, &changed);
        assert_eq!(kept, Err(Keep::TargetChanged), "{changed:?}");
    }
    let unchecked = CloudCopy { crc64nvme: None, ..copy.clone() };
    assert_eq!(removal(s3, remove, &unchecked, file, &stat(10, &copy.etag, None)), Ok(()));
}

#[test]
fn crc64nvme_has_the_catalogue_check_value_however_the_bytes_are_cut() {
    // The catalogue of parametrised CRC algorithms, CRC-64/NVME: check value of "123456789".
    assert_eq!(Crc64Nvme::of(b"123456789"), 0xAE8B_1486_0A79_9888);
    assert_eq!(Crc64Nvme::of(b""), 0);
    let bytes: Vec<u8> = (0_u32..1000).map(|i| i.to_le_bytes()[0] ^ 0x5A).collect();
    let whole = Crc64Nvme::of(&bytes);
    // The eight-byte steps and the single-byte rest give what one byte at a time gives.
    let mut bytewise = Crc64Nvme::new();
    for byte in &bytes {
        bytewise.update(std::slice::from_ref(byte));
    }
    assert_eq!(bytewise.value(), whole);
    // Joined from two parts' own checksums (module doc, Joining), wherever the cut is.
    for cut in [0, 1, 7, 8, 9, 513, 1000] {
        let (head, tail) = bytes.split_at(cut);
        let tail_len = u64::try_from(tail.len()).unwrap();
        let joined = Crc64Nvme::joined(Crc64Nvme::of(head), Crc64Nvme::of(tail), tail_len);
        assert_eq!(joined, whole, "cut after {cut} bytes");
    }
    // And from many parts in order; a part without a checksum leaves the whole without one.
    let parts = |size: usize| {
        bytes
            .chunks(size)
            .map(|part| (Some(Crc64Nvme::of(part)), u64::try_from(part.len()).unwrap()))
            .collect::<Vec<_>>()
    };
    for size in [1, 3, 64, 999, 1000] {
        assert_eq!(crc64_of_parts(parts(size)), Some(whole), "parts of {size} bytes");
    }
    assert_eq!(crc64_of_parts([(Some(1), 1), (None, 1)]), None);
    assert_eq!(crc64_of_parts([]), None);
    // The header's form: base64 of the eight bytes, high first.
    let header = crc64_to_base64(0xAE8B_1486_0A79_9888);
    assert_eq!(header, "rosUhgp5mIg=");
    assert_eq!(crc64_from_base64(&header), Some(0xAE8B_1486_0A79_9888));
    assert_eq!(crc64_from_base64("rosUhgp5"), None, "six bytes are no CRC64");
    assert_eq!(crc64_from_base64("not base64"), None);
}
