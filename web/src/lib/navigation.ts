import { useMediaItem } from '@/api/queries';
import type { MediaItem } from '@/api/types';

/** The four sections of the app, in the order of the desktop pill and of the phone tab bar. */
export const NAV_ITEMS = [
  { label: 'Home', to: '/' },
  { label: 'Movies', to: '/movies' },
  { label: 'Series', to: '/shows' },
  { label: 'Collections', to: '/collections' },
] as const;

export type NavTarget = (typeof NAV_ITEMS)[number]['to'];

/**
 * The section to light up for a page. Categories are reached from Home and have no tab of
 * their own. A film or series page lights Movies or Series only when its type is given: the
 * phone tab bar does, so the person still sees where they are; the desktop pill does not.
 */
export function activeNavTarget(
  pathname: string,
  mediaType?: MediaItem['type'],
): NavTarget | null {
  if (pathname === '/' || pathname.startsWith('/categories')) return '/';
  for (const item of NAV_ITEMS) {
    if (item.to !== '/' && (pathname === item.to || pathname.startsWith(`${item.to}/`))) {
      return item.to;
    }
  }
  if (pathname.startsWith('/media/')) {
    if (mediaType === 'movie') return '/movies';
    if (mediaType === 'show') return '/shows';
  }
  return null;
}

/**
 * The film or series of a title page (`/media/<id>`), or `undefined` elsewhere. The page has
 * already loaded it, so this reads the cache.
 */
export function useCurrentMedia(pathname: string): MediaItem | undefined {
  const mediaId = pathname.startsWith('/media/') ? (pathname.split('/')[2] ?? '') : '';
  return useMediaItem(mediaId, mediaId !== '').data ?? undefined;
}
