import { describe, expect, it } from 'vitest';
import {
  activePgsCues,
  jassubFontOptions,
  pgsCueKey,
  pgsCueRect,
  subtitleRenderKind,
  videoContentBox,
  windowsAround,
} from './subtitleRender';

describe('subtitleRenderKind', () => {
  it('routes each format to its renderer', () => {
    expect(subtitleRenderKind('ASS')).toBe('ass');
    expect(subtitleRenderKind('ssa')).toBe('ass');
    expect(subtitleRenderKind('PGS')).toBe('pgs');
    expect(subtitleRenderKind('HDMV_PGS_SUBTITLE')).toBe('pgs');
    for (const f of ['SRT', 'SUBRIP', 'WEBVTT', 'MOV_TEXT', 'TX3G'])
      expect(subtitleRenderKind(f)).toBe('text');
    for (const f of ['VOBSUB', 'DVD_SUBTITLE', 'DVB_SUBTITLE', '', undefined])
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

  it('loads named fonts on demand and unnamed ones up front', () => {
    const out = jassubFontOptions([
      font(0, 'Gandhi Sans', 'Regular'),
      font(1, 'Gandhi Sans', 'Bold'),
      font(2),
      font(3, '  '),
    ]);
    expect(out.availableFonts).toEqual({
      'gandhi sans': '/api/v1/media/m/fonts/0',
      'gandhi sans bold': '/api/v1/media/m/fonts/1',
    });
    expect(out.fonts).toEqual(['/api/v1/media/m/fonts/2', '/api/v1/media/m/fonts/3']);
  });

  it('keeps the first font of a family when an attachment is repeated', () => {
    const out = jassubFontOptions([font(0, 'Arial'), font(1, 'arial', 'Normal')]);
    expect(out.availableFonts).toEqual({ arial: '/api/v1/media/m/fonts/0' });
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
