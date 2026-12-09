import type { MediaItem } from '@/api/types';
import { compareByReleaseDateDesc } from '@/lib/viewModel';

/**
 * The home « Discover » rail: movies and series mixed, best rated first (the TMDB score
 * shown under the stars), without titles already watched (a series only once every episode
 * is watched). Equal scores: newest release first. The « New Movies » / « New TV Shows »
 * rails stay sorted by date added. Offline preview only: the server ranks the whole
 * library (`GET /api/v1/home/discover`).
 */
export function pickDiscoverItems(items: MediaItem[]): MediaItem[] {
  return items
    .filter((item) => !item.watched)
    .sort((a, b) => (b.score ?? 0) - (a.score ?? 0) || compareByReleaseDateDesc(a, b));
}
