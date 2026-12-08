import { useEffect, useState } from 'react';
import { formatDuration } from '@/api/types';

/** Server thumbnails sit on a 10 s grid (`TRICKPLAY_INTERVAL_SECS` in caramel-streamer). */
const THUMBNAIL_INTERVAL_SECONDS = 10;
const THUMBNAIL_WIDTH = 320;
/** Debounce image requests while sweeping across the progress bar so a 2 h scrub never floods the NAS. */
const THUMBNAIL_DEBOUNCE_MS = 120;

export function scrubThumbnailUrl(mediaId: string, seconds: number): string {
  const slot = Math.max(0, Math.floor(seconds / THUMBNAIL_INTERVAL_SECONDS));
  const t = slot * THUMBNAIL_INTERVAL_SECONDS;
  return `/api/v1/media/${encodeURIComponent(mediaId)}/thumbnail?t=${t}&w=${THUMBNAIL_WIDTH}`;
}

interface ScrubPreviewProps {
  mediaId: string | undefined;
  /** Time under the pointer (or the drag position), in seconds. */
  seconds: number;
  /** Horizontal position along the scrubber, 0–100. */
  percent: number;
}

/**
 * Small frame preview above the scrubber while hovering or dragging (CAR-71).
 * The image comes from the nearest keyframe; when the server has none yet (or the
 * file cannot be decoded) only the time label is shown.
 */
export function ScrubPreview({ mediaId, seconds, percent }: ScrubPreviewProps) {
  const targetUrl = mediaId ? scrubThumbnailUrl(mediaId, seconds) : undefined;
  const [debouncedUrl, setDebouncedUrl] = useState<string | undefined>(undefined);
  const [failedUrl, setFailedUrl] = useState<string | undefined>(undefined);
  const [loadedUrl, setLoadedUrl] = useState<string | undefined>(undefined);

  useEffect(() => {
    if (!targetUrl) {
      setDebouncedUrl(undefined);
      return;
    }
    const timer = window.setTimeout(() => {
      setDebouncedUrl(targetUrl);
    }, THUMBNAIL_DEBOUNCE_MS);
    return () => window.clearTimeout(timer);
  }, [targetUrl]);

  const showImage = Boolean(debouncedUrl) && failedUrl !== debouncedUrl;

  // Forget a failure once the pointer settles on another slot.
  useEffect(() => {
    if (failedUrl && failedUrl !== debouncedUrl) setFailedUrl(undefined);
  }, [debouncedUrl, failedUrl]);

  // Keep the preview inside the player on both edges.
  const left = `clamp(88px, ${percent}%, calc(100% - 88px))`;

  return (
    <div
      className="pointer-events-none absolute bottom-6 z-20 flex -translate-x-1/2 flex-col items-center gap-1.5"
      style={{ left }}
      aria-hidden="true"
    >
      {showImage && (
        <div className="aspect-video w-44 overflow-hidden rounded-md bg-black/80 shadow-[0_4px_18px_rgba(0,0,0,0.6)] ring-1 ring-white/15">
          <img
            src={debouncedUrl}
            alt=""
            decoding="async"
            onLoad={() => setLoadedUrl(debouncedUrl)}
            onError={() => setFailedUrl(debouncedUrl)}
            className={`h-full w-full object-cover transition-opacity duration-150 ${
              loadedUrl === debouncedUrl ? 'opacity-100' : 'opacity-60'
            }`}
          />
        </div>
      )}
      <span className="rounded bg-black/75 px-1.5 py-0.5 font-mono text-[12px] text-white">
        {formatDuration(seconds)}
      </span>
    </div>
  );
}
