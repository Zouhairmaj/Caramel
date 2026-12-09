//! Account avatar colour (CAR-206): every account gets one solid colour, always the same,
//! with its initial in bold white on top (Kite page « Avatar », option 2).
//!
//! The colour comes from the username alone, so the menu bar, the Windows panel and the web
//! app agree without storing anything. `web/src/lib/avatar.ts` computes the same thing: keep
//! [`AVATAR_COLORS`] and the hash in step with it (both test the same examples).

/// Solid avatar fills. Each one keeps a white bold initial readable (contrast 4.2:1 or more).
/// The orange is a darker Caramel orange (#E25B13 gives only 3.7:1).
pub const AVATAR_COLORS: [&str; 8] = [
    "#C44B0E", // dark Caramel orange
    "#0E7C72", // teal
    "#6E56CF", // violet
    "#2F6FDE", // blue
    "#C2367A", // pink
    "#2E8540", // green
    "#5B6B7F", // slate
    "#8E5A2E", // brown
];

/// The avatar colour of `username` (ASCII case ignored), as `#RRGGBB`.
///
/// 32-bit FNV-1a over the UTF-8 bytes with A–Z lowered, modulo the palette size. No trimming
/// and no Unicode case folding: those differ between Rust and JavaScript (U+FEFF, `İ`…), and
/// the onboarding admin name may hold any character, so both sides hash the bytes as stored.
#[must_use]
pub fn avatar_color(username: &str) -> &'static str {
    let mut hash: u32 = 0x811c_9dc5;
    for byte in username.bytes().map(|b| b.to_ascii_lowercase()) {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    AVATAR_COLORS[(hash % AVATAR_COLORS.len() as u32) as usize]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_account_same_colour() {
        assert_eq!(avatar_color("Zouhair"), avatar_color("zouhair"));
        assert!(avatar_color("").starts_with('#'));
    }

    /// The same examples are checked in `web/src/lib/avatar.test.ts`.
    #[test]
    fn matches_the_web_app() {
        let got: Vec<_> = [
            "zouhair",
            "sara",
            "mehdi",
            "admin",
            "a",
            "",
            "\u{FEFF}sara",
            "Zoé",
        ]
        .iter()
        .map(|n| avatar_color(n))
        .collect();
        assert_eq!(got, EXPECTED);
    }

    const EXPECTED: [&str; 8] = [
        "#2E8540", "#C44B0E", "#5B6B7F", "#C2367A", "#C2367A", "#2E8540", "#2E8540", "#6E56CF",
    ];
}
