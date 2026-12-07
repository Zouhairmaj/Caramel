import type { ServerStatus, SessionUser } from './types';

/** Routes reachable without a session. */
const PUBLIC_PATHS = ['/login', '/onboarding'];

export function isPublicPath(pathname: string): boolean {
  return PUBLIC_PATHS.some((path) => pathname === path || pathname.startsWith(`${path}/`));
}

const REDIRECT_BASE = 'http://caramel.invalid';

/**
 * Keep a post-login redirect target on this origin and away from the public pages,
 * so `/login?redirect=…` can never bounce the user to another site or loop back to itself.
 */
export function sanitizeRedirect(raw: unknown): string {
  if (typeof raw !== 'string') return '/';
  const target = raw.trim();
  if (!target.startsWith('/')) return '/';
  let url: URL;
  try {
    // Resolve like the browser would: `//host`, `/\\host`, tabs and `..` segments included.
    url = new URL(target, REDIRECT_BASE);
  } catch {
    return '/';
  }
  if (url.origin !== REDIRECT_BASE) return '/';
  // `/.//host` normalizes to `//host`, which a browser would read as another origin.
  if (url.pathname.startsWith('//')) return '/';
  if (isPublicPath(url.pathname)) return '/';
  return `${url.pathname}${url.search}${url.hash}`;
}

/**
 * Decide whether the current location must go through `/login`.
 * Only a real server (not the offline preview) with a finished onboarding and no session redirects.
 */
export function needsSignIn(
  pathname: string,
  status: Pick<ServerStatus, 'apiConnected' | 'onboardingCompleted'> | undefined,
  user: SessionUser | null | undefined,
): boolean {
  if (isPublicPath(pathname)) return false;
  if (!status?.apiConnected || !status.onboardingCompleted) return false;
  return user === null;
}
