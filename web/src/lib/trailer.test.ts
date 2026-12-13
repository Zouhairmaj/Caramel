import { describe, expect, it } from 'vitest';
import { trailerEmbedUrl } from './trailer';

describe('trailer', () => {
  it('plays the YouTube video without cookies, from the start, without unrelated videos', () => {
    const url = new URL(trailerEmbedUrl('zSWdZVtXT7E'));
    expect(url.origin).toBe('https://www.youtube-nocookie.com');
    expect(url.pathname).toBe('/embed/zSWdZVtXT7E');
    expect(url.searchParams.get('autoplay')).toBe('1');
    expect(url.searchParams.get('rel')).toBe('0');
  });

  it('never puts anything but a YouTube id in the address', () => {
    expect(() => trailerEmbedUrl('../../evil?x=1')).toThrow();
    expect(() => trailerEmbedUrl('')).toThrow();
  });
});
