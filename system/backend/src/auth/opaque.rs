//! Opaque tokens: random secrets behind a prefix that says what kind of token they are. Only
//! their SHA-256 is stored.

use sha2::{Digest, Sha256};

/// Random base62 characters after the prefix (~190 bits).
const SECRET_LEN: usize = 32;
const ALPHABET: &[u8; 62] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";

/// `prefix` followed by the random secret.
pub fn generate(prefix: &str) -> String {
    let len = prefix.len() + SECRET_LEN;
    let mut token = String::with_capacity(len);
    token.push_str(prefix);
    let mut bytes = [0u8; SECRET_LEN * 2];
    while token.len() < len {
        getrandom::fill(&mut bytes).expect("failed to read OS randomness");
        // Bytes past the last whole multiple of 62 are skipped, so every character is equally likely.
        let usable = bytes
            .iter()
            .filter(|&&byte| (byte as usize) < ALPHABET.len() * 4)
            .map(|&byte| ALPHABET[byte as usize % ALPHABET.len()] as char);
        token.extend(usable.take(len - token.len()));
    }
    token
}

/// What's stored instead of the token: its SHA-256, hex.
pub fn hash(token: &str) -> String {
    Sha256::digest(token.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_prefixed_base62_tokens() {
        let token = generate("bxt_");
        assert_eq!(token.len(), "bxt_".len() + SECRET_LEN);
        let secret = token.strip_prefix("bxt_").unwrap();
        assert!(secret.bytes().all(|byte| byte.is_ascii_alphanumeric()));
        assert_ne!(generate("bxt_"), token);
    }

    #[test]
    fn hashes_to_hex_sha256() {
        assert_eq!(
            hash("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
