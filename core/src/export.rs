//! TCP export handshake: the device shows a one-time code, and only a client
//! that sends that code first receives the document. 0.2 sent the plaintext
//! to whoever connected first.

use precursor_appkit_core::entropy::{below, Entropy, EntropyError};

/// Port the export listens on.
pub const PORT: u16 = 7879;
/// Wrong codes tolerated before the export aborts.
pub const MAX_ATTEMPTS: usize = 3;
/// Seconds to wait for a client before giving up.
pub const TIMEOUT_SECS: u64 = 120;

/// Six random digits. Fails closed: a TRNG error is an error, never a code.
pub fn one_time_code<E: Entropy + ?Sized>(e: &mut E) -> Result<String, EntropyError> {
    Ok(format!("{:06}", below(e, 1_000_000)?))
}

/// Does the first line a client sent equal `code`? Compares in constant time
/// over the code length.
pub fn code_matches(received: &[u8], code: &str) -> bool {
    let line = received.split(|&b| b == b'\n').next().unwrap_or(&[]);
    let line = line.strip_suffix(b"\r").unwrap_or(line);
    let start = line.iter().position(|b| !b.is_ascii_whitespace()).unwrap_or(line.len());
    let end = line.iter().rposition(|b| !b.is_ascii_whitespace()).map(|i| i + 1).unwrap_or(start);
    let got = &line[start..end];
    let want = code.as_bytes();
    if got.len() != want.len() {
        return false;
    }
    got.iter().zip(want).fold(0u8, |acc, (a, b)| acc | (a ^ b)) == 0
}

/// Why an export ended without sending, as reported to the UI.
pub fn failure_text(code: usize) -> &'static str {
    match code {
        1 => "couldn't open port 7879",
        2 => "cancelled",
        3 => "no client within 2 minutes",
        4 => "connection lost while sending",
        5 => "too many wrong codes",
        6 => "random number generator unavailable",
        _ => "unknown error",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use precursor_appkit_core::entropy::testing::{Broken, Seq};

    #[test]
    fn code_is_six_digits_and_fails_closed() {
        let c = one_time_code(&mut Seq(vec![0x8000_1234], 0)).unwrap();
        assert_eq!(c.len(), 6);
        assert!(c.chars().all(|ch| ch.is_ascii_digit()));
        assert!(one_time_code(&mut Broken).is_err());
    }

    #[test]
    fn matching() {
        assert!(code_matches(b"123456\n", "123456"));
        assert!(code_matches(b"  123456 \r\nextra", "123456"));
        assert!(code_matches(b"123456", "123456"));
        assert!(!code_matches(b"123457\n", "123456"));
        assert!(!code_matches(b"12345\n", "123456"));
        assert!(!code_matches(b"", "123456"));
        assert!(!code_matches(b"1234567\n", "123456"));
    }

    #[test]
    fn failure_texts() {
        assert_eq!(failure_text(2), "cancelled");
        assert_eq!(failure_text(99), "unknown error");
    }
}
