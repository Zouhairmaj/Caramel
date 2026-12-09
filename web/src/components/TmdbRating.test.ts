import { describe, expect, it } from 'vitest';
import { formatVotes, starFills } from './TmdbRating';

describe('starFills', () => {
  it('fills half the score star by star, the last one partly', () => {
    expect(starFills(8.2)).toEqual([1, 1, 1, 1, 0.1]);
    expect(starFills(7)).toEqual([1, 1, 1, 0.5, 0]);
  });

  it('stays within 0 and 5 stars', () => {
    expect(starFills(0)).toEqual([0, 0, 0, 0, 0]);
    expect(starFills(12)).toEqual([1, 1, 1, 1, 1]);
  });
});

describe('formatVotes', () => {
  it('shortens big counts like the Kite mockup', () => {
    expect(formatVotes(29656)).toBe('29.7K');
    expect(formatVotes(812)).toBe('812');
    expect(formatVotes(1_250_000)).toBe('1.3M');
  });
});
