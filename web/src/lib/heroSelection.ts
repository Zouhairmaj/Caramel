import type { HeroItem, MediaItem } from '@/api/types';

/** Number of slides in the home hero carousel. */
export const HERO_SLIDES = 5;
/** At most this many slides go to titles being watched, so new additions always show. */
export const HERO_MAX_RESUME = 3;

function resumeFor(item: MediaItem): HeroItem['resume'] {
  if (item.type === 'show') {
    const ep = item.episodes?.find(
      (e) => (e.progressSeconds ?? 0) > 0 && (e.progressSeconds ?? 0) < e.durationSeconds * 0.92,
    );
    if (!ep) return undefined;
    return {
      episodeId: ep.id,
      seasonNumber: ep.seasonNumber,
      episodeNumber: ep.episodeNumber,
      episodeTitle: ep.title,
      positionSeconds: ep.progressSeconds ?? 0,
      durationSeconds: ep.durationSeconds,
    };
  }
  const position = item.progressSeconds ?? 0;
  if (item.durationSeconds <= 0) return undefined;
  const ratio = position / item.durationSeconds;
  if (ratio <= 0.02 || ratio >= 0.94) return undefined;
  return { positionSeconds: position, durationSeconds: item.durationSeconds };
}

/**
 * Offline preview only (the real server picks the slides): titles being watched first,
 * then the latest additions not watched yet, five at most, without duplicates.
 */
export function pickPreviewHeroItems(items: MediaItem[]): HeroItem[] {
  const out: HeroItem[] = [];
  for (const item of items) {
    if (out.length >= HERO_MAX_RESUME) break;
    const resume = resumeFor(item);
    if (resume) out.push({ ...item, resume });
  }
  const recent = [...items].sort((a, b) => b.addedAt.localeCompare(a.addedAt));
  for (const item of recent) {
    if (out.length >= HERO_SLIDES) break;
    if (item.watched) continue;
    if (!out.some((o) => o.id === item.id)) out.push(item);
  }
  return out;
}
