import { describe, expect, it } from 'vitest';
import { scrubThumbnailUrl } from './ScrubPreview';

describe('scrubThumbnailUrl', () => {
  it('snaps every time inside a 10 s slot to the same thumbnail', () => {
    expect(scrubThumbnailUrl('abc', 0)).toBe('/api/v1/media/abc/thumbnail?t=0&w=320');
    expect(scrubThumbnailUrl('abc', 9.9)).toBe('/api/v1/media/abc/thumbnail?t=0&w=320');
    expect(scrubThumbnailUrl('abc', 125.4)).toBe('/api/v1/media/abc/thumbnail?t=120&w=320');
  });

  it('never asks for a negative time', () => {
    expect(scrubThumbnailUrl('abc', -3)).toBe('/api/v1/media/abc/thumbnail?t=0&w=320');
  });
});
