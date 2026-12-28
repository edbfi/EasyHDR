//! Whether a file is the one that GitHub describes.

use super::error::UpdateError;
use sha2::{Digest, Sha256};
use std::fmt;
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;
use std::str::FromStr;

/// The size and SHA-256 digest of a file
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Fingerprint {
    pub size: u64,
    pub sha256: Sha256Digest,
}

impl Fingerprint {
    /// Read the whole file as it is on the disk, and fail if it is another one.
    pub fn verify(&self, path: &Path) -> Result<(), UpdateError> {
        let found = Self::of(path).map_err(UpdateError::storage)?;
        if found == *self {
            return Ok(());
        }
        Err(UpdateError::Corrupt(format!(
            "expected {self}, found {found}"
        )))
    }

    pub fn of(path: &Path) -> io::Result<Self> {
        let mut file = File::open(path)?;
        let mut hasher = Sha256::new();
        let mut size = 0;
        let mut buffer = vec![0; 64 * 1024];
        loop {
            let count = file.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            hasher.update(&buffer[..count]);
            size += count as u64;
        }
        Ok(Self {
            size,
            sha256: Sha256Digest(hasher.finalize().into()),
        })
    }
}

impl fmt::Display for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} bytes with {}", self.size, self.sha256)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Sha256Digest([u8; 32]);

impl FromStr for Sha256Digest {
    type Err = String;

    /// Read the form that GitHub uses, `sha256:` and 64 hexadecimal digits.
    fn from_str(text: &str) -> Result<Self, String> {
        let invalid = || format!("not a SHA-256 digest: {text:?}");
        let digits = text.strip_prefix("sha256:").ok_or_else(invalid)?;
        let (pairs, rest) = digits.as_bytes().as_chunks::<2>();
        if pairs.len() != 32 || !rest.is_empty() {
            return Err(invalid());
        }
        let mut digest = [0; 32];
        for (byte, [high, low]) in digest.iter_mut().zip(pairs) {
            let digit = |digit: u8| char::from(digit).to_digit(16);
            let (high, low) = digit(*high).zip(digit(*low)).ok_or_else(invalid)?;
            *byte = u8::try_from(high * 16 + low).map_err(|_| invalid())?;
        }
        Ok(Self(digest))
    }
}

impl fmt::Display for Sha256Digest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("sha256:")?;
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

#[cfg(test)]
#[expect(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::assert_matches;

    const ABC: &str = "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    #[test]
    fn only_the_same_content_passes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("file");
        let expected = Fingerprint {
            size: 3,
            sha256: ABC.parse().unwrap(),
        };

        std::fs::write(&path, "abc").unwrap();
        expected.verify(&path).unwrap();

        for other in ["abd", "ab", "abcd", ""] {
            std::fs::write(&path, other).unwrap();
            assert_matches!(expected.verify(&path), Err(UpdateError::Corrupt(_)));
        }
        std::fs::remove_file(&path).unwrap();
        assert_matches!(expected.verify(&path), Err(UpdateError::Storage(_)));
    }

    #[test]
    fn digests_are_read_strictly() {
        assert_eq!(ABC.parse::<Sha256Digest>().unwrap().to_string(), ABC);
        let digits = ABC.trim_start_matches("sha256:");
        for text in [
            "",
            "sha256:",
            digits,
            &ABC[..ABC.len() - 1],
            &format!("{ABC}0"),
            &ABC.replace("sha256", "sha512"),
            &ABC.replace('b', "g"),
            &ABC.replace("ba", "+a"),
        ] {
            assert!(text.parse::<Sha256Digest>().is_err(), "{text}");
        }
    }
}
