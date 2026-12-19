//! A minimal reader of the X.509 fields the poll client's verifier needs (RFC 5280, 4.1), from
//! DER: what the issuer signed, the signature's algorithm and value, the issuer and subject names,
//! and the subject's public key. Not a general parser: no extension, no validity time and no name
//! is interpreted, because the verifier checks only who signed the certificate (module `verify`).
//! It reads version 1 certificates (Riot's root is one) as well as version 3. Any shape it does not
//! expect is `None`, never a panic.
#![warn(clippy::string_slice, clippy::indexing_slicing)]

const SEQUENCE: u8 = 0x30;
const INTEGER: u8 = 0x02;
const BIT_STRING: u8 = 0x03;
/// `[0] EXPLICIT Version`, present from version 2 on.
const VERSION: u8 = 0xA0;

/// The fields of one certificate, borrowed from its DER.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Cert<'a> {
    /// `tbsCertificate`, tag and length included: the bytes the issuer signed.
    pub(crate) signed: &'a [u8],
    /// The contents of `signatureAlgorithm` (an `AlgorithmIdentifier` without its own header),
    /// the form `rustls::pki_types::AlgorithmIdentifier` compares.
    pub(crate) signature_alg: &'a [u8],
    pub(crate) signature: &'a [u8],
    /// The `Name`s, tag and length included, compared byte for byte.
    pub(crate) issuer: &'a [u8],
    pub(crate) subject: &'a [u8],
    /// `subjectPublicKeyInfo`, tag and length included.
    pub(crate) spki: &'a [u8],
    /// The contents of the subject key's `AlgorithmIdentifier`.
    pub(crate) key_alg: &'a [u8],
    /// The `subjectPublicKey` bits: an `RSAPublicKey` for RSA, the point for ECDSA.
    pub(crate) key: &'a [u8],
}

impl<'a> Cert<'a> {
    pub(crate) fn read(der: &'a [u8]) -> Option<Self> {
        let mut outer = Reader(der);
        let (certificate, _) = outer.take(SEQUENCE)?;
        outer.end()?;
        let mut fields = Reader(certificate);
        let (tbs, signed) = fields.take(SEQUENCE)?;
        let (signature_alg, _) = fields.take(SEQUENCE)?;
        let signature = bits(fields.take(BIT_STRING)?.0)?;
        fields.end()?;

        let mut tbs = Reader(tbs);
        if tbs.peek() == Some(VERSION) {
            tbs.take(VERSION)?;
        }
        tbs.take(INTEGER)?;
        let (inner_alg, _) = tbs.take(SEQUENCE)?;
        // RFC 5280, 4.1.1.2: the signed copy of the algorithm must match the outer one.
        if inner_alg != signature_alg {
            return None;
        }
        let (_, issuer) = tbs.take(SEQUENCE)?;
        tbs.take(SEQUENCE)?;
        let (_, subject) = tbs.take(SEQUENCE)?;
        let (key_info, spki) = tbs.take(SEQUENCE)?;
        let mut key_info = Reader(key_info);
        let (key_alg, _) = key_info.take(SEQUENCE)?;
        let key = bits(key_info.take(BIT_STRING)?.0)?;
        key_info.end()?;
        Some(Self { signed, signature_alg, signature, issuer, subject, spki, key_alg, key })
    }
}

/// A BIT STRING's bits; only whole bytes (no unused bits) are a key or a signature.
fn bits(contents: &[u8]) -> Option<&[u8]> {
    match contents.split_first() {
        Some((0, bits)) => Some(bits),
        _ => None,
    }
}

/// The rest of a DER value, read one TLV at a time.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn peek(&self) -> Option<u8> {
        self.0.first().copied()
    }

    fn end(&self) -> Option<()> {
        self.0.is_empty().then_some(())
    }

    /// The next value, which must carry `tag`: its contents and its whole encoding.
    fn take(&mut self, tag: u8) -> Option<(&'a [u8], &'a [u8])> {
        let input = self.0;
        let (&found, rest) = input.split_first()?;
        if found != tag {
            return None;
        }
        let (&first, rest) = rest.split_first()?;
        let (len, rest) = if first < 0x80 {
            (usize::from(first), rest)
        } else {
            // Long form with 1 to 3 length bytes: certificates stay far below 16 MiB.
            let count = usize::from(first & 0x7f);
            if !(1..=3).contains(&count) {
                return None;
            }
            let (bytes, rest) = rest.split_at_checked(count)?;
            (bytes.iter().fold(0, |len, byte| (len << 8) | usize::from(*byte)), rest)
        };
        let (contents, after) = rest.split_at_checked(len)?;
        let whole = input.get(..input.len() - after.len())?;
        self.0 = after;
        Some((contents, whole))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A hand-made version 1 certificate: every field one byte long where DER allows it.
    const TINY: &[u8] = &[
        0x30, 0x21, // Certificate
        0x30, 0x17, // tbsCertificate
        0x02, 0x01, 0x07, // serial
        0x30, 0x02, 0x06, 0x00, // signature algorithm (an empty OID)
        0x30, 0x01, 0x41, // issuer
        0x30, 0x00, // validity
        0x30, 0x01, 0x42, // subject
        0x30, 0x06, 0x30, 0x00, 0x03, 0x02, 0x00, 0x99, // subjectPublicKeyInfo
        0x30, 0x02, 0x06, 0x00, // signatureAlgorithm
        0x03, 0x02, 0x00, 0x55, // signatureValue
    ];

    #[test]
    fn a_version_1_certificate_reads_its_fields() {
        let cert = Cert::read(TINY).expect("a valid shape");
        assert_eq!(cert.signed, &TINY[2..27]);
        assert_eq!(cert.signature_alg, [0x06, 0x00]);
        assert_eq!(cert.signature, [0x55]);
        assert_eq!(cert.issuer, [0x30, 0x01, 0x41]);
        assert_eq!(cert.subject, [0x30, 0x01, 0x42]);
        assert_eq!(cert.spki, &TINY[19..27]);
        assert_eq!(cert.key_alg, [0_u8; 0]);
        assert_eq!(cert.key, [0x99]);
    }

    #[test]
    fn truncated_padded_and_mismatched_certificates_are_refused() {
        for end in 0..TINY.len() {
            assert_eq!(Cert::read(&TINY[..end]), None, "cut at {end}");
        }
        let mut padded = TINY.to_vec();
        padded.push(0);
        assert_eq!(Cert::read(&padded), None, "bytes after the certificate");
        let mut other_alg = TINY.to_vec();
        other_alg[9] = 0x05;
        assert_eq!(Cert::read(&other_alg), None, "the inner algorithm differs");
        let mut unused_bits = TINY.to_vec();
        unused_bits[33] = 0x01;
        assert_eq!(Cert::read(&unused_bits), None, "a signature with unused bits");
        assert_eq!(Cert::read(&[0x30, 0x84, 0, 0, 0, 1, 0]), None, "a 4-byte length");
        assert_eq!(Cert::read(&[0x30, 0x80, 0, 0]), None, "an indefinite length");
    }
}
