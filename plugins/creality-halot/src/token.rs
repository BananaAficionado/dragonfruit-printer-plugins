//! Halot authentication token, derived from the network password set on the printer.
//!
//! Derivation as documented by ResinDeck (`docs/PROTOCOL.md`, MIT): PKCS#7-pad the
//! password to one 8-byte block, encrypt it with single DES under the ASCII key
//! `a85e9d68` (CBC with a zero IV, so for one block this is plain DES), Base64 the
//! 8 ciphertext bytes. Some clients append a fixed second block when the password
//! is longer than 4 characters; printers differ on which form they accept.

use base64::Engine;
use des::cipher::{BlockCipherEncrypt, KeyInit};

const DES_KEY: &[u8; 8] = b"a85e9d68";
const LONG_SUFFIX: [u8; 8] = [0xAC, 0x47, 0xB0, 0x02, 0x88, 0x15, 0x6E, 0x5C];
pub const PASSWORD_MAX: usize = 8;

/// Which token form to send.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenForm {
    /// 16 bytes when the password is longer than 4 characters (HalotMageProSharp).
    Long,
    /// Always 8 bytes (seen from HALOT BOX 4.7).
    Short,
}

pub fn token(password: &str, form: TokenForm) -> Result<String, String> {
    if password.is_empty() || password.len() > PASSWORD_MAX || !password.is_ascii() {
        return Err("The Halot network password must be 1 to 8 ASCII characters.".to_string());
    }
    let bytes = password.as_bytes();
    let pad = (8 - bytes.len() % 8) as u8;
    let mut block = [pad; 8];
    block[..bytes.len()].copy_from_slice(bytes);

    let cipher = des::Des::new(DES_KEY.into());
    let mut out = des::cipher::Array::from(block);
    cipher.encrypt_block(&mut out);

    let mut token = out.to_vec();
    if form == TokenForm::Long && bytes.len() > 4 {
        token.extend_from_slice(&LONG_SUFFIX);
    }
    Ok(base64::engine::general_purpose::STANDARD.encode(token))
}

#[cfg(test)]
mod tests {
    use super::*;

    // Vectors from ResinDeck's tests/test_halot.cpp.
    #[test]
    fn matches_known_tokens() {
        let cases = [
            ("abcde", "0dvqm0ZkM9ysR7ACiBVuXA==", "0dvqm0ZkM9w="),
            ("secret1", "Qxbcqf3F4aisR7ACiBVuXA==", "Qxbcqf3F4ag="),
            ("12345678", "uUR3lPKfxcGsR7ACiBVuXA==", "uUR3lPKfxcE="),
            ("Ab3$%^&*", "gDXhRCQHnIysR7ACiBVuXA==", "gDXhRCQHnIw="),
        ];
        for (password, long, short) in cases {
            assert_eq!(token(password, TokenForm::Long).unwrap(), long, "{password}");
            assert_eq!(token(password, TokenForm::Short).unwrap(), short, "{password}");
        }
    }

    #[test]
    fn short_passwords_never_get_the_suffix() {
        assert_eq!(
            token("abcd", TokenForm::Long).unwrap(),
            token("abcd", TokenForm::Short).unwrap()
        );
    }

    #[test]
    fn rejects_bad_passwords() {
        assert!(token("", TokenForm::Short).is_err());
        assert!(token("123456789", TokenForm::Short).is_err());
        assert!(token("pässwd", TokenForm::Short).is_err());
    }
}
