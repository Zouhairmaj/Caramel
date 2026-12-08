import { describe, expect, it } from 'vitest';
import type { SkipSegment } from '@/api/types';
import { activeSkipSegment, isAutoSkippable, skipLabel } from './skipSegments';

const segments: SkipSegment[] = [
  { kind: 'intro', startSeconds: 60, endSeconds: 150, source: 'chapters' },
  { kind: 'credits', startSeconds: 2400, endSeconds: 2580, source: 'the_intro_db' },
];

describe('skip segments', () => {
  it('finds the segment playing now', () => {
    expect(activeSkipSegment(segments, 59)).toBeUndefined();
    expect(activeSkipSegment(segments, 60)?.kind).toBe('intro');
    expect(activeSkipSegment(segments, 147)?.kind).toBe('intro');
    expect(activeSkipSegment(segments, 2500)?.kind).toBe('credits');
    expect(activeSkipSegment(undefined, 100)).toBeUndefined();
  });

  it('hides the button in the last two seconds', () => {
    expect(activeSkipSegment(segments, 148)).toBeUndefined();
  });

  it('labels and auto-skip rules', () => {
    expect(skipLabel('intro')).toBe('Skip Intro');
    expect(skipLabel('credits')).toBe('Skip Credits');
    expect(isAutoSkippable('intro')).toBe(true);
    expect(isAutoSkippable('recap')).toBe(true);
    expect(isAutoSkippable('credits')).toBe(false);
  });
});
