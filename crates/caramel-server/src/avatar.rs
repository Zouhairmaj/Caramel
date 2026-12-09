//! Account avatar colour (CAR-206): every account gets one solid colour, always the same,
//! with its initial in bold white on top (Kite page « Avatar », option 2).
//!
//! The colour comes from the username alone, so the menu bar, the Windows panel and the web
//! app agree without storing anything. `web/src/lib/avatar.ts` computes the same thing: keep
//! [`AVATAR_COLORS`] and the hash in step with it (both test the same examples).

/// Solid avatar fills. Each one keeps a white bold initial readable (contrast 3.6:1 for the
/// Caramel orange, 4.2:1 or more for the others).
pub const AVATAR_COLORS: [&str; 8] = [
    "#E25B13", // Caramel orange
    "#0E7C72", // teal
    "#6E56CF", // violet
    "#2F6FDE", // blue
    "#C2367A", // pink
    "#2E8540", // green
    "#5B6B7F", // slate
    "#8E5A2E", // brown
];

/// The avatar colour of `username` (case and surrounding spaces ignored), as `#RRGGBB`.
///
/// 32-bit FNV-1a over the lowercased UTF-8 bytes, modulo the palette size.
#[must_use]
pub fn avatar_color(username: &str) -> &'static str {
    let mut hash: u32 = 0x811c_9dc5;
    for byte in username.trim().to_lowercase().bytes() {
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
        assert_eq!(avatar_color("Zouhair"), avatar_color(" zouhair "));
        assert!(avatar_color("").starts_with('#'));
    }

    /// The same examples are checked in `web/src/lib/avatar.test.ts`.
    #[test]
    fn matches_the_web_app() {
        let got: Vec<_> = ["zouhair", "sara", "mehdi", "admin", "a", ""]
            .iter()
            .map(|n| avatar_color(n))
            .collect();
        assert_eq!(got, EXPECTED);
    }

    const EXPECTED: [&str; 6] = [
        "#2E8540", "#E25B13", "#5B6B7F", "#C2367A", "#C2367A", "#2E8540",
    ];
}
