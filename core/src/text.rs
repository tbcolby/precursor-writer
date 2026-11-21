//! Character-level helpers: display cells, typing filter, safe truncation.

/// Display cells taken by `c` in the editor's monospace layout. CJK and
/// emoji fall back to wider fonts on the device, so they count as two.
pub fn cell_width(c: char) -> usize {
    let u = c as u32;
    let wide = matches!(u,
        0x1100..=0x115F
        | 0x2E80..=0xA4CF
        | 0xAC00..=0xD7A3
        | 0xF900..=0xFAFF
        | 0xFE30..=0xFE4F
        | 0xFF00..=0xFF60
        | 0xFFE0..=0xFFE6
        | 0x1F300..=0x1F64F
        | 0x1F900..=0x1F9FF
        | 0x20000..=0x3FFFD);
    if wide {
        2
    } else {
        1
    }
}

/// Display cells of a string.
pub fn cells(s: &str) -> usize { s.chars().map(cell_width).sum() }

/// May this key char be inserted into text? Rejects control characters,
/// arrow keys (U+2190..U+2193) and the private-use area, which hosted mode
/// and some keymaps use for navigation keys.
pub fn is_typable(c: char) -> bool {
    !c.is_control() && !('\u{2190}'..='\u{2193}').contains(&c) && !('\u{E000}'..='\u{F8FF}').contains(&c)
}

/// At most `max` characters, with `…` marking a cut. Never splits a char.
pub fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// `1234567` → `1,234,567`.
pub fn group_thousands(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// Characters a US-layout USB keyboard can't type (anything outside
/// printable ASCII, newline and tab).
pub fn untypable_over_usb(s: &str) -> usize {
    s.chars().filter(|&c| !(c == '\n' || c == '\t' || (' '..='~').contains(&c))).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncation_is_char_safe() {
        // Audit: truncate_str sliced by bytes and panicked on multi-byte text.
        let line = "日记日记日记日记日记日记日记日记日记日记日记日记日记";
        assert_eq!(truncate_chars(line, 5), "日记日记…");
        assert_eq!(truncate_chars("hello", 10), "hello");
        assert_eq!(truncate_chars("hello world", 8), "hello w…");
        assert_eq!(truncate_chars("😊😊😊", 2), "😊…");
    }

    #[test]
    fn arrows_and_pua_are_not_typed() {
        // Audit: arrows inserted literal ←↑→↓ in Typewriter and Rename.
        for c in ['←', '↑', '→', '↓', '\u{F700}', '\u{F728}', '\u{8}', '\r', '\u{11}'] {
            assert!(!is_typable(c), "{:?}", c);
        }
        for c in ['a', ' ', 'é', '福', '😊', '∑'] {
            assert!(is_typable(c), "{:?}", c);
        }
    }

    #[test]
    fn cell_widths() {
        assert_eq!(cells("abc"), 3);
        assert_eq!(cells("福😊"), 4);
        assert_eq!(cells("é"), 1);
    }

    #[test]
    fn thousands() {
        assert_eq!(group_thousands(42), "42");
        assert_eq!(group_thousands(1000), "1,000");
        assert_eq!(group_thousands(1_847), "1,847");
        assert_eq!(group_thousands(1_000_000), "1,000,000");
    }

    #[test]
    fn usb_typability() {
        assert_eq!(untypable_over_usb("Hello, world!\n\tok"), 0);
        assert_eq!(untypable_over_usb("café 😊"), 2);
    }
}
