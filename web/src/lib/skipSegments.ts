import type { SkipSegment, SkipSegmentKind } from '@/api/types';

/** The button disappears this many seconds before the segment ends (nothing left to skip). */
const END_MARGIN_SECONDS = 2;

/** The segment playing at `time`, if there is still something worth skipping. */
export function activeSkipSegment(
  segments: readonly SkipSegment[] | undefined,
  time: number,
): SkipSegment | undefined {
  return segments?.find(
    (s) => time >= s.startSeconds && time < s.endSeconds - END_MARGIN_SECONDS,
  );
}

const LABELS: Record<SkipSegmentKind, string> = {
  recap: 'Skip Recap',
  intro: 'Skip Intro',
  credits: 'Skip Credits',
  preview: 'Skip Preview',
};

export function skipLabel(kind: SkipSegmentKind): string {
  return LABELS[kind];
}

/** Only the start of a video is skipped on its own; credits keep a button (people stay for scenes). */
export function isAutoSkippable(kind: SkipSegmentKind): boolean {
  return kind === 'intro' || kind === 'recap';
}

const AUTO_SKIP_KEY = 'caramel.autoSkipIntro';

export function readAutoSkipIntro(): boolean {
  try {
    return window.localStorage.getItem(AUTO_SKIP_KEY) === '1';
  } catch {
    return false;
  }
}

export function writeAutoSkipIntro(enabled: boolean): void {
  try {
    if (enabled) window.localStorage.setItem(AUTO_SKIP_KEY, '1');
    else window.localStorage.removeItem(AUTO_SKIP_KEY);
  } catch {
    // Private browsing: the choice just isn't remembered.
  }
}
