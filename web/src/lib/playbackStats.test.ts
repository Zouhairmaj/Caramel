import { describe, expect, it } from 'vitest';
import { bufferAheadSeconds, droppedFrames, formatBuffer, formatDropped, formatRam } from './playbackStats';

function ranges(list: Array<[number, number]>): TimeRanges {
  return {
    length: list.length,
    start: (i: number) => list[i][0],
    end: (i: number) => list[i][1],
  } as TimeRanges;
}

describe('formatRam', () => {
  it('shows a dash when the server gave nothing or 0 (unknown)', () => {
    expect(formatRam(undefined)).toBe('—');
    expect(formatRam(0)).toBe('—');
    expect(formatRam(Number.NaN)).toBe('—');
  });
  it('shows the real figure', () => {
    expect(formatRam(23)).toBe('23 MB RAM');
  });
});

describe('bufferAheadSeconds', () => {
  it('reads the range that holds the play position', () => {
    expect(bufferAheadSeconds(ranges([[0, 10], [20, 42.5]]), 25)).toBeCloseTo(17.5);
  });
  it('is 0 when the position is in a gap', () => {
    expect(bufferAheadSeconds(ranges([[0, 10], [20, 30]]), 15)).toBe(0);
  });
  it('is undefined without a video', () => {
    expect(bufferAheadSeconds(undefined, 0)).toBeUndefined();
  });
});

describe('droppedFrames', () => {
  it('uses getVideoPlaybackQuality when the browser has it', () => {
    const video = { getVideoPlaybackQuality: () => ({ droppedVideoFrames: 4 }) } as unknown as HTMLVideoElement;
    expect(droppedFrames(video)).toBe(4);
  });
  it('is undefined when the browser does not say', () => {
    expect(droppedFrames({} as HTMLVideoElement)).toBeUndefined();
    expect(droppedFrames(null)).toBeUndefined();
  });
});

describe('format helpers', () => {
  it('formats known values and dashes unknown ones', () => {
    expect(formatBuffer(18.44)).toBe('18.4 s');
    expect(formatBuffer(undefined)).toBe('—');
    expect(formatDropped(0)).toBe('0');
    expect(formatDropped(undefined)).toBe('—');
  });
});
