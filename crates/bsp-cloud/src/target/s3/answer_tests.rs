use bsp_i18n::text;

use super::*;
use crate::target::ErrorClass;

#[test]
fn every_failure_is_sorted_by_its_code_first_and_its_status_second() {
    for (status, code, problem, class) in [
        (503, Some("SlowDown"), Problem::Busy, ErrorClass::Later),
        (500, Some("InternalError"), Problem::Busy, ErrorClass::Later),
        (400, Some("RequestTimeout"), Problem::Busy, ErrorClass::Later),
        (403, Some("RequestTimeTooSkewed"), Problem::Busy, ErrorClass::Later),
        (429, None, Problem::Busy, ErrorClass::Later),
        (502, None, Problem::Busy, ErrorClass::Later),
        (400, Some("BadDigest"), Problem::Damaged, ErrorClass::Later),
        (400, Some("XAmzContentChecksumMismatch"), Problem::Damaged, ErrorClass::Later),
        (403, Some("InvalidAccessKeyId"), Problem::KeysRefused, ErrorClass::Refused),
        (403, Some("SignatureDoesNotMatch"), Problem::KeysRefused, ErrorClass::Refused),
        (403, Some("AccessDenied"), Problem::KeysRefused, ErrorClass::Refused),
        (401, None, Problem::KeysRefused, ErrorClass::Refused),
        (404, Some("NoSuchBucket"), Problem::NoBucket, ErrorClass::Refused),
        (301, Some("PermanentRedirect"), Problem::NoBucket, ErrorClass::Refused),
        (307, None, Problem::NoBucket, ErrorClass::Refused),
        (400, Some("AuthorizationHeaderMalformed"), Problem::NoBucket, ErrorClass::Refused),
        (404, Some("NoSuchKey"), Problem::Missing, ErrorClass::Clip),
        (404, Some("NoSuchUpload"), Problem::Missing, ErrorClass::Clip),
        (404, None, Problem::Missing, ErrorClass::Clip),
        (412, Some("PreconditionFailed"), Problem::Replaced, ErrorClass::Clip),
        (412, None, Problem::Replaced, ErrorClass::Clip),
        (416, Some("InvalidRange"), Problem::PastEnd, ErrorClass::Clip),
        (400, Some("EntityTooLarge"), Problem::Rejected, ErrorClass::Clip),
        (400, Some("InvalidPart"), Problem::Rejected, ErrorClass::Clip),
        (400, None, Problem::Rejected, ErrorClass::Clip),
        (501, Some("NotImplemented"), Problem::Unsupported, ErrorClass::Unsupported),
        (405, None, Problem::Unsupported, ErrorClass::Unsupported),
        // A service's own code falls to the status.
        (503, Some("SomethingOfItsOwn"), Problem::Busy, ErrorClass::Later),
    ] {
        let found = problem_of(status, code);
        assert_eq!((found, found.class()), (problem, class), "{status} {code:?}");
    }
}

/// Regression: a storage answered a clip's reads with 403 `AccessDenied` and the
/// text could not tell a cap from a wrong key: the service's message is in the text now, and
/// nothing of the fields beside it.
#[test]
fn an_error_text_has_our_words_the_status_the_code_and_what_the_storage_says() {
    let body = "<?xml version=\"1.0\"?><Error><Code>SignatureDoesNotMatch</Code>\
        <Message>The signature we calculated does not match</Message>\
        <AWSAccessKeyId>AKIDEXAMPLE</AWSAccessKeyId>\
        <StringToSign>AWS4-HMAC-SHA256 abc</StringToSign></Error>";
    let error = error_in(text!("call.part"), 403, body).unwrap();
    assert_eq!(error.problem, Problem::KeysRefused);
    let text = "Sending a part: the target refuses the keys or they lack the right \
        (HTTP 403, SignatureDoesNotMatch). The storage says: The signature we calculated does \
        not match";
    assert_eq!(error.what.source(), text);
    assert!(!error.what.source().contains("AKIDEXAMPLE") && !error.what.source().contains("HMAC"));
    // A cap reads as a cap.
    let capped = "<Error><Code>AccessDenied</Code>\
        <Message>Cannot download file, download bandwidth or transaction (Class B) cap \
        exceeded.</Message></Error>";
    let error = error_in(text!("call.read"), 403, capped).unwrap();
    assert_eq!(error.problem, Problem::KeysRefused);
    let text = "Reading the object: the target refuses the keys or they lack the right (HTTP 403, \
        AccessDenied). The storage says: Cannot download file, download bandwidth or \
        transaction (Class B) cap exceeded.";
    assert_eq!(error.what.source(), text);
    // A message is plain text of a bounded length, and a word that may be a key id is left out.
    let odd = "Key <b>'0051a2b3c4d5e6f0000000001'</b>\r\n is not\tvalid &amp; \u{1b}[31mred";
    assert_eq!(said(odd).as_deref(), Some("Key (left out) is not valid amp; 31mred"));
    assert_eq!(said(&"word ".repeat(100)).map(|said| said.len()), Some(160));
    assert_eq!(said(" <> \n"), None);
    // A code is reduced to letters and digits, so a service cannot write into the text.
    let code = Some("Bad <b>Code</b>\n; drop");
    let odd = describe(text!("call.read"), Problem::Rejected, 400, (code, None));
    assert_eq!(
        odd.source(),
        "Reading the object: the target does not take the request (HTTP 400, BadbCodebdrop)"
    );
    let plain = describe(text!("call.read"), Problem::Busy, 503, (None, None));
    assert_eq!(
        plain.source(),
        "Reading the object: the target is busy or failed inside (HTTP 503)"
    );
    assert_eq!(
        error_in(text!("call.read"), 500, "<html>Bad gateway</html>"),
        None,
        "no error document"
    );
    // CompleteMultipartUpload may answer 200 with an error in the body.
    let late =
        error_in(text!("call.finish"), 200, "<Error><Code>InternalError</Code></Error>").unwrap();
    assert_eq!(late.problem, Problem::Busy);
}

#[test]
fn fields_are_read_by_tag_with_their_entities_resolved() {
    let xml = "<R><Key>a &amp; b/&lt;c&gt;.mp4</Key><ETag>&quot;abc&quot;</ETag>\
        <ETag>&#34;d&#x22;</ETag></R>";
    assert_eq!(field(xml, "Key").as_deref(), Some("a & b/<c>.mp4"));
    assert_eq!(field(xml, "ETag").as_deref(), Some("\"abc\""));
    assert_eq!(elements(xml, "ETag").map(unescape).collect::<Vec<_>>(), ["\"abc\"", "\"d\""]);
    assert_eq!(field(xml, "Missing"), None);
    assert_eq!(field("<Key>never closed", "Key"), None);
    assert_eq!(unescape("a &unknown; b & c &#xZZ; &apos;"), "a &unknown; b & c &#xZZ; '");
    assert_eq!(unescape("&#1114112;"), "&#1114112;", "past the last character");
}

#[test]
fn the_list_of_parts_at_the_finish_names_each_etag_and_checksum() {
    let piece = |number: u32, etag: &str, crc64nvme| PieceDone {
        number,
        len: 5,
        md5: Some(crate::verify::Md5::of(b"x")),
        etag: etag.to_owned(),
        crc64nvme,
    };
    let pieces = [piece(1, "\"a&b\"", Some(0xAE8B_1486_0A79_9888)), piece(2, "c", None)];
    let with = "<CompleteMultipartUpload>\
        <Part><PartNumber>1</PartNumber><ETag>&quot;a&amp;b&quot;</ETag>\
        <ChecksumCRC64NVME>rosUhgp5mIg=</ChecksumCRC64NVME></Part>\
        <Part><PartNumber>2</PartNumber><ETag>c</ETag></Part></CompleteMultipartUpload>";
    assert_eq!(complete_body(&pieces, true), with);
    let without = with.replace("<ChecksumCRC64NVME>rosUhgp5mIg=</ChecksumCRC64NVME>", "");
    assert_eq!(complete_body(&pieces, false), without);
}

#[test]
fn a_list_of_parts_is_read_whole_or_not_at_all() {
    let part = |number: &str, size: &str| {
        format!(
            "<Part><PartNumber>{number}</PartNumber><LastModified>x</LastModified>\
             <ETag>&quot;p{number}&quot;</ETag><Size>{size}</Size></Part>"
        )
    };
    let page = |truncated: &str, rest: &str| {
        format!(
            "<ListPartsResult xmlns=\"x\"><Key>k</Key><MaxParts>1000</MaxParts>\
             <IsTruncated>{truncated}</IsTruncated>{rest}</ListPartsResult>"
        )
    };
    let last = held_page(&page("false", &(part("1", "1000") + &part("2", "500")))).unwrap();
    let held: Vec<(u32, u64, &str)> =
        last.held.iter().map(|piece| (piece.number, piece.len, piece.etag.as_str())).collect();
    assert_eq!(held, [(1, 1000, "\"p1\""), (2, 500, "\"p2\"")]);
    assert_eq!(last.next, None);
    let marker = "<NextPartNumberMarker>1000</NextPartNumberMarker>";
    let more = held_page(&page("true", &(part("1000", "5") + marker))).unwrap();
    assert_eq!((more.held.len(), more.next), (1, Some(1000)));
    assert!(held_page(&page("false", "")).unwrap().held.is_empty(), "an upload without parts");

    assert!(held_page(&page("false", &part("one", "1000"))).is_none(), "a part without a number");
    assert!(held_page(&page("false", &part("1", ""))).is_none(), "a part without a size");
    assert!(held_page(&page("true", &part("1", "5"))).is_none(), "truncated without a marker");
    assert!(held_page("<ListBucketResult></ListBucketResult>").is_none(), "another answer");
}

#[test]
fn a_list_of_unfinished_uploads_is_read_page_by_page() {
    let last = "<ListMultipartUploadsResult xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\">\
        <Bucket>b</Bucket><IsTruncated>false</IsTruncated>\
        <Upload><Key>clips/cs2/a &amp; b.mp4</Key><UploadId>id-1</UploadId>\
        <Initiated>2026-12-30T04:35:08.000Z</Initiated></Upload>\
        <Upload><Key>clips/cs2/c.mp4</Key><UploadId>id-2</UploadId>\
        <Initiated>2028-02-29T23:59:59Z</Initiated></Upload>\
        <Upload><Key>clips/cs2/d.mp4</Key><UploadId>id-3</UploadId>\
        <Initiated>30 December 2026</Initiated></Upload>\
        <Upload><Key>no id</Key></Upload>\
        </ListMultipartUploadsResult>";
    let page = unfinished_page(last).unwrap();
    let found: Vec<_> = page
        .uploads
        .iter()
        .map(|Unfinished { session, since }| {
            let since = since.map(|since| since.as_unix_millis() / 1000);
            (session.object.as_str(), session.upload_id.as_deref(), since)
        })
        .collect();
    let expected = [
        ("clips/cs2/a & b.mp4", Some("id-1"), Some(1_798_605_308)),
        ("clips/cs2/c.mp4", Some("id-2"), Some(1_835_481_599)),
        ("clips/cs2/d.mp4", Some("id-3"), None),
    ];
    assert_eq!(found, expected);
    assert_eq!(page.next, None);

    let more = "<ListMultipartUploadsResult><IsTruncated>true</IsTruncated>\
        <NextKeyMarker>clips/cs2/c.mp4</NextKeyMarker>\
        <NextUploadIdMarker>id-2</NextUploadIdMarker></ListMultipartUploadsResult>";
    let page = unfinished_page(more).unwrap();
    assert_eq!(page.uploads, [], "a page may hold markers only");
    assert_eq!(page.next, Some(("clips/cs2/c.mp4".to_owned(), "id-2".to_owned())));

    assert!(unfinished_page("<ListBucketResult></ListBucketResult>").is_none(), "another answer");
    let no_marker = "<ListMultipartUploadsResult><IsTruncated>true</IsTruncated>\
        </ListMultipartUploadsResult>";
    assert!(unfinished_page(no_marker).is_none(), "truncated without a marker would loop");
}

#[test]
fn a_list_of_versions_gives_every_version_and_marker_with_its_id() {
    let xml = "<ListVersionsResult xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\">\
        <DeleteMarker><IsLatest>true</IsLatest><Key>a &amp; b.mp4</Key>\
        <VersionId>4_z61_f40_d2022_m23_c004_v04_t0050</VersionId></DeleteMarker>\
        <IsTruncated>true</IsTruncated><NextKeyMarker>a &amp; b.mp4</NextKeyMarker>\
        <NextVersionIdMarker>v1</NextVersionIdMarker>\
        <Version><ETag>\"85f3\"</ETag><Key>a &amp; b.mp4</Key><Size>7</Size>\
        <VersionId> v1 </VersionId></Version></ListVersionsResult>";
    let page = versions_page(xml).unwrap();
    let name = "a & b.mp4".to_owned();
    let marker = "4_z61_f40_d2022_m23_c004_v04_t0050".to_owned();
    let of = |id: &str, etag: Option<&str>| Version {
        key: name.clone(),
        id: id.to_owned(),
        etag: etag.map(str::to_owned),
    };
    assert_eq!(page.versions, [of("v1", Some("\"85f3\"")), of(&marker, None)]);
    assert_eq!(page.next, Some((name, "v1".to_owned())));

    let last = versions_page(
        "<ListVersionsResult><IsTruncated>false</IsTruncated>\
        </ListVersionsResult>",
    );
    assert!(last.is_some_and(|page| page.versions.is_empty() && page.next.is_none()));
    // A list of objects, which a service without versions may answer, is not one.
    assert!(
        versions_page("<ListBucketResult><Contents><Key>a</Key></Contents></ListBucketResult>")
            .is_none()
    );
    // A version without its id would stay after a delete.
    let no_id = "<ListVersionsResult><Version><Key>a</Key></Version></ListVersionsResult>";
    assert!(versions_page(no_id).is_none());
}
