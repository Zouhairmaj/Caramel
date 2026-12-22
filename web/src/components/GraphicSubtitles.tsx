import { useEffect, useRef, type RefObject } from 'react';
import { ApiHttpError, caramelApi } from '@/api/client';
import {
  activePgsCues,
  jassubFontOptions,
  pgsCueKey,
  pgsCueRect,
  videoContentBox,
  windowsAround,
  type PgsCue,
} from '@/lib/subtitleRender';

/** PGS bitmaps are fetched in windows of this length as playback advances. */
const PGS_WINDOW_MS = 120_000;

interface Props {
  videoRef: RefObject<HTMLVideoElement | null>;
  /** The media record that owns the file (the episode for a series). */
  mediaId: string;
  trackId: string;
  /** Sync offset in seconds (positive = subtitles later). */
  offsetSeconds: number;
  /** Called once when the renderer cannot run here, so the player can fall back to plain text. */
  onFailure?: () => void;
}

/**
 * Styled ASS/SSA subtitles drawn by JASSUB (libass in WebAssembly) with the MKV's own fonts.
 * The canvas is created here rather than by React: JASSUB moves it to a worker and removes it
 * on destroy. It sits in a full-size layer above the player scrims, which would dim it.
 */
export function AssSubtitles({ videoRef, mediaId, trackId, offsetSeconds, onFailure }: Props) {
  const layerRef = useRef<HTMLDivElement>(null);
  const instanceRef = useRef<{ timeOffset: number; resize: (force?: boolean) => Promise<void> } | null>(null);
  const offsetRef = useRef(offsetSeconds);
  offsetRef.current = offsetSeconds;
  const onFailureRef = useRef(onFailure);
  onFailureRef.current = onFailure;

  useEffect(() => {
    const video = videoRef.current;
    const layer = layerRef.current;
    if (!video || !layer) return;
    let cancelled = false;
    let instance: InstanceType<typeof import('jassub').default> | null = null;

    void (async () => {
      try {
        const [{ default: JASSUB }, fonts] = await Promise.all([
          import('jassub'),
          caramelApi.getMediaFonts(mediaId).catch(() => []),
        ]);
        if (cancelled) return;
        const canvas = document.createElement('canvas');
        canvas.style.position = 'absolute';
        canvas.style.pointerEvents = 'none';
        layer.appendChild(canvas);
        const created = new JASSUB({
          video,
          canvas,
          subUrl: caramelApi.assSubtitleUrl(mediaId, trackId),
          ...jassubFontOptions(fonts),
          // Nothing leaves the server: no Google Fonts lookups, only local and embedded fonts.
          queryFonts: 'local',
          // JASSUB adds this to the video time; a positive player offset shows subtitles later.
          timeOffset: -offsetRef.current,
        });
        instance = created;
        instanceRef.current = created;
        await created.ready;
        // Without an explicit size the canvas waits for the next resize to line up with the picture.
        if (!cancelled) await created.resize(true);
      } catch {
        if (!cancelled) onFailureRef.current?.();
      }
    })();

    return () => {
      cancelled = true;
      instanceRef.current = null;
      void instance?.destroy().catch(() => undefined);
    };
  }, [videoRef, mediaId, trackId]);

  useEffect(() => {
    const instance = instanceRef.current;
    if (!instance) return;
    instance.timeOffset = -offsetSeconds;
    // JASSUB redraws on video frames only: repaint now so a paused picture follows the offset.
    void instance.resize(true).catch(() => undefined);
  }, [offsetSeconds]);

  return <div ref={layerRef} className="pointer-events-none absolute inset-0" aria-hidden="true" />;
}

interface LoadedCue extends PgsCue {
  key: string;
  bitmap?: ImageBitmap;
}

async function decodeBitmap(pngBase64: string): Promise<ImageBitmap> {
  const bytes = Uint8Array.from(atob(pngBase64), (c) => c.charCodeAt(0));
  return createImageBitmap(new Blob([bytes], { type: 'image/png' }));
}

/** Wait before asking again for a window whose request failed for a passing reason. */
const PGS_RETRY_MS = 5_000;
/** Consecutive failed windows after which the track is reported as broken. */
const PGS_MAX_FAILURES = 3;

/** A track the server says it cannot decode: asking again will not help. */
function isPermanentPgsError(err: unknown): boolean {
  return err instanceof ApiHttpError && [400, 403, 415].includes(err.status);
}

/** Load order: the window on screen first, then the next one, then the rest. */
function loadOrder(wanted: number[], current: number): number[] {
  return [...wanted].sort((a, b) => {
    const rank = (w: number) => (w === current ? 0 : w === current + 1 ? 1 : 2 + Math.abs(w - current));
    return rank(a) - rank(b);
  });
}

/**
 * Bitmap subtitles (Blu-ray PGS, DVD VobSub, DVB): the server decodes each picture to a PNG, this
 * draws the ones on screen onto a canvas laid over the picture (letterbox bars excluded). It redraws only when
 * the visible bitmaps, the player size or the picture size change, and runs a frame loop only
 * while the video plays. Requests for windows no longer needed are cancelled, so scrubbing does
 * not pile decode jobs up on the server.
 */
export function PgsSubtitles({ videoRef, mediaId, trackId, offsetSeconds, onFailure }: Props) {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const offsetRef = useRef(offsetSeconds);
  offsetRef.current = offsetSeconds;
  const onFailureRef = useRef(onFailure);
  onFailureRef.current = onFailure;
  const refreshRef = useRef<() => void>(() => undefined);

  useEffect(() => {
    const video = videoRef.current;
    const canvas = canvasRef.current;
    const ctx = canvas?.getContext('2d');
    if (!video || !canvas || !ctx) return;

    let cancelled = false;
    let failures = 0;
    const windows = new Map<number, LoadedCue[]>();
    const inFlight = new Map<number, AbortController>();
    const retryAfter = new Map<number, number>();
    let drawnSignature = '';
    let frame = 0;

    /** Subtitle time on screen now: the sync offset shifts which cues (and windows) are due. */
    const subtitleTimeMs = () => video.currentTime * 1000 - offsetRef.current * 1000;

    const ensureWindows = () => {
      const timeMs = subtitleTimeMs();
      const wanted = windowsAround(timeMs, PGS_WINDOW_MS);
      // Free bitmaps far from the playhead (a seek across the film keeps memory flat) and
      // cancel requests that are no longer needed.
      for (const [w, cues] of windows) {
        if (wanted.includes(w)) continue;
        for (const cue of cues) cue.bitmap?.close();
        windows.delete(w);
      }
      for (const [w, controller] of inFlight) {
        if (wanted.includes(w)) continue;
        controller.abort();
        inFlight.delete(w);
      }
      const current = Math.max(0, Math.floor(timeMs / PGS_WINDOW_MS));
      for (const w of loadOrder(wanted, current)) {
        if (windows.has(w) || inFlight.has(w)) continue;
        if ((retryAfter.get(w) ?? 0) > Date.now()) continue;
        const controller = new AbortController();
        inFlight.set(w, controller);
        caramelApi
          .getPgsCues(mediaId, trackId, w * PGS_WINDOW_MS, (w + 1) * PGS_WINDOW_MS, controller.signal)
          .then(async (cues) => {
            const loaded: LoadedCue[] = await Promise.all(
              cues.map(async (cue) => ({
                ...cue,
                key: pgsCueKey(cue),
                bitmap: await decodeBitmap(cue.pngBase64).catch(() => undefined),
                pngBase64: '',
              })),
            );
            if (cancelled || controller.signal.aborted) {
              for (const cue of loaded) cue.bitmap?.close();
              return;
            }
            failures = 0;
            retryAfter.delete(w);
            windows.set(w, loaded);
            draw();
          })
          .catch((err: unknown) => {
            if (cancelled || controller.signal.aborted) return;
            if (isPermanentPgsError(err)) {
              windows.set(w, []); // never asked again for this playback
              // The server refuses this track itself (400/403/415), not one slow window:
              // say so now. A short video has one or two windows and would never reach
              // the retry limit, leaving the viewer with no subtitles and no explanation.
              if (failures < PGS_MAX_FAILURES) {
                failures = PGS_MAX_FAILURES;
                onFailureRef.current?.();
              }
              return;
            }
            retryAfter.set(w, Date.now() + PGS_RETRY_MS); // a slow NAS or a network blip
            failures += 1;
            if (failures === PGS_MAX_FAILURES) onFailureRef.current?.();
          })
          .finally(() => {
            if (inFlight.get(w) === controller) inFlight.delete(w);
          });
      }
    };

    const draw = () => {
      const width = canvas.clientWidth;
      const height = canvas.clientHeight;
      const dpr = window.devicePixelRatio || 1;
      const pixelWidth = Math.round(width * dpr);
      const pixelHeight = Math.round(height * dpr);
      const resized = canvas.width !== pixelWidth || canvas.height !== pixelHeight;
      if (resized) {
        canvas.width = pixelWidth;
        canvas.height = pixelHeight;
      }

      const seen = new Set<string>();
      const active: LoadedCue[] = [];
      for (const cues of windows.values()) {
        for (const cue of activePgsCues(cues, subtitleTimeMs())) {
          if (!cue.bitmap || seen.has(cue.key)) continue;
          seen.add(cue.key);
          active.push(cue);
        }
      }
      // The picture size is part of it: bitmaps drawn before metadata must move once it arrives.
      const signature = `${video.videoWidth}x${video.videoHeight}|${active.map((c) => c.key).join('|')}`;
      if (!resized && signature === drawnSignature) return;
      drawnSignature = signature;

      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      ctx.clearRect(0, 0, width, height);
      const box = videoContentBox(width, height, video.videoWidth, video.videoHeight);
      ctx.imageSmoothingQuality = 'high';
      for (const cue of active) {
        const r = pgsCueRect(cue, box);
        ctx.drawImage(cue.bitmap as ImageBitmap, r.x, r.y, r.width, r.height);
      }
    };

    const loop = () => {
      draw();
      frame = video.paused || video.ended ? 0 : requestAnimationFrame(loop);
    };
    const start = () => {
      if (!frame) loop();
    };
    const refresh = () => {
      ensureWindows();
      draw();
    };
    refreshRef.current = refresh;

    const resizeObserver = new ResizeObserver(() => draw());
    resizeObserver.observe(canvas);
    video.addEventListener('play', start);
    video.addEventListener('timeupdate', ensureWindows);
    video.addEventListener('seeking', refresh);
    video.addEventListener('seeked', refresh);
    video.addEventListener('loadedmetadata', draw);
    video.addEventListener('resize', draw);
    refresh();
    start();

    return () => {
      cancelled = true;
      cancelAnimationFrame(frame);
      resizeObserver.disconnect();
      video.removeEventListener('play', start);
      video.removeEventListener('timeupdate', ensureWindows);
      video.removeEventListener('seeking', refresh);
      video.removeEventListener('seeked', refresh);
      video.removeEventListener('loadedmetadata', draw);
      video.removeEventListener('resize', draw);
      for (const controller of inFlight.values()) controller.abort();
      for (const cues of windows.values()) for (const cue of cues) cue.bitmap?.close();
      windows.clear();
      ctx.clearRect(0, 0, canvas.width, canvas.height);
      refreshRef.current = () => undefined;
    };
  }, [videoRef, mediaId, trackId]);

  useEffect(() => {
    refreshRef.current();
  }, [offsetSeconds]);

  return (
    <canvas
      ref={canvasRef}
      className="pointer-events-none absolute inset-0 h-full w-full"
      aria-hidden="true"
    />
  );
}
