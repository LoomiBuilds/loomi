//! The 2018 code signs with ring 0.12, which needs a C compiler to build.
//! This offers the same few functions on top of ed25519-dalek. Same Ed25519, same PKCS#8 key format.

pub mod error {
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub struct Unspecified;
}

pub mod rand {
    pub struct SystemRandom;
    impl SystemRandom {
        pub fn new() -> Self {
            SystemRandom
        }
    }
}

pub mod signature {
    use crate::{error::Unspecified, rand::SystemRandom};
    use ed25519_dalek::{Signer, SigningKey, Verifier, VerifyingKey};
    use untrusted::Input;

    const HEAD: [u8; 16] = [0x30, 0x53, 2, 1, 1, 0x30, 5, 6, 3, 0x2b, 0x65, 0x70, 4, 0x22, 4, 0x20];
    const MID: [u8; 5] = [0xa1, 0x23, 3, 0x21, 0];

    pub struct Ed25519;
    pub static ED25519: Ed25519 = Ed25519;

    pub struct Signature([u8; 64]);
    impl AsRef<[u8]> for Signature {
        fn as_ref(&self) -> &[u8] {
            &self.0
        }
    }

    pub struct Ed25519KeyPair {
        key: SigningKey,
        public: [u8; 32],
    }

    impl Ed25519KeyPair {
        pub fn generate_pkcs8(_: &SystemRandom) -> Result<[u8; 85], Unspecified> {
            let mut seed = [0u8; 32];
            getrandom::getrandom(&mut seed).map_err(|_| Unspecified)?;
            let public = SigningKey::from_bytes(&seed).verifying_key().to_bytes();
            let mut out = [0u8; 85];
            out[..16].copy_from_slice(&HEAD);
            out[16..48].copy_from_slice(&seed);
            out[48..53].copy_from_slice(&MID);
            out[53..].copy_from_slice(&public);
            Ok(out)
        }

        pub fn from_pkcs8(input: Input) -> Result<Self, Unspecified> {
            let b = input.as_slice_less_safe();
            if b.len() != 85 || b[..16] != HEAD || b[48..53] != MID {
                return Err(Unspecified);
            }
            let key = SigningKey::from_bytes(b[16..48].try_into().unwrap());
            let public = key.verifying_key().to_bytes();
            if public != b[53..] {
                return Err(Unspecified);
            }
            Ok(Ed25519KeyPair { key, public })
        }

        pub fn public_key_bytes(&self) -> &[u8] {
            &self.public
        }

        pub fn sign(&self, msg: &[u8]) -> Signature {
            Signature(self.key.sign(msg).to_bytes())
        }
    }

    pub fn verify(_: &Ed25519, public: Input, msg: Input, sig: Input) -> Result<(), Unspecified> {
        let public: [u8; 32] = public.as_slice_less_safe().try_into().map_err(|_| Unspecified)?;
        let sig: [u8; 64] = sig.as_slice_less_safe().try_into().map_err(|_| Unspecified)?;
        let key = VerifyingKey::from_bytes(&public).map_err(|_| Unspecified)?;
        key.verify(msg.as_slice_less_safe(), &ed25519_dalek::Signature::from_bytes(&sig)).map_err(|_| Unspecified)
    }
}
