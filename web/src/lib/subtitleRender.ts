/**
 * Pure helpers for the web player's graphic subtitles: styled ASS/SSA (rendered by JASSUB)
 * and Blu-ray PGS bitmaps (drawn on a canvas). Kept free of DOM work so they can be tested.
 */

/** How the web player shows a subtitle track. */
export type SubtitleRenderKind = 'text' | 'ass' | 'pgs' | 'none';

const TEXT_FORMATS = new Set(['MOV_TEXT', 'TX3G', 'SRT', 'SUBRIP', 'WEBVTT', 'TEXT']);
const ASS_FORMATS = new Set(['ASS', 'SSA']);
const PGS_FORMATS = new Set(['PGS', 'HDMV_PGS_SUBTITLE']);

/** Which renderer shows a track of this format (`none`: DVD/DVB bitmaps, not supported yet). */
export function subtitleRenderKind(format: string | undefined): SubtitleRenderKind {
  const f = (format ?? '').toUpperCase();
  if (ASS_FORMATS.has(f)) return 'ass';
  if (PGS_FORMATS.has(f)) return 'pgs';
  if (TEXT_FORMATS.has(f)) return 'text';
  return 'none';
}

/** One MKV attachment from `GET /api/v1/media/{id}/fonts`. */
export interface EmbeddedFont {
  index: number;
  filename: string;
  mimeType: string;
  family?: string | null;
  subfamily?: string | null;
  url: string;
}

/**
 * JASSUB font options for a file's attachments. Fonts with a known family go to
 * `availableFonts`, so libass downloads only the ones the script really uses (an anime
 * release can carry dozens of megabytes of fonts). Fonts without a readable family name are
 * loaded up front, since libass could not ask for them by name.
 */
export function jassubFontOptions(fonts: EmbeddedFont[]): {
  fonts: string[];
  availableFonts: Record<string, string>;
} {
  const eager: string[] = [];
  const available: Record<string, string> = {};
  for (const font of fonts) {
    const family = font.family?.trim();
    if (!family) {
      eager.push(font.url);
      continue;
    }
    const sub = font.subfamily?.trim();
    const key = (
      sub && !/^(regular|normal|book|roman)$/i.test(sub) ? `${family} ${sub}` : family
    ).toLowerCase();
    // First one wins: a duplicate attachment must not replace the regular face.
    if (!(key in available)) available[key] = font.url;
  }
  return { fonts: eager, availableFonts: available };
}

/** One decoded PGS composition from `GET /api/v1/media/{id}/subtitles/{track}/pgs`. */
export interface PgsCue {
  startMs: number;
  endMs: number;
  /** PGS presentation size (usually the video size, e.g. 1920×1080). */
  canvasWidth: number;
  canvasHeight: number;
  x: number;
  y: number;
  width: number;
  height: number;
  pngBase64: string;
}

/** Stable identity of a PGS cue, so cues repeated by two overlapping windows are drawn once. */
export function pgsCueKey(cue: Pick<PgsCue, 'startMs' | 'x' | 'y' | 'width' | 'height'>): string {
  return `${cue.startMs}:${cue.x}:${cue.y}:${cue.width}x${cue.height}`;
}

/** Cues on screen at `timeMs` (start inclusive, end exclusive), with the sync offset applied. */
export function activePgsCues<T extends Pick<PgsCue, 'startMs' | 'endMs'>>(
  cues: Iterable<T>,
  timeMs: number,
  offsetMs = 0,
): T[] {
  const out: T[] = [];
  for (const cue of cues) {
    const start = cue.startMs + offsetMs;
    const end = cue.endMs + offsetMs;
    if (timeMs >= start && timeMs < end) out.push(cue);
  }
  return out;
}

export interface Box {
  x: number;
  y: number;
  width: number;
  height: number;
}

/**
 * Where the picture sits inside an `object-fit: contain` video element of the given size
 * (letterbox or pillarbox bars excluded). Falls back to the whole element before metadata.
 */
export function videoContentBox(
  elementWidth: number,
  elementHeight: number,
  videoWidth: number,
  videoHeight: number,
): Box {
  if (!videoWidth || !videoHeight || !elementWidth || !elementHeight) {
    return { x: 0, y: 0, width: elementWidth, height: elementHeight };
  }
  const videoRatio = videoWidth / videoHeight;
  if (elementWidth / elementHeight > videoRatio) {
    const width = elementHeight * videoRatio;
    return { x: (elementWidth - width) / 2, y: 0, width, height: elementHeight };
  }
  const height = elementWidth / videoRatio;
  return { x: 0, y: (elementHeight - height) / 2, width: elementWidth, height };
}

/** Where a PGS bitmap goes on screen: its presentation-space rectangle scaled into `box`. */
export function pgsCueRect(
  cue: Pick<PgsCue, 'canvasWidth' | 'canvasHeight' | 'x' | 'y' | 'width' | 'height'>,
  box: Box,
): Box {
  const sx = cue.canvasWidth > 0 ? box.width / cue.canvasWidth : 1;
  const sy = cue.canvasHeight > 0 ? box.height / cue.canvasHeight : 1;
  return {
    x: box.x + cue.x * sx,
    y: box.y + cue.y * sy,
    width: cue.width * sx,
    height: cue.height * sy,
  };
}

/** Windows (indexes of `windowMs`-long slices) worth keeping around `timeMs`: one back, two ahead. */
export function windowsAround(timeMs: number, windowMs: number): number[] {
  const current = Math.max(0, Math.floor(timeMs / windowMs));
  return [current - 1, current, current + 1, current + 2].filter((w) => w >= 0);
}
