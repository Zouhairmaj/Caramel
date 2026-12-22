/**
 * Pure helpers for the web player's graphic subtitles: styled ASS/SSA (rendered by JASSUB)
 * and bitmaps such as Blu-ray PGS (drawn on a canvas). Kept free of DOM work so they can be tested.
 */

/** How the web player shows a subtitle track. */
export type SubtitleRenderKind = 'text' | 'ass' | 'pgs' | 'none';

const TEXT_FORMATS = new Set([
  'MOV_TEXT',
  'TX3G',
  'SRT',
  'SUBRIP',
  'WEBVTT',
  'TEXT',
  'DVB_TELETEXT',
]);
const ASS_FORMATS = new Set(['ASS', 'SSA']);
/** Bitmap formats the server decodes into timed images: Blu-ray PGS, DVD VobSub (MKV), DVB (TS). */
const BITMAP_FORMATS = new Set(['PGS', 'HDMV_PGS_SUBTITLE', 'VOBSUB', 'DVB_SUBTITLE']);

/**
 * Which renderer shows a track of this format. `pgs` covers every bitmap format drawn on the
 * canvas (Blu-ray PGS, DVD VobSub, DVB); `none`: MP4 DVD tracks, not supported yet.
 */
export function subtitleRenderKind(format: string | undefined): SubtitleRenderKind {
  const f = (format ?? '').toUpperCase();
  if (ASS_FORMATS.has(f)) return 'ass';
  if (BITMAP_FORMATS.has(f)) return 'pgs';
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

/** JASSUB's weight names (`worker/util.ts` WEIGHT_MAP), which it appends to a family to find a face. */
const WEIGHT_WORDS: [RegExp, string][] = [
  [/(extra|ultra)light/, 'extralight'],
  [/(semi|demi)bold/, 'semibold'],
  [/(extra|ultra)bold/, 'extrabold'],
  [/ultrablack/, 'ultrablack'],
  [/(black|heavy)/, 'black'],
  [/thin|hairline/, 'thin'],
  [/light/, 'light'],
  [/medium/, 'medium'],
  [/bold/, 'bold'],
];

/** Weight name and slant of a font's subfamily (`Bold Italic` → `bold`, italic). */
export function parseSubfamily(subfamily: string | null | undefined): {
  weight: string;
  italic: boolean;
} {
  const s = (subfamily ?? '').toLowerCase().replace(/[\s_-]+/g, '');
  const italic = /italic|oblique|slanted/.test(s);
  const weight = WEIGHT_WORDS.find(([re]) => re.test(s))?.[1] ?? 'regular';
  return { weight, italic };
}

/**
 * JASSUB font options for a file's attachments. Upright faces go to `availableFonts`, so libass
 * downloads only the ones the script really uses (an anime release can carry dozens of
 * megabytes of fonts). JASSUB looks a face up as `"<family> <weight>"`, then `"<family>"`: each
 * family also gets a plain key, on its regular face or else its first face, so a family shipped
 * only as Medium or Italic is still found. JASSUB never asks for italic faces by name, so those
 * (and fonts without a readable family) are loaded up front; otherwise libass would fake the slant.
 */
export function jassubFontOptions(fonts: EmbeddedFont[]): {
  fonts: string[];
  availableFonts: Record<string, string>;
} {
  const eager: string[] = [];
  const available: Record<string, string> = {};
  const plain = new Map<string, { url: string; rank: number }>();
  for (const font of fonts) {
    const family = font.family?.trim().toLowerCase();
    if (!family) {
      eager.push(font.url);
      continue;
    }
    const { weight, italic } = parseSubfamily(font.subfamily);
    // Plain family key: regular upright first, then any upright face, then an italic one.
    const rank = italic ? 2 : weight === 'regular' ? 0 : 1;
    const best = plain.get(family);
    if (!best || rank < best.rank) plain.set(family, { url: font.url, rank });
    if (italic) {
      eager.push(font.url);
      continue;
    }
    const key = `${family} ${weight}`;
    // First one wins: a duplicate attachment must not replace the face already listed.
    if (!(key in available)) available[key] = font.url;
  }
  for (const [family, { url, rank }] of plain) {
    if (!(family in available) && rank < 2) available[family] = url;
    // A family with only italic faces is already loaded up front.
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

/** Longest the server keeps a line of an embedded text track on screen. */
const MAX_TEXT_CUE_MS = 60_000;

/**
 * Windows of text lines to load at `timeMs`, the most urgent first: the current one, the next
 * one, and the one before while a line that started in it can still be on screen (the server
 * gives a line in the window it starts in).
 */
export function textWindowsAt(timeMs: number, windowMs: number): number[] {
  const time = Math.max(0, timeMs);
  const current = Math.floor(time / windowMs);
  const before = current > 0 && time - current * windowMs < MAX_TEXT_CUE_MS;
  return [current, current + 1, ...(before ? [current - 1] : [])];
}

/**
 * The subtitle track really on screen, for Settings › Active Streams: the styled (ASS), image
 * (PGS) or text track the player draws, `''` when none shows (Off, a PGS track that failed, a
 * format the browser cannot show).
 */
export function shownSubtitleId(drawn: { ass?: string; pgs?: string; text?: string }): string {
  return drawn.ass ?? drawn.pgs ?? drawn.text ?? '';
}
