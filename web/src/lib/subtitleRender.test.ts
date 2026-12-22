import { describe, expect, it } from 'vitest';
import {
  activePgsCues,
  jassubFontOptions,
  parseSubfamily,
  shownSubtitleId,
  pgsCueKey,
  pgsCueRect,
  subtitleRenderKind,
  videoContentBox,
  textWindowsAt,
  windowsAround,
} from './subtitleRender';

describe('subtitleRenderKind', () => {
  it('routes each format to its renderer', () => {
    expect(subtitleRenderKind('ASS')).toBe('ass');
    expect(subtitleRenderKind('ssa')).toBe('ass');
    expect(subtitleRenderKind('PGS')).toBe('pgs');
    expect(subtitleRenderKind('HDMV_PGS_SUBTITLE')).toBe('pgs');
    // DVD subtitles of an MKV: decoded to bitmaps by the server, drawn like PGS.
    expect(subtitleRenderKind('vobsub')).toBe('pgs');
    // Subtitles inside a TV recording: pictures, and teletext read as text.
    expect(subtitleRenderKind('DVB_SUBTITLE')).toBe('pgs');
    expect(subtitleRenderKind('DVB_TELETEXT')).toBe('text');
    for (const f of ['SRT', 'SUBRIP', 'WEBVTT', 'MOV_TEXT', 'TX3G'])
      expect(subtitleRenderKind(f)).toBe('text');
    for (const f of ['DVD_SUBTITLE', '', undefined])
      expect(subtitleRenderKind(f)).toBe('none');
  });
});

describe('jassubFontOptions', () => {
  const font = (index: number, family?: string, subfamily?: string) => ({
    index,
    filename: `f${index}.ttf`,
    mimeType: 'font/ttf',
    family,
    subfamily,
    url: `/api/v1/media/m/fonts/${index}`,
  });

  it('loads upright faces on demand under JASSUB weight names', () => {
    const out = jassubFontOptions([
      font(0, 'Gandhi Sans', 'Regular'),
      font(1, 'Gandhi Sans', 'Bold'),
      font(2, 'Gandhi Sans', 'Semi Bold'),
      font(3),
      font(4, '  '),
    ]);
    expect(out.availableFonts).toEqual({
      'gandhi sans regular': '/api/v1/media/m/fonts/0',
      'gandhi sans bold': '/api/v1/media/m/fonts/1',
      'gandhi sans semibold': '/api/v1/media/m/fonts/2',
      'gandhi sans': '/api/v1/media/m/fonts/0',
    });
    expect(out.fonts).toEqual(['/api/v1/media/m/fonts/3', '/api/v1/media/m/fonts/4']);
  });

  it('finds a family shipped without a regular face', () => {
    const out = jassubFontOptions([font(0, 'FansubFont', 'Medium')]);
    expect(out.availableFonts).toEqual({
      'fansubfont medium': '/api/v1/media/m/fonts/0',
      fansubfont: '/api/v1/media/m/fonts/0',
    });
  });

  it('loads italic faces up front, since JASSUB never asks for them by name', () => {
    const out = jassubFontOptions([
      font(0, 'Serif', 'Book'),
      font(1, 'Serif', 'Bold Italic'),
      font(2, 'OnlyItalic', 'Italic'),
    ]);
    expect(out.fonts).toEqual(['/api/v1/media/m/fonts/1', '/api/v1/media/m/fonts/2']);
    expect(out.availableFonts).toEqual({
      'serif regular': '/api/v1/media/m/fonts/0',
      serif: '/api/v1/media/m/fonts/0',
    });
  });

  it('keeps the first font of a family when an attachment is repeated', () => {
    const out = jassubFontOptions([font(0, 'Arial'), font(1, 'arial', 'Normal')]);
    expect(out.availableFonts).toEqual({
      'arial regular': '/api/v1/media/m/fonts/0',
      arial: '/api/v1/media/m/fonts/0',
    });
  });
});

describe('parseSubfamily', () => {
  it('maps subfamily names to JASSUB weights and slant', () => {
    expect(parseSubfamily('Bold Italic')).toEqual({ weight: 'bold', italic: true });
    expect(parseSubfamily('ExtraBold')).toEqual({ weight: 'extrabold', italic: false });
    expect(parseSubfamily('Demi-Bold')).toEqual({ weight: 'semibold', italic: false });
    expect(parseSubfamily('Heavy Oblique')).toEqual({ weight: 'black', italic: true });
    expect(parseSubfamily('Book')).toEqual({ weight: 'regular', italic: false });
    expect(parseSubfamily(undefined)).toEqual({ weight: 'regular', italic: false });
  });
});

describe('activePgsCues', () => {
  const cues = [
    { startMs: 1000, endMs: 2000, id: 'a' },
    { startMs: 2000, endMs: 3000, id: 'b' },
  ];

  it('uses inclusive start and exclusive end', () => {
    expect(activePgsCues(cues, 999).map((c) => c.id)).toEqual([]);
    expect(activePgsCues(cues, 1000).map((c) => c.id)).toEqual(['a']);
    expect(activePgsCues(cues, 2000).map((c) => c.id)).toEqual(['b']);
    expect(activePgsCues(cues, 3000).map((c) => c.id)).toEqual([]);
  });

  it('applies the sync offset (positive = later)', () => {
    expect(activePgsCues(cues, 1200, 500).map((c) => c.id)).toEqual([]);
    expect(activePgsCues(cues, 1600, 500).map((c) => c.id)).toEqual(['a']);
    expect(activePgsCues(cues, 600, -500).map((c) => c.id)).toEqual(['a']);
  });
});

describe('videoContentBox', () => {
  it('letterboxes a scope picture in a 16:9 element', () => {
    expect(videoContentBox(1920, 1080, 1920, 800)).toEqual({
      x: 0,
      y: 140,
      width: 1920,
      height: 800,
    });
  });

  it('pillarboxes a 16:9 picture in a wide element', () => {
    expect(videoContentBox(2560, 1080, 1920, 1080)).toEqual({
      x: 320,
      y: 0,
      width: 1920,
      height: 1080,
    });
  });

  it('uses the whole element before metadata', () => {
    expect(videoContentBox(800, 600, 0, 0)).toEqual({ x: 0, y: 0, width: 800, height: 600 });
  });
});

describe('pgsCueRect', () => {
  it('scales the presentation rectangle into the picture box', () => {
    const cue = { canvasWidth: 1920, canvasHeight: 1080, x: 480, y: 900, width: 960, height: 120 };
    expect(pgsCueRect(cue, { x: 0, y: 60, width: 960, height: 540 })).toEqual({
      x: 240,
      y: 510,
      width: 480,
      height: 60,
    });
  });
});

describe('pgsCueKey', () => {
  it('tells apart two objects of the same composition', () => {
    const a = { startMs: 5, x: 0, y: 10, width: 4, height: 2 };
    expect(pgsCueKey(a)).not.toBe(pgsCueKey({ ...a, y: 900 }));
    expect(pgsCueKey(a)).toBe(pgsCueKey({ ...a }));
  });
});

describe('windowsAround', () => {
  it('keeps one window back and two ahead', () => {
    expect(windowsAround(0, 120_000)).toEqual([0, 1, 2]);
    expect(windowsAround(250_000, 120_000)).toEqual([1, 2, 3, 4]);
  });
});

describe('textWindowsAt', () => {
  const at = (timeMs: number) => textWindowsAt(timeMs, 120_000);

  it('asks for the current window first, then the next one', () => {
    expect(at(0)).toEqual([0, 1]);
    expect(at(200_000)).toEqual([1, 2]);
  });

  it('adds the window before while a line of it can still be on screen', () => {
    // A line from 1:58 to 2:02, with the track picked at 2:01.
    expect(at(121_000)).toEqual([1, 2, 0]);
    expect(at(179_999)).toEqual([1, 2, 0]);
    expect(at(180_000)).toEqual([1, 2]);
  });

  it('starts at 0 when the sync offset moves the time before the film', () => {
    expect(at(-3_000)).toEqual([0, 1]);
  });
});

describe('shownSubtitleId', () => {
  it('names the track drawn, or none', () => {
    expect(shownSubtitleId({ pgs: 'p1' })).toBe('p1');
    expect(shownSubtitleId({ text: 't1' })).toBe('t1');
    expect(shownSubtitleId({ ass: 'a1' })).toBe('a1');
    // Off, a failed PGS track or a format the browser cannot show: nothing drawn.
    expect(shownSubtitleId({})).toBe('');
  });
});
