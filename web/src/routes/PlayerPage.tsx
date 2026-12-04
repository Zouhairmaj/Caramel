import { Link, useNavigate, useParams, useSearch } from '@tanstack/react-router';
import {
  AlertTriangle,
  ArrowLeft,
  Check,
  CheckCircle2,
  Maximize,
  Minimize,
  Pause,
  Play,
  RefreshCw,
  RotateCcw,
  RotateCw,
  Subtitles,
  Volume2,
  VolumeX,
} from 'lucide-react';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useMediaItem, useUpdateProgress } from '@/api/queries';
import { formatDuration } from '@/api/types';
import { MediaArtwork } from '@/components/MediaArtwork';

const PROGRESS_SAVE_INTERVAL_MS = 5000;
const COMPLETED_THRESHOLD_RATIO = 0.95;

function buildStreamUrl(
  baseUrl: string | undefined,
  audioId: string,
  episodeId?: string,
): string | undefined {
  if (!baseUrl) return undefined;
  try {
    const parsed = new URL(baseUrl, window.location.origin);
    if (audioId) parsed.searchParams.set('audio', audioId);
    if (episodeId) parsed.searchParams.set('episode', episodeId);
    return parsed.toString();
  } catch {
    return baseUrl;
  }
}

export function PlayerPage() {
  const { id } = useParams({ from: '/play/$id' });
  const search = useSearch({ from: '/play/$id' });
  const navigate = useNavigate();

  const { data: item, isLoading } = useMediaItem(id);
  const { mutate: saveProgress } = useUpdateProgress();

  const containerRef = useRef<HTMLDivElement>(null);
  const videoRef = useRef<HTMLVideoElement>(null);
  const hideHudTimerRef = useRef<number | null>(null);
  const initializedKeyRef = useRef<string | null>(null);
  const currentTimeRef = useRef<number>(0);
  const playbackMetaRef = useRef<{ mediaId: string; episodeId?: string } | null>(null);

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
  const [streamError, setStreamError] = useState<string | null>(null);

  const activeEpisode = useMemo(() => {
    if (!item || item.type !== 'show' || !item.episodes || item.episodes.length === 0) {
      return undefined;
    }
    if (search.episode) {
      return item.episodes.find((ep) => ep.id === search.episode) ?? item.episodes[0];
    }
    return undefined;
  }, [item, search.episode]);

  const playbackKey = item ? (activeEpisode ? `${item.id}:${activeEpisode.id}` : item.id) : null;
  const hasRealStream = Boolean(item?.streamUrl);

  const effectiveStreamUrl = useMemo(
    () => buildStreamUrl(item?.streamUrl, selectedAudioId, activeEpisode?.id),
    [item?.streamUrl, selectedAudioId, activeEpisode?.id],
  );

  // Keep refs in sync for interval, pause, and unmount saves
  useEffect(() => {
    currentTimeRef.current = currentTime;
  }, [currentTime]);

  useEffect(() => {
    if (item) {
      playbackMetaRef.current = { mediaId: item.id, episodeId: activeEpisode?.id };
    } else {
      playbackMetaRef.current = null;
    }
  }, [item, activeEpisode?.id]);

  const persistCurrentProgress = useCallback(() => {
    const meta = playbackMetaRef.current;
    if (!meta || currentTimeRef.current <= 0) return;
    saveProgress({
      mediaId: meta.mediaId,
      progressSeconds: currentTimeRef.current,
      episodeId: meta.episodeId,
    });
  }, [saveProgress]);

  // Initialize playback state ONLY when the active media/episode changes (not on query refetch)
  useEffect(() => {
    if (!item || !playbackKey) return;
    if (initializedKeyRef.current === playbackKey) return;
    initializedKeyRef.current = playbackKey;

    const targetDuration = activeEpisode?.durationSeconds ?? item.durationSeconds;
    const rawProgress = activeEpisode?.progressSeconds ?? item.progressSeconds ?? 0;
    const isCompleted =
      targetDuration > 0 && rawProgress >= targetDuration * COMPLETED_THRESHOLD_RATIO;
    const startPosition = isCompleted ? 0 : rawProgress;

    setDuration(targetDuration);
    setCurrentTime(startPosition);
    currentTimeRef.current = startPosition;
    setStreamError(null);
    setIsPlaying(true);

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
  }, [item, playbackKey, activeEpisode, search.audio, search.sub]);

  // Periodic progress save every 5s while playing + immediate save on unmount
  useEffect(() => {
    if (!isPlaying || !playbackKey || streamError) return;
    const interval = window.setInterval(() => {
      persistCurrentProgress();
    }, PROGRESS_SAVE_INTERVAL_MS);
    return () => window.clearInterval(interval);
  }, [isPlaying, playbackKey, streamError, persistCurrentProgress]);

  useEffect(() => {
    return () => {
      persistCurrentProgress();
    };
  }, [persistCurrentProgress]);

  // Wire selectedSubtitleId to HTML5 <video> textTracks when present
  useEffect(() => {
    const video = videoRef.current;
    if (!video || !video.textTracks || video.textTracks.length === 0) return;
    const chosenSub = item?.subtitleTracks.find((t) => t.id === selectedSubtitleId);

    for (let i = 0; i < video.textTracks.length; i += 1) {
      const track = video.textTracks[i];
      if (!track) continue;
      if (selectedSubtitleId === 'off' || !chosenSub) {
        track.mode = 'disabled';
      } else {
        const matches =
          track.id === chosenSub.id ||
          track.label.toLowerCase() === chosenSub.title.toLowerCase() ||
          track.language.toLowerCase() === chosenSub.languageCode.toLowerCase();
        track.mode = matches ? 'showing' : 'disabled';
      }
    }
  }, [selectedSubtitleId, item]);

  // Auto-hide HUD while playing
  const revealHud = useCallback(() => {
    setHudVisible(true);
    if (hideHudTimerRef.current) {
      window.clearTimeout(hideHudTimerRef.current);
    }
    if (isPlaying && !trackMenuOpen && !streamError) {
      hideHudTimerRef.current = window.setTimeout(() => {
        setHudVisible(false);
      }, 3000);
    }
  }, [isPlaying, trackMenuOpen, streamError]);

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
    if (hasRealStream || !isPlaying || duration <= 0 || streamError) return;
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
  }, [hasRealStream, isPlaying, duration, streamError]);

  const togglePlay = useCallback(() => {
    if (streamError) return;
    const video = videoRef.current;
    if (hasRealStream && video) {
      if (video.paused) {
        void video.play().catch(() => {
          setStreamError('Unable to start video playback.');
          setIsPlaying(false);
        });
        setIsPlaying(true);
      } else {
        video.pause();
        setIsPlaying(false);
        persistCurrentProgress();
      }
    } else {
      setIsPlaying((prev) => {
        if (prev) persistCurrentProgress();
        return !prev;
      });
    }
    revealHud();
  }, [hasRealStream, persistCurrentProgress, revealHud, streamError]);

  const seekTo = useCallback(
    (nextSeconds: number) => {
      const clamped = Math.max(0, Math.min(duration, nextSeconds));
      setCurrentTime(clamped);
      currentTimeRef.current = clamped;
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

  const handleRetryStream = () => {
    setStreamError(null);
    const video = videoRef.current;
    if (video) {
      video.load();
      void video.play().catch(() => {
        setStreamError('Stream failed to load. Verify your server connection and file path.');
        setIsPlaying(false);
      });
      setIsPlaying(true);
    }
  };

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
        seekTo(currentTimeRef.current + 10);
      } else if (event.key === 'ArrowLeft') {
        event.preventDefault();
        seekTo(currentTimeRef.current - 10);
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
  }, [seekTo, toggleFullscreen, toggleMute, togglePlay, trackMenuOpen]);

  if (isLoading) {
    return (
      <div className="flex h-screen items-center justify-center bg-black text-white">
        <div className="h-8 w-8 animate-spin rounded-full border-2 border-white/15 border-t-[#F0A04B]" />
      </div>
    );
  }

  if (!item) {
    return (
      <div className="flex h-screen flex-col items-center justify-center bg-[#0A0A0B] px-6 text-center">
        <h1 className="text-2xl font-semibold text-white">Media not found</h1>
        <p className="mt-2 text-sm text-white/55">
          We couldn&apos;t find this title in your Caramel library.
        </p>
        <Link
          to="/"
          className="mt-6 rounded-full bg-white px-6 py-2.5 text-sm font-semibold text-[#0A0A0B] transition hover:bg-white/90"
        >
          Back to Home
        </Link>
      </div>
    );
  }

  const progressPct = duration > 0 ? Math.min(100, (currentTime / duration) * 100) : 0;
  const activeSubtitle = item.subtitleTracks.find((t) => t.id === selectedSubtitleId);
  const displayTitle = activeEpisode
    ? `${item.title} — S${activeEpisode.seasonNumber} · E${activeEpisode.episodeNumber}: ${activeEpisode.title}`
    : item.title;

  return (
    <div
      ref={containerRef}
      onMouseMove={revealHud}
      className={`relative h-screen w-screen overflow-hidden bg-black select-none ${
        hudVisible ? 'cursor-default' : 'cursor-none'
      }`}
    >
      {/* Native HTML5 Video Element */}
      {hasRealStream && (
        <video
          ref={videoRef}
          src={effectiveStreamUrl}
          autoPlay
          playsInline
          onClick={() => {
            setTrackMenuOpen(false);
            togglePlay();
          }}
          onTimeUpdate={(e) => setCurrentTime(e.currentTarget.currentTime)}
          onPause={() => {
            setIsPlaying(false);
            persistCurrentProgress();
          }}
          onPlay={() => setIsPlaying(true)}
          onLoadedMetadata={(e) => {
            if (e.currentTarget.duration > 0) {
              setDuration(e.currentTarget.duration);
            }
            if (currentTimeRef.current > 0) {
              e.currentTarget.currentTime = currentTimeRef.current;
            }
          }}
          onError={() => {
            setIsPlaying(false);
            setHudVisible(true);
            setStreamError(
              'Playback stream failed to load. Check that caramel-server is running and the media file is accessible.',
            );
          }}
          className="h-full w-full object-contain"
        />
      )}

      {/* Offline Cinema Canvas Fallback ONLY when no backend streamUrl exists yet */}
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

      {/* Playback Stream Error Banner */}
      {streamError && (
        <div className="absolute inset-0 z-30 flex items-center justify-center bg-black/80 px-6 backdrop-blur-md">
          <div className="w-full max-w-md rounded-2xl border border-white/12 bg-[#141416] p-6 text-center shadow-2xl">
            <div className="mx-auto flex h-12 w-12 items-center justify-center rounded-full border border-red-500/30 bg-red-500/12 text-red-400">
              <AlertTriangle className="h-5 w-5" />
            </div>
            <h2 className="mt-4 text-lg font-semibold text-white">Playback Error</h2>
            <p className="mt-1.5 text-xs leading-relaxed text-white/60">{streamError}</p>
            <div className="mt-6 flex items-center justify-center gap-3">
              <button
                type="button"
                onClick={handleRetryStream}
                className="inline-flex items-center gap-2 rounded-full bg-white px-5 py-2 text-xs font-semibold text-[#0A0A0B] transition hover:bg-white/90"
              >
                <RefreshCw className="h-3.5 w-3.5" />
                Retry
              </button>
              <button
                type="button"
                onClick={() => void navigate({ to: '/media/$id', params: { id: item.id } })}
                className="rounded-full border border-white/15 bg-white/[0.06] px-5 py-2 text-xs font-medium text-white transition hover:bg-white/12"
              >
                Back to Details
              </button>
            </div>
          </div>
        </div>
      )}

      {/* Top Floating Cinema HUD */}
      <div
        className={`pointer-events-none absolute inset-x-0 top-0 z-20 bg-gradient-to-b from-black/80 via-black/35 to-transparent px-6 pt-6 pb-16 transition-opacity duration-300 sm:px-10 ${
          hudVisible ? 'opacity-100' : 'opacity-0'
        }`}
      >
        <div
          className={`flex items-center justify-between gap-4 ${
            hudVisible ? 'pointer-events-auto' : 'pointer-events-none'
          }`}
        >
          <div className="flex items-center gap-4">
            <button
              type="button"
              onClick={() => {
                persistCurrentProgress();
                void navigate({ to: '/media/$id', params: { id: item.id } });
              }}
              aria-label="Back to details"
              className="flex h-10 w-10 items-center justify-center rounded-full border border-white/15 bg-white/[0.08] text-white backdrop-blur-xl transition hover:bg-white/16"
            >
              <ArrowLeft className="h-5 w-5" />
            </button>
            <div>
              <h1 className="text-base font-semibold tracking-tight text-white sm:text-lg">
                {displayTitle}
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
        <div
          className={`mx-auto max-w-6xl ${
            hudVisible ? 'pointer-events-auto' : 'pointer-events-none'
          }`}
        >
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
