// Playback Stats overlay and Settings › Server: only real figures, a dash when a value is
// unknown (CAR-366). Before, the web app wrote made-up numbers (18.4 MB, 0.3% CPU, 18.4 s).

const UNKNOWN = '—';

/** Caramel's memory as the server reports it. The server sends 0 when the system does not say. */
export function formatRam(mb: number | undefined): string {
  if (mb === undefined || !Number.isFinite(mb) || mb <= 0) return UNKNOWN;
  return `${Math.round(mb)} MB RAM`;
}

/** Seconds buffered ahead of `currentTime`, 0 in a gap, undefined without a video. */
export function bufferAheadSeconds(buffered: TimeRanges | undefined, currentTime: number): number | undefined {
  if (!buffered) return undefined;
  for (let i = 0; i < buffered.length; i += 1) {
    if (buffered.start(i) <= currentTime && currentTime <= buffered.end(i)) {
      return Math.max(0, buffered.end(i) - currentTime);
    }
  }
  return 0;
}

/** Frames the browser dropped since the video started, undefined when it does not say. */
export function droppedFrames(video: HTMLVideoElement | null): number | undefined {
  if (!video || typeof video.getVideoPlaybackQuality !== 'function') return undefined;
  return video.getVideoPlaybackQuality().droppedVideoFrames;
}

export function formatBuffer(seconds: number | undefined): string {
  return seconds === undefined ? UNKNOWN : `${seconds.toFixed(1)} s`;
}

export function formatDropped(frames: number | undefined): string {
  return frames === undefined ? UNKNOWN : String(frames);
}

/** Any text from the server status, a dash when it is missing or empty. */
export function orDash(value: string | undefined | null): string {
  return value ? value : UNKNOWN;
}
