/** YouTube ids are letters, digits, `-` and `_` (the server checks the same). */
const YOUTUBE_KEY = /^[A-Za-z0-9_-]{6,32}$/;

/**
 * Address of the trailer player: YouTube's no-cookie embed, which sets no cookie before the
 * video plays, starts at once and ends on videos of the same channel only.
 */
export function trailerEmbedUrl(youtubeKey: string): string {
  if (!YOUTUBE_KEY.test(youtubeKey)) {
    throw new Error('not a YouTube video id');
  }
  return `https://www.youtube-nocookie.com/embed/${youtubeKey}?autoplay=1&rel=0&playsinline=1`;
}
