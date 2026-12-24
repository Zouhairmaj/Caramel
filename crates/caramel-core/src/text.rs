//! Text of files that do not say which encoding they use.

/// The text of `bytes`: UTF-8, else Windows-1252, which the programs of the 2000s wrote.
#[must_use]
pub fn utf8_or_windows_1252(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => bytes.iter().map(|&b| windows_1252_char(b)).collect(),
    }
}

/// Windows-1252 byte to char (0x80–0x9F hold curly quotes, dashes, `œ`, `€`…).
fn windows_1252_char(byte: u8) -> char {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž',
        '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}',
        'ž', 'Ÿ',
    ];
    match byte {
        0x80..=0x9F => HIGH[usize::from(byte - 0x80)],
        _ => char::from(byte),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_both_encodings() {
        assert_eq!(utf8_or_windows_1252("Français".as_bytes()), "Français");
        assert_eq!(utf8_or_windows_1252(b"Fran\xE7ais \x9C"), "Français œ");
    }
}
