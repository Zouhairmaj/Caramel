/**
 * Account avatar colour (CAR-206): every account gets one solid colour, always the same,
 * with its initial in bold white on top (Kite page « Avatar », option 2).
 *
 * Same palette and hash as the server (`crates/caramel-server/src/avatar.rs`), so the web
 * app, the menu bar and the Windows panel agree. Both test the same examples.
 */
export const AVATAR_COLORS = [
  '#E25B13', // Caramel orange
  '#0E7C72', // teal
  '#6E56CF', // violet
  '#2F6FDE', // blue
  '#C2367A', // pink
  '#2E8540', // green
  '#5B6B7F', // slate
  '#8E5A2E', // brown
] as const;

/** The avatar colour of `username` (case and surrounding spaces ignored), as `#RRGGBB`. */
export function avatarColor(username: string): string {
  // 32-bit FNV-1a over the lowercased UTF-8 bytes, modulo the palette size.
  let hash = 0x811c9dc5;
  for (const byte of new TextEncoder().encode(username.trim().toLowerCase())) {
    hash ^= byte;
    hash = Math.imul(hash, 0x01000193) >>> 0;
  }
  return AVATAR_COLORS[hash % AVATAR_COLORS.length];
}
