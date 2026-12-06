import { describe, expect, it } from 'vitest';
import { MOCK_MEDIA } from '@/api/mockData';
import type { MediaItem } from '@/api/types';
import { HERO_SLIDES, pickPreviewHeroItems } from './heroSelection';

const movie = (id: string, addedAt: string, progressSeconds?: number): MediaItem => ({
  ...MOCK_MEDIA.find((m) => m.type === 'movie')!,
  id,
  addedAt,
  durationSeconds: 1000,
  progressSeconds,
});

describe('pickPreviewHeroItems', () => {
  it('puts titles being watched first, then the latest additions', () => {
    const items = [
      movie('old', '2026-01-01'),
      movie('watching', '2025-01-01', 400),
      movie('new', '2026-12-01'),
      movie('done', '2026-06-01', 990),
    ];
    const picked = pickPreviewHeroItems(items);
    expect(picked.map((i) => i.id)).toEqual(['watching', 'new', 'done', 'old']);
    expect(picked[0].resume?.positionSeconds).toBe(400);
    expect(picked[1].resume).toBeUndefined();
  });

  it('keeps five slides at most, without duplicates', () => {
    const items = Array.from({ length: 8 }, (_, n) =>
      movie(`m${n}`, `2026-0${n + 1}-01`, n < 5 ? 300 : undefined),
    );
    const picked = pickPreviewHeroItems(items);
    expect(picked).toHaveLength(HERO_SLIDES);
    expect(new Set(picked.map((i) => i.id)).size).toBe(HERO_SLIDES);
    expect(picked.filter((i) => i.resume)).toHaveLength(3);
  });

  it('never shows a title already watched', () => {
    const items = [
      { ...movie('seen', '2026-12-05'), watched: true },
      movie('new', '2026-12-01'),
    ];
    expect(pickPreviewHeroItems(items).map((i) => i.id)).toEqual(['new']);
  });
});
