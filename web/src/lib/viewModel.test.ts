import { afterEach, describe, expect, it, vi } from 'vitest';
import type { MediaItem } from '@/api/types';
import {
  browserNeedsOpusAudio,
  getMediaStreamSource,
  getOrderedCast,
  withOpusAudio,
} from './viewModel';

const base = { cast: [] } as unknown as MediaItem;

describe('getOrderedCast', () => {
  it('reads the server credits shape (person_name, character_name) without crashing', () => {
    const item = {
      ...base,
      credits: [
        { id: 'a', person_name: 'Tom Hanks', role: 'actor', character_name: 'Forrest' },
        { id: 'b', person_name: 'Robert Zemeckis', role: 'director', character_name: null },
      ],
    } as unknown as MediaItem;
    const cast = getOrderedCast(item);
    expect(cast.map((c) => c.name)).toEqual(['Robert Zemeckis', 'Tom Hanks']);
    expect(cast[1]).toMatchObject({ initials: 'TH', character: 'Forrest', role: 'Actor' });
    expect(cast[0].role).toBe('Director');
    expect(cast[0].character).toBeUndefined();
  });

  it('prefers the server cast over raw credits', () => {
    const item = {
      ...base,
      cast: [{ id: 'c', name: 'Jane Doe', role: 'Actor', initials: 'JD', tone: '#123' }],
      credits: [{ id: 'a', person_name: 'Tom Hanks', role: 'actor' }],
    } as unknown as MediaItem;
    expect(getOrderedCast(item).map((c) => c.name)).toEqual(['Jane Doe']);
  });

  it('skips credits without a name and falls back to cast', () => {
    const item = {
      ...base,
      cast: [{ id: 'c', name: 'Jane Doe', role: 'actor', initials: 'JD', tone: '#000' }],
      credits: [{ id: 'x', role: 'actor' }],
    } as unknown as MediaItem;
    expect(getOrderedCast(item).map((c) => c.name)).toEqual(['Jane Doe']);
  });
});

function stubMediaSource(supported: string[]) {
  vi.stubGlobal('MediaSource', {
    isTypeSupported: (type: string) => supported.some((codec) => type.includes(`"${codec}"`)),
  });
}

afterEach(() => {
  vi.unstubAllGlobals();
});

describe('browserNeedsOpusAudio', () => {
  it('asks for Opus in a Chrome-like browser without Dolby audio', () => {
    stubMediaSource(['opus', 'mp4a.40.2']);
    expect(browserNeedsOpusAudio()).toBe(true);
  });

  it('keeps Dolby audio when the browser decodes AC-3 and E-AC-3 (Safari, Edge)', () => {
    stubMediaSource(['opus', 'ac-3', 'ec-3']);
    expect(browserNeedsOpusAudio()).toBe(false);
  });

  it('does nothing without Media Source Extensions or Opus', () => {
    vi.stubGlobal('MediaSource', undefined);
    expect(browserNeedsOpusAudio()).toBe(false);
    stubMediaSource(['mp4a.40.2']);
    expect(browserNeedsOpusAudio()).toBe(false);
  });
});

describe('getMediaStreamSource', () => {
  const item = { hlsUrl: '/api/v1/hls/abc/master.m3u8' } as unknown as MediaItem;

  it('adds audio=opus to the HLS URL when needed', () => {
    expect(getMediaStreamSource(item, true)).toEqual({
      url: '/api/v1/hls/abc/master.m3u8?audio=opus',
      isHls: true,
    });
    expect(getMediaStreamSource(item, false).url).toBe('/api/v1/hls/abc/master.m3u8');
  });

  it('keeps an existing query string', () => {
    expect(withOpusAudio('/m.m3u8?t=1')).toBe('/m.m3u8?t=1&audio=opus');
  });
});
