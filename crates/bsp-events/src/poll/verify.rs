//! The poll client's certificate check: the server must show a certificate signed by the
//! root its API's publisher pins for it, and must sign the handshake with that certificate's key.
//! Nothing else is trusted: no system store, no other root, no "accept any certificate" switch.
//!
//! - **The root** is the game's ([`PinnedRoot::from_pem`] reads `PollDef::root_pem` of its
//!   integration crate). League of Legends' is Riot's [docs, `docs/games.md`, League of Legends]:
//!   the game client serves the API over HTTPS with "a self-signed certificate"; clients may
//!   ignore the errors or "use the root certificate to validate the game client's SSL
//!   certificate". Riot names neither the server certificate's names nor its algorithms. The
//!   crate `game-league` ships the certificate of the file Riot links and pins its SHA-256: a
//!   version 1 certificate, `LoL Game Engineering Certificate Authority`, RSA 2048, signed with
//!   SHA-1, valid 2013 to 2043 (`openssl x509 -text`).
//! - **Checked:** the leaf's issuer is the root's subject, byte for byte, and the leaf's
//!   signature verifies with the root's key (RSA PKCS#1 v1.5 with SHA-1, SHA-256, SHA-384 or
//!   SHA-512; ECDSA P-256 or P-384, which only the tests' root uses). The handshake's signature
//!   verifies with the leaf's key, through the ring algorithms rustls ships: TLS 1.3 by rustls's
//!   own raw-key check, TLS 1.2 by the same loop as rustls's, which needs a version 3 leaf.
//!   Only a key the game's root certified can sign it, so only the game answers.
//! - **Not checked, and why.** The name: the client dials `127.0.0.1`, a fixed constant (module
//!   `crate::loopback`), so the name check adds nothing, and Riot's own tool League Director adds
//!   the root and ignores `HostNameMismatch` for this server \[docs\]. The validity period: League
//!   Director ignores `CertificateExpired` and `CertificateNotYetValid` too, and what identifies
//!   the server is the root's key, not the dates. Extensions, intermediates and revocation: the
//!   leaf must be signed by the root itself, and the client reaches only loopback. SHA-1 stays
//!   accepted for the leaf's signature because the root is a SHA-1 certificate and which algorithm
//!   signs the leaf is \[untested\]; it proves only that the game's own certificate came from
//!   Riot's root.
//! - **Version 1 leaves** read as well (module `cert`), unlike webpki's end-entity parser, which
//!   takes version 3 only; the leaf's version is \[untested\] too.
#![warn(clippy::indexing_slicing)]

use std::sync::Arc;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::WebPkiSupportedAlgorithms;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{
    AlgorithmIdentifier, CertificateDer, InvalidSignature, ServerName,
    SignatureVerificationAlgorithm, SubjectPublicKeyInfoDer, UnixTime, alg_id,
};
use rustls::{CertificateError, DigitallySignedStruct, Error, PeerMisbehaved, SignatureScheme};

use crate::poll::cert::Cert;

/// `sha1WithRSAEncryption` (1.2.840.113549.1.1.5) with NULL parameters, the contents of its
/// `AlgorithmIdentifier`; rustls ships no SHA-1 algorithm.
const RSA_PKCS1_SHA1: AlgorithmIdentifier = AlgorithmIdentifier::from_slice(&[
    0x06, 0x09, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x05, 0x05, 0x00,
]);

/// The one root a poll client trusts (module doc).
#[derive(Debug)]
pub(crate) struct PinnedRoot {
    /// The root's DER; its fields are read from it on each check.
    der: Vec<u8>,
    algorithms: WebPkiSupportedAlgorithms,
}

impl PinnedRoot {
    /// A game's root from its PEM (module doc, The root).
    pub(crate) fn from_pem(pem: impl AsRef<[u8]>) -> Result<Self, Error> {
        let der = CertificateDer::from_pem_slice(pem.as_ref())
            .map_err(|_| Error::InvalidCertificate(CertificateError::BadEncoding))?;
        Self::from_der(der.as_ref())
    }

    /// A root from its DER; tests pin one made at test time.
    pub(crate) fn from_der(der: &[u8]) -> Result<Self, Error> {
        Cert::read(der).ok_or(Error::InvalidCertificate(CertificateError::BadEncoding))?;
        let algorithms = rustls::crypto::ring::default_provider().signature_verification_algorithms;
        Ok(Self { der: der.to_vec(), algorithms })
    }

    pub(crate) fn into_verifier(self) -> Arc<dyn ServerCertVerifier> {
        Arc::new(self)
    }

    fn root(&self) -> Result<Cert<'_>, Error> {
        Cert::read(&self.der).ok_or(Error::InvalidCertificate(CertificateError::BadEncoding))
    }

    /// Whether `cert` carries a signature of the root's key (module doc, Checked).
    fn signed_by_root(&self, cert: &Cert<'_>) -> Result<bool, Error> {
        let root = self.root()?;
        if cert.issuer != root.subject {
            return Ok(false);
        }
        let sha1: &dyn SignatureVerificationAlgorithm = &RsaPkcs1Sha1;
        let mut algorithms = self.algorithms.all.iter().copied().chain([sha1]);
        Ok(algorithms.any(|alg| {
            alg.signature_alg_id().as_ref() == cert.signature_alg
                && alg.public_key_alg_id().as_ref() == root.key_alg
                && alg.verify_signature(root.key, cert.signed, cert.signature).is_ok()
        }))
    }

    /// Verifies a TLS 1.2 handshake signature with the leaf's key, trying each algorithm of the
    /// scheme as rustls's `verify_tls12_signature` does; that function reads version 3 leaves
    /// only (module doc).
    fn tls12(
        &self,
        message: &[u8],
        leaf: &Cert<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<(), Error> {
        let unadvertised =
            Error::PeerMisbehaved(PeerMisbehaved::SignedHandshakeWithUnadvertisedSigScheme);
        let (_, algorithms) = self
            .algorithms
            .mapping
            .iter()
            .find(|(scheme, _)| *scheme == dss.scheme)
            .ok_or(unadvertised)?;
        let valid = algorithms.iter().any(|alg| {
            alg.public_key_alg_id().as_ref() == leaf.key_alg
                && alg.verify_signature(leaf.key, message, dss.signature()).is_ok()
        });
        valid.then_some(()).ok_or(Error::InvalidCertificate(CertificateError::BadSignature))
    }
}

fn leaf<'a>(der: &'a CertificateDer<'_>) -> Result<Cert<'a>, Error> {
    Cert::read(der.as_ref()).ok_or(Error::InvalidCertificate(CertificateError::BadEncoding))
}

impl ServerCertVerifier for PinnedRoot {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        if self.signed_by_root(&leaf(end_entity)?)? {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(Error::InvalidCertificate(CertificateError::UnknownIssuer))
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        self.tls12(message, &leaf(cert)?, dss).map(|()| HandshakeSignatureValid::assertion())
    }

    /// rustls's own check against the leaf's key, which also refuses the schemes TLS 1.3 forbids.
    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        let spki = SubjectPublicKeyInfoDer::from(leaf(cert)?.spki);
        rustls::crypto::verify_tls13_signature_with_raw_key(message, &spki, dss, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}

/// RSA PKCS#1 v1.5 with SHA-1, for certificate signatures only (module doc, Not checked); the
/// handshake never offers it.
#[derive(Debug)]
struct RsaPkcs1Sha1;

impl SignatureVerificationAlgorithm for RsaPkcs1Sha1 {
    fn verify_signature(
        &self,
        public_key: &[u8],
        message: &[u8],
        signature: &[u8],
    ) -> Result<(), InvalidSignature> {
        let alg = &ring::signature::RSA_PKCS1_2048_8192_SHA1_FOR_LEGACY_USE_ONLY;
        let key = ring::signature::UnparsedPublicKey::new(alg, public_key);
        key.verify(message, signature).map_err(|_| InvalidSignature)
    }

    fn public_key_alg_id(&self) -> AlgorithmIdentifier {
        alg_id::RSA_ENCRYPTION
    }

    fn signature_alg_id(&self) -> AlgorithmIdentifier {
        RSA_PKCS1_SHA1
    }
}

#[cfg(test)]
mod tests {
    use bsp_model::game::GameId;

    use super::*;

    /// Every shipped game's root reads and verifies its own signature, and League's, Riot's
    /// SHA-1 certificate, through the SHA-1 path (module doc, The root); `game-league` pins its
    /// SHA-256.
    #[test]
    fn every_shipped_root_reads_and_its_self_signature_verifies() {
        let polls =
            bsp_games::games().into_iter().filter_map(|game| game.poll.as_ref().map(|p| (game, p)));
        for (game, poll) in polls {
            let root = PinnedRoot::from_pem(poll.root_pem).expect(game.id);
            let cert = root.root().unwrap();
            assert_eq!(cert.issuer, cert.subject, "{}: self-signed", game.id);
            assert!(root.signed_by_root(&cert).unwrap(), "{}: its own signature", game.id);
            let mut forged = root.der.clone();
            let last = forged.len() - 1;
            forged[last] ^= 1;
            let forged = Cert::read(&forged).unwrap();
            assert!(!root.signed_by_root(&forged).unwrap(), "{}: one flipped bit", game.id);
        }
        let league = bsp_games::by_id(&GameId::new("league-of-legends")).unwrap();
        let riot = PinnedRoot::from_pem(league.poll.as_ref().unwrap().root_pem).unwrap();
        let cert = riot.root().unwrap();
        assert_eq!(cert.signature_alg, RSA_PKCS1_SHA1.as_ref(), "a SHA-1 RSA certificate");
        assert_eq!(cert.key_alg, alg_id::RSA_ENCRYPTION.as_ref());
        assert!(PinnedRoot::from_pem("no certificate").is_err());
    }
}
