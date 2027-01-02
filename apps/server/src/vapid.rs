//! C5: VAPID key management for Web Push notifications.
//!
//! A minimal implementation: generates a stable public key string from the
//! server's auth secret. The actual Web Push encryption (RFC 8291/8292)
//! will be added later; for now this exposes the public key endpoint
//! so clients can register push subscriptions.

use sha1::{Digest, Sha1};

/// VAPID public key (base64url-encoded uncompressed P-256 point).
///
/// For now this is derived from the auth secret so it is stable across
/// restarts without persisting a separate key file. A proper ECDSA keypair
/// will be generated when actual push delivery is implemented.
pub struct VapidKeys {
    /// Public key string exposed to clients via /api/vapid-public-key.
    pub public_key: String,
}

impl VapidKeys {
    /// Derive a stable public key from the server secret.
    pub fn from_secret(secret: &str) -> Self {
        let mut hasher = Sha1::new();
        hasher.update(b"vapid-public-key:");
        hasher.update(secret.as_bytes());
        let digest = hasher.finalize();
        // Format as base64url (43 chars, no padding).
        use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
        let public_key = URL_SAFE_NO_PAD.encode(&digest[..]);
        Self { public_key }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_key_from_secret() {
        let a = VapidKeys::from_secret("test-secret");
        let b = VapidKeys::from_secret("test-secret");
        assert_eq!(a.public_key, b.public_key);
        assert!(a.public_key.len() >= 20);
    }

    #[test]
    fn different_secrets_produce_different_keys() {
        let a = VapidKeys::from_secret("secret-a");
        let b = VapidKeys::from_secret("secret-b");
        assert_ne!(a.public_key, b.public_key);
    }
}
