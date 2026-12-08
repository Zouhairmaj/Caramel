import { useNavigate, useRouter } from '@tanstack/react-router';
import { useCallback, useEffect } from 'react';
import { isPublicPath } from '@/api/auth';

/**
 * In-app "Back": go up to the page the user came from, never down into a page reached
 * *from* the current one.
 *
 * `window.history.back()` alone loops: list → film → player, then the player's back
 * pushed a new film entry, so the film's back landed on the player again (CAR-108).
 * We remember which path sits at each browser-history index (TanStack stores the
 * index in `history.state.__TSR_index`), then jump back to the nearest earlier entry
 * that is a real parent with `history.go(-n)`, so the browser history stays in step.
 */

const STORAGE_KEY = 'caramel.backTrail';
const INDEX_KEY = '__TSR_index';

type Trail = Record<number, string>;

function readTrail(): Trail {
  try {
    const raw = sessionStorage.getItem(STORAGE_KEY);
    return raw ? (JSON.parse(raw) as Trail) : {};
  } catch {
    return {};
  }
}

function writeTrail(trail: Trail) {
  try {
    sessionStorage.setItem(STORAGE_KEY, JSON.stringify(trail));
  } catch {
    // Private mode or full storage: back falls back to the logical parent.
  }
}

/** Path part of an href (`/media/42?season=2` → `/media/42`). */
function pathOf(href: string): string {
  const end = href.search(/[?#]/);
  return end === -1 ? href : href.slice(0, end);
}

/** The id in `/media/<id>` or `/play/<id>`, if any. */
function mediaIdOf(path: string): string | null {
  const match = /^\/(?:media|play)\/([^/]+)/.exec(path);
  return match ? match[1] : null;
}

/**
 * Can `candidate` serve as the back target of `current`? Not the same page, not a page
 * opened from it (its player), and never the sign-in pages.
 */
export function isBackTarget(current: string, candidate: string): boolean {
  const from = pathOf(current);
  const to = pathOf(candidate);
  if (to === from || isPublicPath(to)) return false;
  // The film page and its player are one place: the back of either never lands on the other's player.
  const id = mediaIdOf(from);
  if (id !== null && to === `/play/${id}`) return false;
  return true;
}

/**
 * How many steps back to the nearest usable entry, or `null` when the trail has none
 * (fresh tab, opened from a link…).
 */
export function findBackDelta(trail: Trail, index: number, current: string): number | null {
  for (let i = index - 1; i >= 0; i--) {
    const href = trail[i];
    if (href === undefined) return null; // gap: we don't know what is there
    if (isBackTarget(current, href)) return index - i;
  }
  return null;
}

/**
 * Remember the entry the router now sits on. `fresh` (a push, or a page load that lands on
 * a slot we knew under another path) means every entry after it is gone from the browser
 * history, so their old paths must not be read back later.
 */
export function recordLocation(trail: Trail, index: number, href: string, fresh: boolean): Trail {
  const next: Trail = {};
  for (const [key, value] of Object.entries(trail)) {
    const i = Number(key);
    if (!fresh || i < index) next[i] = value;
  }
  next[index] = href;
  return next;
}

function currentIndex(state: unknown): number {
  const value = (state as Record<string, unknown> | undefined)?.[INDEX_KEY];
  return typeof value === 'number' ? value : 0;
}

/** Records every location the app visits, keyed by its history index. Mount once. */
export function useRecordBackTrail() {
  const router = useRouter();
  useEffect(() => {
    const save = (fresh: (trail: Trail, index: number, href: string) => boolean) => {
      const { location } = router.history;
      const index = currentIndex(location.state);
      const trail = readTrail();
      writeTrail(recordLocation(trail, index, location.href, fresh(trail, index, location.href)));
    };
    // Page load: a slot that held another path means a new visit replaced the old entries.
    save((trail, index, href) => trail[index] !== undefined && trail[index] !== href);
    return router.history.subscribe(({ action }) => save(() => action.type === 'PUSH'));
  }, [router]);
}

export type BackFallback =
  | { to: '/movies' | '/shows' | '/collections' | '/categories' | '/' }
  | { to: '/media/$id'; params: { id: string } };

/**
 * Returns a `goBack(fallback, { onlyTo })`: back to where the user came from when we know
 * it (and, with `onlyTo`, only when that is this path), otherwise to `fallback` (the page's logical parent), replacing the current entry so
 * that the next back doesn't return here.
 */
export function useGoBack() {
  const router = useRouter();
  const navigate = useNavigate();
  return useCallback(
    (fallback: BackFallback, options?: { onlyTo?: string }) => {
      const { location } = router.history;
      const trail = readTrail();
      const index = currentIndex(location.state);
      const delta = findBackDelta(trail, index, location.href);
      // `onlyTo`: the player always goes up to its film page, never past it.
      const allowed =
        delta !== null &&
        (options?.onlyTo === undefined || pathOf(trail[index - delta]) === options.onlyTo);
      if (allowed) {
        router.history.go(-delta);
      } else {
        void navigate({ ...fallback, replace: true });
      }
    },
    [router, navigate],
  );
}
