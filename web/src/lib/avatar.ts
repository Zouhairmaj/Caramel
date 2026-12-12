/**
 * Account avatar colour (CAR-206): every account gets one solid colour, always the same,
 * with its initial in bold white on top (Kite page « Avatar », option 2).
 *
 * Same palette and hash as the server (`crates/caramel-server/src/avatar.rs`), so the web
 * app, the menu bar and the Windows panel agree. Both test the same examples.
 */
export const AVATAR_COLORS = [
  '#C44B0E', // dark Caramel orange (#E25B13 gives white text only 3.7:1)
  '#0E7C72', // teal
  '#6E56CF', // violet
  '#2F6FDE', // blue
  '#C2367A', // pink
  '#2E8540', // green
  '#5B6B7F', // slate
  '#8E5A2E', // brown
] as const;

/**
 * The avatar colour of `username` (ASCII case ignored), as `#RRGGBB`.
 *
 * 32-bit FNV-1a over the UTF-8 bytes with A–Z lowered, modulo the palette size. No trimming
 * and no Unicode case folding: those differ between JavaScript and Rust (U+FEFF, `İ`…), and
 * the onboarding admin name may hold any character, so both sides hash the bytes as stored.
 */
export function avatarColor(username: string): string {
  let hash = 0x811c9dc5;
  for (let byte of new TextEncoder().encode(username)) {
    if (byte >= 0x41 && byte <= 0x5a) byte += 0x20;
    hash ^= byte;
    hash = Math.imul(hash, 0x01000193) >>> 0;
  }
  return AVATAR_COLORS[hash % AVATAR_COLORS.length];
}
