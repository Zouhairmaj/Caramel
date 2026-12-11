/** Quick Connect codes (`CAR-228`): a TV app shows 6 digits, Caramel web approves them. */

export const QUICK_CONNECT_CODE_LENGTH = 6;

/** Digits of `raw` only, at most 6: what a pasted or typed code becomes. */
export function normalizeCode(raw: string): string {
  return raw.replace(/\D/g, '').slice(0, QUICK_CONNECT_CODE_LENGTH);
}

/** A full code from the page link (`/settings?code=482913`), or `''`. */
export function codeFromSearch(value: unknown): string {
  if (typeof value !== 'string' && typeof value !== 'number') return '';
  const code = normalizeCode(String(value));
  return code.length === QUICK_CONNECT_CODE_LENGTH ? code : '';
}

/** `482913` → `482 913`, as the TV shows it. */
export function formatCode(code: string): string {
  return code.length === QUICK_CONNECT_CODE_LENGTH ? `${code.slice(0, 3)} ${code.slice(3)}` : code;
}

/** "Asked just now", "Asked 1 minute ago", "Asked 4 minutes ago". Codes last 10 minutes. */
export function askedAgo(requestedAt: string, now: number = Date.now()): string {
  const at = Date.parse(requestedAt);
  if (Number.isNaN(at)) return '';
  const minutes = Math.floor(Math.max(0, now - at) / 60_000);
  if (minutes < 1) return 'Asked just now';
  return minutes === 1 ? 'Asked 1 minute ago' : `Asked ${minutes} minutes ago`;
}
