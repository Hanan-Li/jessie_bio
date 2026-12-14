//! Signed links to run files (docs/design/reports.md §4).
//!
//! A report is shown in an iframe, and an iframe's `src` can't carry our
//! bearer token. So the UI asks for a link, which works without the token
//! for a few minutes: `?expires=<unix seconds>&sig=<hex>`, where `sig` is
//! an HMAC of the file id and the expiry under a key only the API knows.
//!
//! An HMAC ("hash-based message authentication code") is a keyed hash:
//! anyone can check a link's signature *if they have the key*, nobody can
//! make one without it, and changing the id or the expiry breaks it. So a
//! link can't be stretched to a later expiry or pointed at another file.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;
use uuid::Uuid;

/// How long a link works. Long enough to read a report and open it in a
/// new tab; the run page asks for a fresh one each time a report opens.
pub const LINK_LIFETIME: Duration = Duration::from_secs(10 * 60);

/// The key links are signed with. `Clone` is cheap enough: 32 bytes.
#[derive(Clone)]
pub struct LinkKey {
    key: Vec<u8>,
}

/// A link's query parameters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signature {
    pub expires: u64,
    pub sig: String,
}

impl LinkKey {
    /// A key from configuration, so links survive a restart and work
    /// across API replicas.
    pub fn from_secret(secret: &str) -> LinkKey {
        LinkKey {
            key: secret.as_bytes().to_vec(),
        }
    }

    /// A random key: links stop working when the API restarts, which only
    /// means the run page asks for a new one. The randomness comes from
    /// two v4 UUIDs (122 random bits each, from the operating system's
    /// secure generator), the same source as agent tokens.
    pub fn random() -> LinkKey {
        let mut key = Uuid::new_v4().as_bytes().to_vec();
        key.extend_from_slice(Uuid::new_v4().as_bytes());
        LinkKey { key }
    }

    /// Sign a link to `file` that works until `LINK_LIFETIME` from now.
    pub fn sign(&self, file: Uuid) -> Signature {
        let expires = now_secs() + LINK_LIFETIME.as_secs();
        Signature {
            expires,
            sig: self.signature(file, expires),
        }
    }

    /// Whether `signature` is this key's, for `file`, and not expired.
    pub fn verify(&self, file: Uuid, signature: &Signature) -> bool {
        if signature.expires < now_secs() {
            return false;
        }
        let Some(sig) = decode_hex(&signature.sig) else {
            return false;
        };
        // `verify_slice` compares in constant time: how long it takes says
        // nothing about how many bytes of a guess were right.
        self.mac(file, signature.expires).verify_slice(&sig).is_ok()
    }

    fn signature(&self, file: Uuid, expires: u64) -> String {
        let bytes = self.mac(file, expires).finalize().into_bytes();
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    fn mac(&self, file: Uuid, expires: u64) -> Hmac<Sha256> {
        let mut mac =
            Hmac::<Sha256>::new_from_slice(&self.key).expect("HMAC takes a key of any length");
        mac.update(format!("run-file:{file}:{expires}").as_bytes());
        mac
    }
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("the clock is after 1970")
        .as_secs()
}

fn decode_hex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) || !text.is_ascii() {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_signed_link_verifies_for_its_file_only() {
        let key = LinkKey::random();
        let file = Uuid::new_v4();
        let signature = key.sign(file);

        assert!(key.verify(file, &signature));
        assert!(!key.verify(Uuid::new_v4(), &signature));
        // Another key's signature.
        assert!(!LinkKey::random().verify(file, &signature));
    }

    #[test]
    fn a_link_cannot_be_extended_or_forged() {
        let key = LinkKey::from_secret("a secret for tests");
        let file = Uuid::new_v4();
        let signature = key.sign(file);

        let stretched = Signature {
            expires: signature.expires + 3600,
            ..signature.clone()
        };
        assert!(!key.verify(file, &stretched));
        for sig in ["", "zz", "00", &"0".repeat(64)] {
            let forged = Signature {
                expires: signature.expires,
                sig: sig.to_string(),
            };
            assert!(!key.verify(file, &forged), "{sig}");
        }
    }

    #[test]
    fn an_expired_link_is_refused() {
        let key = LinkKey::random();
        let file = Uuid::new_v4();
        let expires = now_secs() - 1;
        let signature = Signature {
            expires,
            sig: key.signature(file, expires),
        };
        assert!(!key.verify(file, &signature));
    }
}
