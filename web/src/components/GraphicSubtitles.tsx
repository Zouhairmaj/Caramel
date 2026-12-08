import { useEffect, useRef, type RefObject } from 'react';
import { caramelApi } from '@/api/client';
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
  const instanceRef = useRef<{ timeOffset: number } | null>(null);
  const offsetRef = useRef(offsetSeconds);
  offsetRef.current = offsetSeconds;
  const onFailureRef = useRef(onFailure);
  onFailureRef.current = onFailure;

  useEffect(() => {
    const video = videoRef.current;
    const layer = layerRef.current;
    if (!video || !layer) return;
    let cancelled = false;
    let instance: { destroy: () => Promise<void>; timeOffset: number } | null = null;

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
    if (instanceRef.current) instanceRef.current.timeOffset = -offsetSeconds;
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

/**
 * Blu-ray PGS subtitles: the server decodes each composition to a PNG, this draws the ones on
 * screen onto a canvas laid over the picture (letterbox bars excluded), redrawn only when the
 * set of visible bitmaps or the player size changes.
 */
export function PgsSubtitles({ videoRef, mediaId, trackId, offsetSeconds, onFailure }: Props) {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const offsetRef = useRef(offsetSeconds);
  offsetRef.current = offsetSeconds;
  const onFailureRef = useRef(onFailure);
  onFailureRef.current = onFailure;
  const redrawRef = useRef<() => void>(() => undefined);

  useEffect(() => {
    const video = videoRef.current;
    const canvas = canvasRef.current;
    const ctx = canvas?.getContext('2d');
    if (!video || !canvas || !ctx) return;

    let cancelled = false;
    let failures = 0;
    const windows = new Map<number, LoadedCue[]>();
    const loading = new Set<number>();
    let drawnSignature = '';
    let frame = 0;

    const ensureWindows = () => {
      const wanted = windowsAround(video.currentTime * 1000, PGS_WINDOW_MS);
      // Free bitmaps far from the playhead (a seek across the film keeps memory flat).
      for (const [w, cues] of windows) {
        if (wanted.includes(w)) continue;
        for (const cue of cues) cue.bitmap?.close();
        windows.delete(w);
      }
      for (const w of wanted) {
        if (windows.has(w) || loading.has(w)) continue;
        loading.add(w);
        caramelApi
          .getPgsCues(mediaId, trackId, w * PGS_WINDOW_MS, (w + 1) * PGS_WINDOW_MS)
          .then(async (cues) => {
            const loaded: LoadedCue[] = await Promise.all(
              cues.map(async (cue) => ({
                ...cue,
                key: pgsCueKey(cue),
                bitmap: await decodeBitmap(cue.pngBase64).catch(() => undefined),
                pngBase64: '',
              })),
            );
            if (cancelled || !windowsAround(video.currentTime * 1000, PGS_WINDOW_MS).includes(w)) {
              for (const cue of loaded) cue.bitmap?.close();
              return;
            }
            windows.set(w, loaded);
            drawnSignature = '';
          })
          .catch(() => {
            // Kept as an empty window: no request storm on every frame for a broken track.
            windows.set(w, []);
            failures += 1;
            if (failures === 3) onFailureRef.current?.();
          })
          .finally(() => loading.delete(w));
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

      const timeMs = video.currentTime * 1000;
      const seen = new Set<string>();
      const active = activePgsCues(
        Array.from(windows.values()).flat(),
        timeMs,
        offsetRef.current * 1000,
      ).filter((cue) => cue.bitmap && !seen.has(cue.key) && seen.add(cue.key));
      const signature = active.map((c) => c.key).join('|');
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
    redrawRef.current = () => {
      drawnSignature = '\u0000';
      draw();
    };

    const loop = () => {
      draw();
      frame = requestAnimationFrame(loop);
    };
    ensureWindows();
    loop();
    video.addEventListener('timeupdate', ensureWindows);
    video.addEventListener('seeking', ensureWindows);

    return () => {
      cancelled = true;
      cancelAnimationFrame(frame);
      video.removeEventListener('timeupdate', ensureWindows);
      video.removeEventListener('seeking', ensureWindows);
      for (const cues of windows.values()) for (const cue of cues) cue.bitmap?.close();
      windows.clear();
      ctx.clearRect(0, 0, canvas.width, canvas.height);
      redrawRef.current = () => undefined;
    };
  }, [videoRef, mediaId, trackId]);

  useEffect(() => {
    redrawRef.current();
  }, [offsetSeconds]);

  return (
    <canvas
      ref={canvasRef}
      className="pointer-events-none absolute inset-0 h-full w-full"
      aria-hidden="true"
    />
  );
}
