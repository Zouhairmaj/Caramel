import { useNavigate, useParams, useSearch } from '@tanstack/react-router';
import {
  ArrowLeft,
  Check,
  CheckCircle2,
  Maximize,
  Minimize,
  Pause,
  Play,
  RotateCcw,
  RotateCw,
  Subtitles,
  Volume2,
  VolumeX,
} from 'lucide-react';
import { useCallback, useEffect, useRef, useState } from 'react';
import { useMediaItem, useUpdateProgress } from '@/api/queries';
import { formatDuration } from '@/api/types';
import { MediaArtwork } from '@/components/MediaArtwork';

export function PlayerPage() {
  const { id } = useParams({ from: '/play/$id' });
  const search = useSearch({ from: '/play/$id' });
  const navigate = useNavigate();

  const { data: item } = useMediaItem(id);
  const { mutate: saveProgress } = useUpdateProgress();

  const containerRef = useRef<HTMLDivElement>(null);
  const videoRef = useRef<HTMLVideoElement>(null);
  const hideHudTimerRef = useRef<number | null>(null);

  const [isPlaying, setIsPlaying] = useState(true);
  const [currentTime, setCurrentTime] = useState(0);
  const [duration, setDuration] = useState(0);
  const [volume, setVolume] = useState(0.85);
  const [muted, setMuted] = useState(false);
  const [isFullscreen, setIsFullscreen] = useState(false);
  const [hudVisible, setHudVisible] = useState(true);
  const [trackMenuOpen, setTrackMenuOpen] = useState(false);
  const [selectedAudioId, setSelectedAudioId] = useState<string>('');
  const [selectedSubtitleId, setSelectedSubtitleId] = useState<string>('off');
  const [hasRealStream, setHasRealStream] = useState(false);

  // Initialize state from loaded media item & route search params
  useEffect(() => {
    if (!item) return;
    setDuration(item.durationSeconds);
    setCurrentTime(item.progressSeconds ?? 0);
    setHasRealStream(Boolean(item.streamUrl));

    const defaultAudio =
      item.audioTracks.find((t) => t.id === search.audio) ??
      item.audioTracks.find((t) => t.isDefault) ??
      item.audioTracks[0];
    const defaultSub =
      item.subtitleTracks.find((t) => t.id === search.sub) ??
      item.subtitleTracks.find((t) => t.isDefault) ??
      item.subtitleTracks[0];

    setSelectedAudioId(defaultAudio?.id ?? '');
    setSelectedSubtitleId(defaultSub?.id ?? 'off');
  }, [item, search.audio, search.sub]);

  // Auto-hide HUD while playing
  const revealHud = useCallback(() => {
    setHudVisible(true);
    if (hideHudTimerRef.current) {
      window.clearTimeout(hideHudTimerRef.current);
    }
    if (isPlaying && !trackMenuOpen) {
      hideHudTimerRef.current = window.setTimeout(() => {
        setHudVisible(false);
      }, 3000);
    }
  }, [isPlaying, trackMenuOpen]);

  useEffect(() => {
    revealHud();
    return () => {
      if (hideHudTimerRef.current) {
        window.clearTimeout(hideHudTimerRef.current);
      }
    };
  }, [revealHud]);

  // Preview timer when no backend stream URL is attached yet
  useEffect(() => {
    if (hasRealStream || !isPlaying || duration <= 0) return;
    const interval = window.setInterval(() => {
      setCurrentTime((prev) => {
        if (prev + 1 >= duration) {
          setIsPlaying(false);
          return duration;
        }
        return prev + 1;
      });
    }, 1000);
    return () => window.clearInterval(interval);
  }, [hasRealStream, isPlaying, duration]);

  // Persist progress periodically
  useEffect(() => {
    if (!item || currentTime <= 0) return;
    const handle = window.setTimeout(() => {
      saveProgress({ mediaId: item.id, progressSeconds: currentTime });
    }, 1500);
    return () => window.clearTimeout(handle);
  }, [item, currentTime, saveProgress]);

  const togglePlay = useCallback(() => {
    const video = videoRef.current;
    if (hasRealStream && video) {
      if (video.paused) {
        void video.play();
        setIsPlaying(true);
      } else {
        video.pause();
        setIsPlaying(false);
      }
    } else {
      setIsPlaying((prev) => !prev);
    }
    revealHud();
  }, [hasRealStream, revealHud]);

  const seekTo = useCallback(
    (nextSeconds: number) => {
      const clamped = Math.max(0, Math.min(duration, nextSeconds));
      setCurrentTime(clamped);
      if (hasRealStream && videoRef.current) {
        videoRef.current.currentTime = clamped;
      }
      revealHud();
    },
    [duration, hasRealStream, revealHud],
  );

  const toggleMute = useCallback(() => {
    setMuted((prev) => {
      const next = !prev;
      if (videoRef.current) videoRef.current.muted = next;
      return next;
    });
    revealHud();
  }, [revealHud]);

  const handleVolumeChange = (nextVal: number) => {
    setVolume(nextVal);
    setMuted(nextVal === 0);
    if (videoRef.current) {
      videoRef.current.volume = nextVal;
      videoRef.current.muted = nextVal === 0;
    }
  };

  const toggleFullscreen = useCallback(() => {
    const el = containerRef.current;
    if (!el) return;
    if (!document.fullscreenElement) {
      void el.requestFullscreen?.();
    } else {
      void document.exitFullscreen?.();
    }
    revealHud();
  }, [revealHud]);

  useEffect(() => {
    const onFullscreenChange = () => {
      setIsFullscreen(Boolean(document.fullscreenElement));
    };
    document.addEventListener('fullscreenchange', onFullscreenChange);
    return () => document.removeEventListener('fullscreenchange', onFullscreenChange);
  }, []);

  // Cinema keyboard shortcuts: Space, Left/Right (+/-10s), M (mute), F (fullscreen), Escape
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (
        event.target instanceof HTMLInputElement ||
        event.target instanceof HTMLTextAreaElement
      ) {
        return;
      }

      if (event.code === 'Space') {
        event.preventDefault();
        togglePlay();
      } else if (event.key === 'ArrowRight') {
        event.preventDefault();
        seekTo(currentTime + 10);
      } else if (event.key === 'ArrowLeft') {
        event.preventDefault();
        seekTo(currentTime - 10);
      } else if (event.key.toLowerCase() === 'm') {
        event.preventDefault();
        toggleMute();
      } else if (event.key.toLowerCase() === 'f') {
        event.preventDefault();
        toggleFullscreen();
      } else if (event.key === 'Escape' && trackMenuOpen) {
        event.preventDefault();
        setTrackMenuOpen(false);
      }
    };

    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [currentTime, seekTo, toggleFullscreen, toggleMute, togglePlay, trackMenuOpen]);

  const progressPct = duration > 0 ? Math.min(100, (currentTime / duration) * 100) : 0;
  const activeSubtitle = item?.subtitleTracks.find((t) => t.id === selectedSubtitleId);

  if (!item) {
    return (
      <div className="flex h-screen items-center justify-center bg-black text-white">
        <div className="h-8 w-8 animate-spin rounded-full border-2 border-white/15 border-t-[#F0A04B]" />
      </div>
    );
  }

  return (
    <div
      ref={containerRef}
      onMouseMove={revealHud}
      onClick={(e) => {
        if (e.target === e.currentTarget) {
          setTrackMenuOpen(false);
          togglePlay();
        }
      }}
      className={`relative h-screen w-screen overflow-hidden bg-black select-none ${
        hudVisible ? 'cursor-default' : 'cursor-none'
      }`}
    >
      {/* Native HTML5 Video Element */}
      <video
        ref={videoRef}
        src={item.streamUrl}
        autoPlay={Boolean(item.streamUrl)}
        playsInline
        onTimeUpdate={(e) => setCurrentTime(e.currentTarget.currentTime)}
        onLoadedMetadata={(e) => {
          if (e.currentTarget.duration > 0) {
            setDuration(e.currentTarget.duration);
          }
          if (item.progressSeconds && item.progressSeconds > 0) {
            e.currentTarget.currentTime = item.progressSeconds;
          }
        }}
        onError={() => setHasRealStream(false)}
        className={`h-full w-full object-contain ${hasRealStream ? 'block' : 'hidden'}`}
      />

      {/* Offline Cinema Canvas Fallback when backend stream URL isn't active yet */}
      {!hasRealStream && (
        <div
          className="absolute inset-0"
          onClick={() => {
            setTrackMenuOpen(false);
            togglePlay();
          }}
        >
          <MediaArtwork
            src={item.backdropUrl}
            alt={item.title}
            art={item.art}
            variant="backdrop"
            className={`transition-transform duration-700 ${isPlaying ? 'scale-[1.03]' : 'scale-100'}`}
          />
          <div className="absolute inset-0 bg-black/45" />

          {/* Preview subtitle line */}
          {activeSubtitle && activeSubtitle.id !== 'off' && (
            <div className="pointer-events-none absolute inset-x-0 bottom-32 flex justify-center px-6">
              <span className="rounded-lg bg-black/70 px-4 py-1.5 text-center text-base font-medium text-white/95 backdrop-blur-sm sm:text-lg">
                “{item.tagline}”
              </span>
            </div>
          )}
        </div>
      )}

      {/* Top Floating Cinema HUD */}
      <div
        className={`pointer-events-none absolute inset-x-0 top-0 z-20 bg-gradient-to-b from-black/80 via-black/35 to-transparent px-6 pt-6 pb-16 transition-opacity duration-300 sm:px-10 ${
          hudVisible ? 'opacity-100' : 'opacity-0'
        }`}
      >
        <div className="pointer-events-auto flex items-center justify-between gap-4">
          <div className="flex items-center gap-4">
            <button
              type="button"
              onClick={() => {
                saveProgress({ mediaId: item.id, progressSeconds: currentTime });
                void navigate({ to: '/media/$id', params: { id: item.id } });
              }}
              aria-label="Back to details"
              className="flex h-10 w-10 items-center justify-center rounded-full border border-white/15 bg-white/[0.08] text-white backdrop-blur-xl transition hover:bg-white/16"
            >
              <ArrowLeft className="h-5 w-5" />
            </button>
            <div>
              <h1 className="text-base font-semibold tracking-tight text-white sm:text-lg">
                {item.title}
              </h1>
              <p className="text-xs text-white/60">
                {item.specs.resolution} · {item.specs.hdr} · {item.specs.audioFormat} ·{' '}
                {item.specs.container}
              </p>
            </div>
          </div>

          {/* Direct Play indicator */}
          {item.specs.directPlay && (
            <div className="inline-flex items-center gap-1.5 rounded-full border border-[#5BC883]/35 bg-[#5BC883]/15 px-3.5 py-1.5 text-xs font-medium text-[#5BC883] backdrop-blur-xl">
              <CheckCircle2 className="h-3.5 w-3.5" />
              Direct Play
            </div>
          )}
        </div>
      </div>

      {/* Bottom Floating Cinema HUD */}
      <div
        className={`pointer-events-none absolute inset-x-0 bottom-0 z-20 bg-gradient-to-t from-black/90 via-black/55 to-transparent px-6 pt-20 pb-7 transition-opacity duration-300 sm:px-10 ${
          hudVisible ? 'opacity-100' : 'opacity-0'
        }`}
      >
        <div className="pointer-events-auto mx-auto max-w-6xl">
          {/* Seek Bar */}
          <div className="mb-4 flex items-center gap-3.5">
            <span className="w-14 text-right font-mono text-xs text-white/80">
              {formatDuration(currentTime)}
            </span>

            <div className="relative flex flex-1 items-center">
              <div className="h-1.5 w-full overflow-hidden rounded-full bg-white/20">
                <div
                  className="h-full rounded-full bg-[#F0A04B]"
                  style={{ width: `${progressPct}%` }}
                />
              </div>
              <input
                type="range"
                min={0}
                max={duration || 1}
                step={1}
                value={currentTime}
                onChange={(e) => seekTo(Number(e.target.value))}
                aria-label="Seek timeline"
                className="cinema-range absolute inset-0 h-5 w-full opacity-0 hover:opacity-100"
              />
            </div>

            <span className="w-14 font-mono text-xs text-white/60">
              -{formatDuration(Math.max(0, duration - currentTime))}
            </span>
          </div>

          {/* Controls Row */}
          <div className="flex items-center justify-between gap-4">
            {/* Left: Playback + Volume */}
            <div className="flex items-center gap-2 sm:gap-3">
              <button
                type="button"
                onClick={togglePlay}
                aria-label={isPlaying ? 'Pause' : 'Play'}
                className="flex h-11 w-11 items-center justify-center rounded-full bg-white text-[#0A0A0B] shadow-lg transition hover:bg-white/90"
              >
                {isPlaying ? (
                  <Pause className="h-5 w-5 fill-current" />
                ) : (
                  <Play className="ml-0.5 h-5 w-5 fill-current" />
                )}
              </button>

              <button
                type="button"
                onClick={() => seekTo(currentTime - 10)}
                aria-label="Rewind 10 seconds"
                className="flex h-9 w-9 items-center justify-center rounded-full border border-white/10 bg-white/[0.06] text-white/85 backdrop-blur-xl transition hover:bg-white/15 hover:text-white"
              >
                <RotateCcw className="h-4 w-4" />
              </button>

              <button
                type="button"
                onClick={() => seekTo(currentTime + 10)}
                aria-label="Forward 10 seconds"
                className="flex h-9 w-9 items-center justify-center rounded-full border border-white/10 bg-white/[0.06] text-white/85 backdrop-blur-xl transition hover:bg-white/15 hover:text-white"
              >
                <RotateCw className="h-4 w-4" />
              </button>

              {/* Volume */}
              <div className="ml-1 flex items-center gap-2 rounded-full border border-white/10 bg-white/[0.06] px-3 py-1.5 backdrop-blur-xl">
                <button
                  type="button"
                  onClick={toggleMute}
                  aria-label={muted ? 'Unmute' : 'Mute'}
                  className="text-white/85 transition hover:text-white"
                >
                  {muted || volume === 0 ? (
                    <VolumeX className="h-4 w-4" />
                  ) : (
                    <Volume2 className="h-4 w-4" />
                  )}
                </button>
                <input
                  type="range"
                  min={0}
                  max={1}
                  step={0.05}
                  value={muted ? 0 : volume}
                  onChange={(e) => handleVolumeChange(Number(e.target.value))}
                  aria-label="Volume"
                  className="cinema-range hidden h-1 w-20 accent-[#F0A04B] sm:block"
                />
              </div>
            </div>

            {/* Right: Audio/Subtitle Picker + Fullscreen */}
            <div className="relative flex items-center gap-2">
              <button
                type="button"
                onClick={() => setTrackMenuOpen((prev) => !prev)}
                aria-label="Audio and Subtitle tracks"
                className={`inline-flex items-center gap-2 rounded-full border px-3.5 py-2 text-xs font-medium backdrop-blur-xl transition ${
                  trackMenuOpen
                    ? 'border-[#F0A04B]/45 bg-[#F0A04B]/15 text-white'
                    : 'border-white/10 bg-white/[0.06] text-white/85 hover:bg-white/15 hover:text-white'
                }`}
              >
                <Subtitles className="h-4 w-4" />
                <span className="hidden sm:inline">Audio &amp; Subtitles</span>
              </button>

              <button
                type="button"
                onClick={toggleFullscreen}
                aria-label={isFullscreen ? 'Exit fullscreen' : 'Enter fullscreen'}
                className="flex h-9 w-9 items-center justify-center rounded-full border border-white/10 bg-white/[0.06] text-white/85 backdrop-blur-xl transition hover:bg-white/15 hover:text-white"
              >
                {isFullscreen ? (
                  <Minimize className="h-4 w-4" />
                ) : (
                  <Maximize className="h-4 w-4" />
                )}
              </button>

              {/* Track Picker Popover */}
              {trackMenuOpen && (
                <div className="absolute right-0 bottom-14 z-30 w-80 overflow-hidden rounded-2xl border border-white/12 bg-[#141416]/95 p-4 shadow-[0_24px_64px_rgba(0,0,0,0.8)] backdrop-blur-2xl">
                  <div>
                    <p className="mb-2 text-[11px] font-semibold tracking-wider text-white/45 uppercase">
                      Audio
                    </p>
                    <div className="space-y-1">
                      {item.audioTracks.map((track) => {
                        const active = track.id === selectedAudioId;
                        return (
                          <button
                            key={track.id}
                            type="button"
                            onClick={() => setSelectedAudioId(track.id)}
                            className={`flex w-full items-center justify-between rounded-lg px-2.5 py-2 text-left text-xs transition ${
                              active
                                ? 'bg-white/12 text-white'
                                : 'text-white/70 hover:bg-white/[0.06] hover:text-white'
                            }`}
                          >
                            <span className="truncate">{track.title}</span>
                            {active && <Check className="h-3.5 w-3.5 shrink-0 text-[#F0A04B]" />}
                          </button>
                        );
                      })}
                    </div>
                  </div>

                  <div className="mt-4 border-t border-white/[0.08] pt-4">
                    <p className="mb-2 text-[11px] font-semibold tracking-wider text-white/45 uppercase">
                      Subtitles
                    </p>
                    <div className="space-y-1">
                      {item.subtitleTracks.map((track) => {
                        const active = track.id === selectedSubtitleId;
                        return (
                          <button
                            key={track.id}
                            type="button"
                            onClick={() => setSelectedSubtitleId(track.id)}
                            className={`flex w-full items-center justify-between rounded-lg px-2.5 py-2 text-left text-xs transition ${
                              active
                                ? 'bg-white/12 text-white'
                                : 'text-white/70 hover:bg-white/[0.06] hover:text-white'
                            }`}
                          >
                            <span className="truncate">{track.title}</span>
                            {active && <Check className="h-3.5 w-3.5 shrink-0 text-[#F0A04B]" />}
                          </button>
                        );
                      })}
                    </div>
                  </div>
                </div>
              )}
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}
