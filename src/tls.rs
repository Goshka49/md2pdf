//! Cryptography of the downloads: the `ring` library, given to rustls piece by
//! piece.
//!
//! The ready-made choices of rustls are not used: the one with AWS-LC is a large C
//! library, hard to build for all the systems of the releases, and the one with
//! `ring` is deprecated, for the only reason that it has no post-quantum
//! algorithm. Those protect a secret for the years to come: an image of a public
//! page is not one.

use std::sync::Arc;

use rustls::crypto::{ring as suites, CryptoProvider, GetRandomFailed, KeyProvider, SecureRandom};
use rustls::crypto::{SupportedKxGroup, WebPkiSupportedAlgorithms};
use rustls::pki_types::{PrivateKeyDer, SignatureVerificationAlgorithm};
use rustls::sign::SigningKey;
use rustls::SignatureScheme as Scheme;
use webpki::ring as algorithms;

pub fn provider() -> Arc<CryptoProvider> {
    let groups: &[&'static dyn SupportedKxGroup] = suites::DEFAULT_KX_GROUPS;
    Arc::new(CryptoProvider {
        cipher_suites: suites::DEFAULT_CIPHER_SUITES.to_vec(),
        kx_groups: groups.to_vec(),
        signature_verification_algorithms: SIGNATURES,
        secure_random: &Random,
        key_provider: &NoKey,
    })
}

type Algorithms = &'static [&'static dyn SignatureVerificationAlgorithm];

/// Signatures accepted in the certificates (`all`) and in the connections
/// (`mapping`, in the order of preference): the list of rustls for `ring`.
const SIGNATURES: WebPkiSupportedAlgorithms = WebPkiSupportedAlgorithms {
    all: &[
        algorithms::ECDSA_P256_SHA256,
        algorithms::ECDSA_P256_SHA384,
        algorithms::ECDSA_P384_SHA256,
        algorithms::ECDSA_P384_SHA384,
        algorithms::ED25519,
        algorithms::RSA_PSS_2048_8192_SHA256_LEGACY_KEY,
        algorithms::RSA_PSS_2048_8192_SHA384_LEGACY_KEY,
        algorithms::RSA_PSS_2048_8192_SHA512_LEGACY_KEY,
        algorithms::RSA_PKCS1_2048_8192_SHA256,
        algorithms::RSA_PKCS1_2048_8192_SHA384,
        algorithms::RSA_PKCS1_2048_8192_SHA512,
        algorithms::RSA_PKCS1_2048_8192_SHA256_ABSENT_PARAMS,
        algorithms::RSA_PKCS1_2048_8192_SHA384_ABSENT_PARAMS,
        algorithms::RSA_PKCS1_2048_8192_SHA512_ABSENT_PARAMS,
    ],
    mapping: &[
        (Scheme::ECDSA_NISTP384_SHA384, ECDSA_SHA384),
        (Scheme::ECDSA_NISTP256_SHA256, ECDSA_SHA256),
        (Scheme::ED25519, &[algorithms::ED25519]),
        (
            Scheme::RSA_PSS_SHA512,
            &[algorithms::RSA_PSS_2048_8192_SHA512_LEGACY_KEY],
        ),
        (
            Scheme::RSA_PSS_SHA384,
            &[algorithms::RSA_PSS_2048_8192_SHA384_LEGACY_KEY],
        ),
        (
            Scheme::RSA_PSS_SHA256,
            &[algorithms::RSA_PSS_2048_8192_SHA256_LEGACY_KEY],
        ),
        (
            Scheme::RSA_PKCS1_SHA512,
            &[algorithms::RSA_PKCS1_2048_8192_SHA512],
        ),
        (
            Scheme::RSA_PKCS1_SHA384,
            &[algorithms::RSA_PKCS1_2048_8192_SHA384],
        ),
        (
            Scheme::RSA_PKCS1_SHA256,
            &[algorithms::RSA_PKCS1_2048_8192_SHA256],
        ),
    ],
};

/// TLS 1.2 does not fix the curve: the others are tried after the first one, the
/// only one for TLS 1.3.
const ECDSA_SHA384: Algorithms = &[algorithms::ECDSA_P384_SHA384, algorithms::ECDSA_P256_SHA384];
const ECDSA_SHA256: Algorithms = &[algorithms::ECDSA_P256_SHA256, algorithms::ECDSA_P384_SHA256];

/// Random numbers of the system.
#[derive(Debug)]
struct Random;

impl SecureRandom for Random {
    fn fill(&self, buffer: &mut [u8]) -> Result<(), GetRandomFailed> {
        use ring::rand::{SecureRandom, SystemRandom};
        SystemRandom::new()
            .fill(buffer)
            .map_err(|_| GetRandomFailed)
    }
}

/// The program never identifies itself: it has no key.
#[derive(Debug)]
struct NoKey;

impl KeyProvider for NoKey {
    fn load_private_key(
        &self,
        _: PrivateKeyDer<'static>,
    ) -> Result<Arc<dyn SigningKey>, rustls::Error> {
        Err(rustls::Error::General("no key is accepted".to_string()))
    }
}
