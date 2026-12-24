import { useParams, useSearch } from '@tanstack/react-router';
import type Hls from 'hls.js';
import {
  ArrowLeft,
  Check,
  ChevronRight,
  CircleAlert,
  Info,
  Maximize,
  Minimize,
  Pause,
  Play,
  RotateCcw,
  RotateCw,
  Search as SearchIcon,
  SkipForward,
  Subtitles,
  Volume2,
  VolumeX,
  X,
} from 'lucide-react';
import { answerWithin } from '@/lib/answerWithin';
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import {
  playbackPreferences,
  queryKeys,
  useMediaItem,
  useMediaSegments,
  useServerStatus,
  useSession,
  useUpdateProgress,
} from '@/api/queries';
import { formatDuration } from '@/api/types';
import { AlertCard } from '@/components/AlertCard';
import { ScrubPreview } from '@/components/ScrubPreview';
import { OnlineSubtitlesDialog } from '@/components/OnlineSubtitlesDialog';
import { useQueryClient } from '@tanstack/react-query';
import { AssSubtitles, PgsSubtitles } from '@/components/GraphicSubtitles';
import { shownSubtitleId, subtitleRenderKind, textWindowsAt } from '@/lib/subtitleRender';
import { useGoBack } from '@/lib/backNavigation';
import {
  bufferAheadSeconds,
  droppedFrames,
  formatBuffer,
  formatDropped,
  formatRam,
} from '@/lib/playbackStats';
import {
  defaultAudioTrackId,
  defaultSubtitleTrackId,
  tracksAfterRemembered,
  viewerLanguage,
} from '@/lib/trackDefaults';
import { DolbyAtmosLogo, DolbyVisionLogo } from '@/components/FormatLogos';
import { MediaArtwork } from '@/components/MediaArtwork';
import { caramelApi } from '@/api/client';
import type { SubtitleCue, SubtitleTrack } from '@/api/types';
import {
  activeSkipSegment,
  isAutoSkippable,
  readAutoSkipIntro,
  skipLabel,
} from '@/lib/skipSegments';
import {
  decodeFailureMessage,
  getMediaBackdropUrl,
  getPlaybackItem,
  isTextSubtitle,
  subtitleTrackLabels,
  getMediaTranscodeUrl,
  getPlaybackSource,
  pictureIsMissing,
  positionToKeep,
  servedAudioTrackId,
  type PlaybackSource,
} from '@/lib/viewModel';

/** Gap kept between the top of the window and the Audio & Subtitles panel. */
const TRACKS_POPOVER_TOP_GAP = 24;
/** Below Tailwind's `sm`: a phone held upright, where the Audio & Subtitles panel is a sheet. */
const PHONE_QUERY = '(max-width: 639.98px)';
const DEFAULT_VOLUME = 0.85;

/** The "Off" entry of the subtitle list. */
const OFF_SUBTITLE: SubtitleTrack = {
  id: 'off',
  language: 'Off',
  languageCode: 'off',
  format: 'SRT',
  title: 'Off',
};

/** Subtitles are fetched in windows of this length as playback advances. */
const SUBTITLE_WINDOW_MS = 120_000;
/** First position save after playback starts, so the play shows up as « Now playing » quickly. */
const FIRST_SAVE_DELAY_MS = 3_000;
/** How often the player tells the server where it is (Settings › Active Streams). */
const HEARTBEAT_MS = 5_000;
/** How long an episode waits for the tracks remembered for its series before it starts. */
const TRACK_PREFS_WAIT_MS = 2_000;

/** Seconds of film the browser holds past the playhead, or `null` when it holds none. */
function bufferedAhead(video: HTMLVideoElement): number | null {
  const at = video.currentTime;
  for (let i = 0; i < video.buffered.length; i += 1) {
    if (video.buffered.start(i) <= at + 0.25 && at <= video.buffered.end(i)) {
      return Math.max(0, video.buffered.end(i) - at);
    }
  }
  return video.buffered.length > 0 ? 0 : null;
}

export function PlayerPage() {
  const { id } = useParams({ strict: false }) as { id: string };
  const search = useSearch({ strict: false }) as {
    audio?: string;
    sub?: string;
    episode?: string;
    stats?: string;
    panel?: string;
  };
  const goBack = useGoBack();
  // Up to the film page: back through history when we came from it (so its own Back
  // doesn't return here), otherwise replace the player with it.
  const backToDetails = useCallback(
    (mediaId: string) =>
      goBack({ to: '/media/$id', params: { id: mediaId } }, { onlyTo: `/media/${mediaId}` }),
    [goBack],
  );

  const { data: media } = useMediaItem(id);
  const { data: serverStatus } = useServerStatus();
  const updateProgress = useUpdateProgress();

  const containerRef = useRef<HTMLDivElement>(null);
  const videoRef = useRef<HTMLVideoElement>(null);
  const hideTimerRef = useRef<number | null>(null);

  const activeEpisode = useMemo(() => {
    if (!media?.episodes || media.episodes.length === 0) return undefined;
    if (search.episode) {
      return media.episodes.find((ep) => ep.id === search.episode) ?? media.episodes[0];
    }
    return media.episodes[0];
  }, [media, search.episode]);

  // A series has no file: play the chosen episode's own record (stream, specs, tracks).
  const episodeQuery = useMediaItem(activeEpisode?.id ?? '', Boolean(activeEpisode));
  const playable = getPlaybackItem(
    media,
    activeEpisode?.id,
    episodeQuery.data,
    episodeQuery.isFetched || episodeQuery.isError,
  );

  const totalDuration = activeEpisode?.durationSeconds ?? media?.durationSeconds ?? 5400;
  const initialTime = activeEpisode?.progressSeconds ?? media?.progressSeconds ?? 102;
  const totalDurationRef = useRef(totalDuration);
  totalDurationRef.current = totalDuration;

  const [isPlaying, setIsPlaying] = useState(true);
  const [currentTime, setCurrentTime] = useState<number>(initialTime);
  const [volume, setVolume] = useState(DEFAULT_VOLUME);
  const [muted, setMuted] = useState(false);
  const [controlsVisible, setControlsVisible] = useState(true);
  const [isFullscreen, setIsFullscreen] = useState(false);

  const [showTracksPopover, setShowTracksPopover] = useState(search.panel === 'tracks');
  // Callback ref: the panel can mount after the first render (media still loading).
  const [tracksPopoverEl, setTracksPopoverEl] = useState<HTMLDivElement | null>(null);
  const tracksButtonRef = useRef<HTMLButtonElement>(null);

  // Phones: the bottom sheet is modal. Focus moves into it, Tab stays inside, and focus goes back
  // to the Audio & Subtitles button when it closes. The desktop popover stays non-modal.
  useEffect(() => {
    if (!tracksPopoverEl || !window.matchMedia(PHONE_QUERY).matches) return;
    const opener = tracksButtonRef.current;
    const focusables = () =>
      Array.from(
        tracksPopoverEl.querySelectorAll<HTMLElement>('button, [href], input, select, [tabindex]:not([tabindex="-1"])'),
      );
    focusables()[0]?.focus();
    const onTab = (e: KeyboardEvent) => {
      if (e.key !== 'Tab') return;
      const items = focusables();
      const first = items[0];
      const last = items[items.length - 1];
      if (!first || !last) return;
      const active = document.activeElement;
      if (!tracksPopoverEl.contains(active)) {
        e.preventDefault();
        first.focus();
      } else if (e.shiftKey && active === first) {
        e.preventDefault();
        last.focus();
      } else if (!e.shiftKey && active === last) {
        e.preventDefault();
        first.focus();
      }
    };
    document.addEventListener('keydown', onTab);
    return () => {
      document.removeEventListener('keydown', onTab);
      opener?.focus();
    };
  }, [tracksPopoverEl]);
  const [tracksMaxHeight, setTracksMaxHeight] = useState<number | null>(null);
  // Keep the Audio & Subtitles panel inside the window: it grows upwards from the
  // controls, so its height is capped by the space above its bottom edge.
  useLayoutEffect(() => {
    const anchor = tracksPopoverEl?.parentElement;
    if (!anchor) return;
    const fit = () => {
      // Phones: the panel is a sheet at the bottom of the screen, three quarters high at most.
      if (window.matchMedia(PHONE_QUERY).matches) {
        setTracksMaxHeight(Math.floor(window.innerHeight * 0.75));
        return;
      }
      const spaceAbove = anchor.getBoundingClientRect().bottom - TRACKS_POPOVER_TOP_GAP;
      setTracksMaxHeight(Math.max(160, Math.floor(spaceAbove)));
    };
    fit();
    window.addEventListener('resize', fit);
    return () => window.removeEventListener('resize', fit);
  }, [tracksPopoverEl]);
  const [showStats, setShowStats] = useState(
    search.stats === '1' ||
      String(search.stats) === '1' ||
      window.location.search.includes('stats=1'),
  );
  const [subOffset, setSubOffset] = useState<number>(0);
  // Real buffer and dropped-frame figures, read once a second while the stats are open (CAR-366).
  const [liveStats, setLiveStats] = useState<{ bufferSeconds?: number; droppedFrames?: number }>({});
  useEffect(() => {
    if (!showStats) return undefined;
    const sample = () => {
      const video = videoRef.current;
      setLiveStats({
        bufferSeconds: video ? bufferAheadSeconds(video.buffered, video.currentTime) : undefined,
        droppedFrames: droppedFrames(video),
      });
    };
    sample();
    const timer = window.setInterval(sample, 1000);
    return () => window.clearInterval(timer);
  }, [showStats]);

  const [selectedAudioId, setSelectedAudioId] = useState<string>(search.audio ?? '');
  useEffect(() => {
    setShowTracksPopover(search.panel === 'tracks');
  }, [search.panel]);

  useEffect(() => {
    setShowStats(search.stats === '1' || String(search.stats) === '1');
  }, [search.stats]);
  const [selectedSubId, setSelectedSubId] = useState<string>(search.sub ?? '');
  // « Find subtitles online… » (CAR-169): admins only, since the file is saved in the library.
  const [showOnlineSubs, setShowOnlineSubs] = useState(false);
  const queryClient = useQueryClient();

  // Settings › Playback and Subtitles & Audio of this account (CAR-313): the language switches
  // pick the tracks a film starts with.
  const { data: session, isPending: sessionPending } = useSession();
  const prefs = playbackPreferences(session);
  const prefsRef = useRef(prefs);
  prefsRef.current = prefs;

  // Only initialize position and default tracks once per (media, episode) pair so background
  // refetches or progress updates never overwrite user-chosen tracks or snap currentTime.
  const initializedKeyRef = useRef<string | null>(null);
  // Tracks the viewer picked by hand: a late answer about the series must not undo them.
  const pickedRef = useRef({ audio: false, sub: false });
  const initKey = media && playable ? `${media.id}:${activeEpisode?.id ?? ''}` : null;
  // The (media, episode) pair whose remembered tracks are known, or given up on.
  const [trackPrefsSettledKey, setTrackPrefsSettledKey] = useState<string | null>(null);
  // Only an episode whose address does not name both tracks waits for them.
  const waitingForTrackPrefs =
    Boolean(activeEpisode?.id) && !(search.audio && search.sub) && trackPrefsSettledKey !== initKey;

  useEffect(() => {
    // The tracks wait for the account's switches (CAR-353): a film loaded before the session
    // (slow reload) would otherwise start with the defaults and keep them.
    if (!media || !playable || !initKey || sessionPending || initializedKeyRef.current === initKey) {
      return;
    }
    initializedKeyRef.current = initKey;
    pickedRef.current = { audio: false, sub: false };
    setCurrentTime(activeEpisode?.progressSeconds ?? media.progressSeconds ?? 102);
    // The account's language switches pick the tracks (CAR-313); otherwise the track the server
    // plays when the address names none, so the tick matches the sound.
    const viewer = viewerLanguage(navigator.languages ?? [navigator.language]);
    const startAudioId =
      search.audio ??
      defaultAudioTrackId(playable.audioTracks, {
        preferOriginalAudio: prefsRef.current.preferOriginalAudio,
        originalLanguage: media.originalLanguage,
        viewer,
      }) ??
      servedAudioTrackId(playable) ??
      '';
    setSelectedAudioId(startAudioId);
    setSelectedSubId(
      search.sub ??
        defaultSubtitleTrackId(playable.subtitleTracks, {
          autoSubtitles: prefsRef.current.autoSubtitles,
          audioLanguage: playable.audioTracks.find((a) => a.id === startAudioId)?.languageCode,
          viewer,
        }),
    );
    // An episode starts in the languages this account last chose in the series (CAR-111),
    // unless the address names the tracks.
    const episodeId = activeEpisode?.id;
    if (!episodeId || (search.audio && search.sub)) return;
    const applyPrefs = (remembered: { audioTrackId: string | null; subtitleTrackId: string | null }) => {
      if (initializedKeyRef.current !== initKey) return;
      const { audioId, subId } = tracksAfterRemembered(
        playable.audioTracks,
        playable.subtitleTracks,
        remembered,
        {
          audio: Boolean(search.audio) || pickedRef.current.audio,
          sub: Boolean(search.sub) || pickedRef.current.sub,
        },
        { autoSubtitles: prefsRef.current.autoSubtitles, viewer },
      );
      if (audioId) {
        keepPositionForAudioRef.current(audioId);
        setSelectedAudioId(audioId);
      }
      if (subId) setSelectedSubId(subId);
    };
    // No cleanup: a refetch of `media` re-runs this effect, which must not drop the answer;
    // the key check above ignores it once another episode is playing.
    const request = caramelApi.getTrackPrefs(episodeId);
    // The episode starts once the remembered tracks are known (CAR-335): started before, it
    // played the default sound, then stopped and started again in the remembered language.
    void answerWithin(request, TRACK_PREFS_WAIT_MS).then((prefs) => {
      if (prefs) applyPrefs(prefs);
      if (initializedKeyRef.current === initKey) setTrackPrefsSettledKey(initKey);
    });
    // An answer that comes after the wait still applies, as it did before.
    request.then(applyPrefs).catch(() => undefined);
  }, [initKey, media, playable, activeEpisode, search.audio, search.sub, sessionPending]);

  // Remember a track the viewer picks, for the next episodes of the series.
  const rememberTracks = (prefs: { audioTrackId?: string; subtitleTrackId?: string }) => {
    if (!activeEpisode?.id) return;
    caramelApi.saveTrackPrefs(activeEpisode.id, prefs).catch(() => undefined);
  };

  // Keyed on the URL itself: saving progress refetches `media` (a new object), and re-attaching
  // the same stream would restart playback from 0 (seek → back to the start, frozen picture).
  // A video this browser cannot decode plays through the server's H.264 conversion, chosen up
  // front (MPEG-2, AV1/VP9 here unsupported) or after a decode error (HEVC in Firefox, 10-bit
  // H.264). Only when the server cannot convert it either does the player say why.
  const [transcodeFor, setTranscodeFor] = useState<string | undefined>(undefined);
  // "Prefer Direct Play" off: the server converts the video whenever it can (CAR-313).
  const forceTranscode =
    playable !== undefined &&
    (transcodeFor === playable.id ||
      (!prefs.preferDirectPlay && getMediaTranscodeUrl(playable) !== undefined));
  const resolvedSource: PlaybackSource =
    playable && !sessionPending && !waitingForTrackPrefs
      ? getPlaybackSource(playable, { forceTranscode, audioTrackId: selectedAudioId })
      : { isHls: false, transcoding: false };
  const unplayableReason = resolvedSource.message;
  const streamUrl = resolvedSource.url;
  const streamIsHls = resolvedSource.isHls;
  const streamSource = useMemo(
    () => ({ url: streamUrl, isHls: streamIsHls }),
    [streamUrl, streamIsHls],
  );
  // Set when the browser gives up on the stream (unsupported or broken media).
  const [streamError, setStreamError] = useState<string | undefined>(undefined);
  useEffect(() => setStreamError(undefined), [streamUrl]);
  const playbackMessage = unplayableReason ?? streamError;
  // Where the next stream picks up when it replaces the one playing (the viewer's current
  // position): the converted stream after a decode error, or another audio track (CAR-196).
  const fallbackStartRef = useRef<number | null>(null);
  // Where the stream attached last is to start, until playback gets there: a track picked while
  // that stream loads (its position still 0) keeps this place, not the saved progress.
  const pendingStartRef = useRef<number | null>(null);
  const selectedAudioIdRef = useRef(selectedAudioId);
  selectedAudioIdRef.current = selectedAudioId;
  /**
   * Call before switching to `audioId`: when that loads another stream, it starts where this one
   * is. A pick that keeps the same address (the track already playing) leaves nothing behind,
   * so the next episode still starts at its own saved position.
   */
  const keepPositionForAudioRef = useRef<(audioId: string) => void>(() => undefined);
  keepPositionForAudioRef.current = (audioId: string) => {
    const at = positionToKeep(videoRef.current?.currentTime ?? 0, pendingStartRef.current);
    if (!playable || !streamUrl || at <= 0 || audioId === selectedAudioIdRef.current) return;
    const next = getPlaybackSource(playable, { forceTranscode, audioTrackId: audioId }).url;
    if (next !== streamUrl) fallbackStartRef.current = at;
  };
  const handleDecodeFailureRef = useRef<() => void>(() => undefined);
  handleDecodeFailureRef.current = () => {
    if (playable && !resolvedSource.transcoding && getMediaTranscodeUrl(playable)) {
      fallbackStartRef.current = videoRef.current?.currentTime ?? null;
      setTranscodeFor(playable.id);
    } else if (playable) {
      setStreamError(decodeFailureMessage(playable, resolvedSource.transcoding));
    } else {
      setStreamError('This video cannot be played on this device.');
    }
  };
  const playableRef = useRef(playable);
  playableRef.current = playable;
  const audioConvertedToOpus = Boolean(streamUrl?.includes('audio=opus'));

  // Where a real stream starts: the saved position ("Resume"), read when the stream is attached.
  // Later refetches of `media` must not move playback, so this goes through a ref.
  const savedPosition = activeEpisode?.progressSeconds ?? media?.progressSeconds ?? 0;
  const resumeAtRef = useRef(savedPosition);
  resumeAtRef.current = savedPosition;
  const lastSavedRef = useRef<number | null>(null);

  // Attach HLS (native Safari or hls.js) or direct stream when a real stream URL exists
  useEffect(() => {
    const video = videoRef.current;
    if (!video || !streamSource.url) return;

    // Resume where the viewer stopped (a few seconds earlier, or from the start near the end).
    // After a switch to the converted stream, pick up exactly where the viewer was.
    const fallbackStart = fallbackStartRef.current;
    fallbackStartRef.current = null;
    const saved = resumeAtRef.current;
    const startAt =
      fallbackStart !== null && fallbackStart > 0
        ? fallbackStart
        : saved > 5 && saved < totalDurationRef.current - 30
          ? saved - 2
          : 0;
    lastSavedRef.current = Math.floor(saved);
    pendingStartRef.current = startAt > 0 ? startAt : null;
    const seekToStart = () => {
      if (startAt > 0 && video.currentTime < 1) video.currentTime = startAt;
    };
    const checkPicture = () => {
      if (pictureIsMissing(playableRef.current, video.videoWidth)) handleDecodeFailureRef.current();
    };
    // Playback has reached its start: from now on the live position is the one to keep.
    const startReached = () => {
      if (video.currentTime < 1) return;
      pendingStartRef.current = null;
      video.removeEventListener('timeupdate', startReached);
    };
    video.addEventListener('timeupdate', startReached);

    let cancelled = false;
    let hls: Hls | null = null;
    if (streamSource.isHls && !video.canPlayType('application/vnd.apple.mpegurl')) {
      const url = streamSource.url;
      void import('hls.js').then(({ default: Hls }) => {
        if (cancelled || !Hls.isSupported()) return;
        hls = new Hls({ enableWorker: true, startPosition: startAt > 0 ? startAt : -1 });
        hls.on(Hls.Events.ERROR, (_event, data) => {
          // A codec this browser cannot decode never reaches the <video> element's `error`.
          const codecError =
            data.details === Hls.ErrorDetails.MANIFEST_INCOMPATIBLE_CODECS_ERROR ||
            data.details === Hls.ErrorDetails.BUFFER_ADD_CODEC_ERROR;
          if (codecError || (data.fatal && data.type === Hls.ErrorTypes.MEDIA_ERROR)) {
            handleDecodeFailureRef.current();
          }
        });
        hls.loadSource(url);
        hls.attachMedia(video);
      });
    } else {
      video.addEventListener('loadedmetadata', seekToStart, { once: true });
      if (!streamSource.isHls) video.addEventListener('loadedmetadata', checkPicture);
      video.src = streamSource.url;
    }

    return () => {
      cancelled = true;
      video.removeEventListener('loadedmetadata', seekToStart);
      video.removeEventListener('loadedmetadata', checkPicture);
      video.removeEventListener('timeupdate', startReached);
      if (hls) {
        hls.destroy();
      }
    };
  }, [streamSource]); // stable while the URL is unchanged (see `streamSource`)

  // Simulated playback clock when previewing without a live video stream
  useEffect(() => {
    if (streamSource.url || !isPlaying || unplayableReason || waitingForTrackPrefs) return;
    const timer = window.setInterval(() => {
      setCurrentTime((prev) => (prev + 1 >= totalDuration ? totalDuration : prev + 1));
    }, 1000);
    return () => window.clearInterval(timer);
  }, [streamSource.url, isPlaying, totalDuration, unplayableReason, waitingForTrackPrefs]);

  // Sync play/pause & volume with real <video>
  useEffect(() => {
    const video = videoRef.current;
    if (!video || !streamSource.url) return;
    video.volume = muted ? 0 : volume;
    // A file whose picture cannot be shown would play its sound behind the message (CAR-388).
    if (isPlaying && !streamError) {
      void video.play().catch(() => undefined);
    } else {
      video.pause();
    }
  }, [isPlaying, volume, muted, streamSource.url, streamError]);

  // Save the position while a real stream plays (every 15 s, and on pause or leaving the player),
  // so "Resume" starts where the viewer stopped, not only where they last clicked the timeline.
  const saveProgressRef = useRef<(seconds: number) => void>(() => undefined);
  saveProgressRef.current = (seconds: number) => {
    if (!media || !streamSource.url) return;
    const rounded = Math.floor(seconds);
    if (rounded <= 0 || rounded === lastSavedRef.current) return;
    lastSavedRef.current = rounded;
    updateProgress.mutate({
      mediaId: media.id,
      progressSeconds: rounded,
      episodeId: activeEpisode?.id,
    });
  };
  useEffect(() => {
    const video = videoRef.current;
    if (!video || !streamSource.url) return;
    const save = () => saveProgressRef.current(video.currentTime);
    const timer = window.setInterval(() => {
      if (!video.paused) save();
    }, 15000);
    // A first save a few seconds after playback starts (or resumes): the server's « Now playing »
    // (menu bar, other screens) only knows about a play once it has a saved position, and the
    // 15 s timer alone left the first 15 to 20 seconds of every play unseen.
    let firstSave: number | undefined;
    const onPlaying = () => {
      window.clearTimeout(firstSave);
      firstSave = window.setTimeout(() => {
        if (!video.paused) save();
      }, FIRST_SAVE_DELAY_MS);
    };
    video.addEventListener('playing', onPlaying);
    video.addEventListener('pause', save);
    return () => {
      window.clearInterval(timer);
      window.clearTimeout(firstSave);
      video.removeEventListener('playing', onPlaying);
      video.removeEventListener('pause', save);
      save();
    };
  }, [streamSource.url]);

  // Settings › Active Streams (CAR-114): say where the player is every 5 s, with how much
  // film the browser already holds. A stream the server's owner stopped answers with the
  // owner's message: playback stops and the message shows.
  const [stoppedMessage, setStoppedMessage] = useState<string | null>(null);
  const heartbeatIdRef = useRef<string | undefined>(undefined);
  heartbeatIdRef.current = playable?.id;
  // The subtitle track shown, so Active Streams can name it ('' = none); set further down,
  // once the player knows what it can draw.
  const heartbeatSubRef = useRef('');
  useEffect(() => {
    const video = videoRef.current;
    if (!video || !streamSource.url) return;
    let cancelled = false;
    // Set once the owner stopped this stream: nothing more to report but the end.
    let stopped = false;
    let timer: number | undefined;
    const beat = (ended = false) => {
      const mediaId = heartbeatIdRef.current;
      if (!mediaId || (stopped && !ended)) return;
      const at = video.currentTime;
      void caramelApi
        .sendHeartbeat({
          mediaId,
          positionSeconds: Number.isFinite(at) ? at : 0,
          bufferedAheadSeconds: bufferedAhead(video),
          paused: video.paused,
          subtitleTrackId: heartbeatSubRef.current,
          ended,
        })
        .then((message) => {
          if (cancelled || message === null || ended) return;
          stopped = true;
          window.clearInterval(timer);
          video.pause();
          setStoppedMessage(message);
        });
    };
    timer = window.setInterval(() => beat(), HEARTBEAT_MS);
    const onPlaying = () => beat();
    video.addEventListener('playing', onPlaying);
    video.addEventListener('pause', onPlaying);
    return () => {
      cancelled = true;
      window.clearInterval(timer);
      video.removeEventListener('playing', onPlaying);
      video.removeEventListener('pause', onPlaying);
      beat(true);
    };
  }, [streamSource.url]);

  // Text subtitles: one browser text track, filled window by window from the server.
  const textTrackRef = useRef<TextTrack | null>(null);
  const [subtitleLines, setSubtitleLines] = useState<string[]>([]);
  const subtitleCacheRef = useRef(new Map<string, { windows: Set<number>; cues: SubtitleCue[] }>());
  const subtitleTrack = playable?.subtitleTracks.find((s) => s.id === selectedSubId);
  const subtitleKind =
    subtitleTrack && subtitleTrack.id !== 'off' ? subtitleRenderKind(subtitleTrack.format) : 'none';
  // ASS tracks whose styled renderer failed (old browser, no WebAssembly…) fall back to plain text.
  const [assFallbackIds, setAssFallbackIds] = useState<ReadonlySet<string>>(() => new Set());
  const assSubtitleId =
    subtitleKind === 'ass' && subtitleTrack && !assFallbackIds.has(subtitleTrack.id)
      ? subtitleTrack.id
      : undefined;
  // Bitmap tracks (PGS, VobSub, DVB) the server could not deliver: hidden, and marked as such in the track menu.
  const [failedSubIds, setFailedSubIds] = useState<ReadonlySet<string>>(() => new Set());
  const pgsSubtitleId =
    subtitleKind === 'pgs' && subtitleTrack && !failedSubIds.has(subtitleTrack.id)
      ? subtitleTrack.id
      : undefined;
  // A new film or episode starts clean: each failure belongs to one playback.
  const playableId = playable?.id;
  useEffect(() => {
    setAssFallbackIds((ids) => (ids.size ? new Set() : ids));
    setFailedSubIds((ids) => (ids.size ? new Set() : ids));
  }, [playableId]);
  const textSubtitleId =
    subtitleTrack &&
    subtitleTrack.id !== 'off' &&
    !assSubtitleId &&
    !pgsSubtitleId &&
    isTextSubtitle(subtitleTrack.format)
      ? subtitleTrack.id
      : undefined;
  heartbeatSubRef.current = shownSubtitleId({
    ass: assSubtitleId,
    pgs: pgsSubtitleId,
    text: textSubtitleId,
  });
  useEffect(() => {
    const video = videoRef.current;
    if (!video || !streamSource.url) return;
    const track = (textTrackRef.current ??= video.addTextTrack('subtitles'));
    const clear = () => {
      for (const cue of Array.from(track.cues ?? [])) track.removeCue(cue);
    };
    clear();
    setSubtitleLines([]);
    // Hidden: the browser keeps cue timing, the Kite subtitle pill draws the text (above the
    // player scrims, which would dim cues drawn on the <video> itself).
    track.mode = textSubtitleId ? 'hidden' : 'disabled';
    if (!textSubtitleId) return;
    const onCueChange = () => {
      const active = Array.from(track.activeCues ?? []) as VTTCue[];
      setSubtitleLines(active.map((c) => c.text));
    };
    track.addEventListener('cuechange', onCueChange);

    let entry = subtitleCacheRef.current.get(textSubtitleId);
    if (!entry) {
      entry = { windows: new Set(), cues: [] };
      subtitleCacheRef.current.set(textSubtitleId, entry);
    }
    const cache = entry;
    let cancelled = false;
    const show = (cues: SubtitleCue[]) => {
      for (const c of cues) {
        const start = c.startMs / 1000 + subOffset;
        const end = c.endMs / 1000 + subOffset;
        if (end > 0) track.addCue(new VTTCue(Math.max(0, start), end, c.text));
      }
    };
    show(cache.cues);
    const ensureLoaded = () => {
      const timeMs = (video.currentTime - subOffset) * 1000;
      for (const w of textWindowsAt(timeMs, SUBTITLE_WINDOW_MS)) {
        if (cache.windows.has(w)) continue;
        cache.windows.add(w); // kept on failure too: no request storm on every timeupdate
        void caramelApi
          .getSubtitleCues(textSubtitleId, w * SUBTITLE_WINDOW_MS, (w + 1) * SUBTITLE_WINDOW_MS)
          .then((cues) => {
            cache.cues.push(...cues);
            if (!cancelled) show(cues);
          })
          .catch(() => undefined);
      }
    };
    ensureLoaded();
    video.addEventListener('timeupdate', ensureLoaded);
    video.addEventListener('seeked', ensureLoaded);
    return () => {
      cancelled = true;
      track.removeEventListener('cuechange', onCueChange);
      video.removeEventListener('timeupdate', ensureLoaded);
      video.removeEventListener('seeked', ensureLoaded);
      clear();
    };
  }, [streamSource.url, textSubtitleId, subOffset]);

  const bumpHud = useCallback(() => {
    setControlsVisible(true);
    if (hideTimerRef.current) window.clearTimeout(hideTimerRef.current);
    hideTimerRef.current = window.setTimeout(() => {
      if (!showTracksPopover && !showStats) {
        setControlsVisible(false);
      }
    }, 4000);
  }, [showTracksPopover, showStats]);

  const isScrubbingRef = useRef(false);
  // Time under the pointer on the scrubber (hover or drag), for the frame preview.
  const [hoverTime, setHoverTime] = useState<number | null>(null);
  const scrubberRef = useRef<HTMLDivElement | null>(null);
  // A drag that ends outside the scrubber never sends it a pointerleave: hide the preview
  // on any pointer release that does not happen over the scrubber.
  useEffect(() => {
    if (hoverTime === null) return;
    const onRelease = () => {
      if (!scrubberRef.current?.matches(':hover')) setHoverTime(null);
    };
    window.addEventListener('pointerup', onRelease);
    window.addEventListener('pointercancel', onRelease);
    return () => {
      window.removeEventListener('pointerup', onRelease);
      window.removeEventListener('pointercancel', onRelease);
    };
  }, [hoverTime === null]);

  const previewSeek = useCallback(
    (next: number) => {
      const clamped = Math.max(0, Math.min(totalDuration, next));
      setCurrentTime(clamped);
      if (videoRef.current && streamSource.url) {
        videoRef.current.currentTime = clamped;
      }
      return clamped;
    },
    [totalDuration, streamSource.url],
  );

  const commitProgress = useCallback(
    (seconds: number) => {
      if (!media) return;
      const clamped = Math.max(0, Math.min(totalDuration, seconds));
      const rounded = Math.floor(clamped);
      if (rounded === lastSavedRef.current) return;
      lastSavedRef.current = rounded;
      updateProgress.mutate({
        mediaId: media.id,
        progressSeconds: rounded,
        episodeId: activeEpisode?.id,
      });
    },
    [media, totalDuration, activeEpisode?.id, updateProgress],
  );

  const seekTo = useCallback(
    (next: number) => {
      const clamped = previewSeek(next);
      commitProgress(clamped);
    },
    [previewSeek, commitProgress],
  );

  // "Skip Intro" / "Skip Credits" times from the server (file chapters, then TheIntroDB).
  const { data: skipSegments } = useMediaSegments(playable?.id, Boolean(streamSource.url));
  const activeSegment = streamSource.url ? activeSkipSegment(skipSegments, currentTime) : undefined;
  const autoSkippedRef = useRef<Set<string>>(new Set());
  useEffect(() => {
    autoSkippedRef.current.clear();
  }, [id, activeEpisode?.id]);
  useEffect(() => {
    if (!activeSegment || !isAutoSkippable(activeSegment.kind) || !readAutoSkipIntro()) return;
    const key = `${playable?.id}:${activeSegment.kind}:${activeSegment.startSeconds}`;
    if (autoSkippedRef.current.has(key)) return; // once per segment: seeking back into it is a choice
    autoSkippedRef.current.add(key);
    seekTo(activeSegment.endSeconds);
  }, [activeSegment, playable?.id, seekTo]);

  const toggleFullscreen = useCallback(() => {
    if (!document.fullscreenElement) {
      void containerRef.current?.requestFullscreen?.().catch(() => undefined);
      setIsFullscreen(true);
    } else {
      void document.exitFullscreen?.().catch(() => undefined);
      setIsFullscreen(false);
    }
  }, []);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      // The online subtitles dialog has its own keys (Escape closes it, not the player).
      if (showOnlineSubs) return;
      // Inside Audio & Subtitles (Close, a track) Space presses the focused control, not play/pause.
      // Everywhere else it stays play/pause, even after clicking a control or dragging a slider.
      const target = e.target as HTMLElement | null;
      if (e.key === ' ' && target?.closest('[role="dialog"], select, textarea, input:not([type="range"])')) return;
      if (e.key === ' ') {
        e.preventDefault();
        setIsPlaying((p) => !p);
        bumpHud();
      } else if (e.key === 'ArrowRight') {
        e.preventDefault();
        seekTo(currentTime + 10);
        bumpHud();
      } else if (e.key === 'ArrowLeft') {
        e.preventDefault();
        seekTo(currentTime - 10);
        bumpHud();
      } else if (e.key.toLowerCase() === 'i') {
        setShowStats((s) => !s);
        setControlsVisible(true);
      } else if (e.key.toLowerCase() === 'f') {
        toggleFullscreen();
      } else if (e.key === 'Escape') {
        if (showTracksPopover) {
          setShowTracksPopover(false);
        } else {
          backToDetails(id);
        }
      }
    };

    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [
    currentTime,
    seekTo,
    bumpHud,
    toggleFullscreen,
    showTracksPopover,
    showOnlineSubs,
    backToDetails,
    id,
  ]);

  if (!media || !playable || waitingForTrackPrefs) {
    return <div className="fixed inset-0 bg-[#141110]" />;
  }

  const progressPct = totalDuration > 0 ? Math.min(100, (currentTime / totalDuration) * 100) : 0;
  const remainingSeconds = Math.max(0, totalDuration - currentTime);
  // Offline preview (no server): the Kite mock-up's sample Skip Intro window.
  const inPreviewIntroWindow = !streamSource.url && currentTime >= 15 && currentTime <= 180;
  const skipPill = playbackMessage
    ? undefined
    : activeSegment
      ? { label: skipLabel(activeSegment.kind), to: activeSegment.endSeconds }
      : inPreviewIntroWindow || (showStats && !streamSource.url)
        ? { label: 'Skip Intro', to: Math.max(currentTime + 85, 195) }
        : undefined;
  // Off first: the server lists only the file's tracks (the offline preview already has it).
  const subtitleChoices = playable.subtitleTracks.some((t) => t.id === 'off')
    ? playable.subtitleTracks
    : [OFF_SUBTITLE, ...playable.subtitleTracks];
  const listedSubtitles = subtitleChoices.filter((t) => t.id !== 'off');
  const subtitleLabels = new Map(
    subtitleTrackLabels(listedSubtitles).map((label, i) => [listedSubtitles[i].id, label]),
  );
  const activeSub = playable.subtitleTracks.find((s) => s.id === selectedSubId);
  const subtitlesEnabled = Boolean(activeSub && activeSub.id !== 'off');

  const subtitleHeader = activeEpisode
    ? `S${activeEpisode.seasonNumber} · E${activeEpisode.episodeNumber} ${activeEpisode.title}`
    : `${media.year} · ${playable.specs.height}p ${playable.specs.container === 'MKV' ? 'REMUX' : playable.specs.container}`;

  return (
    <div
      ref={containerRef}
      onMouseMove={bumpHud}
      className="fixed inset-0 z-50 flex flex-col justify-between overflow-hidden bg-[#141110] pt-[max(12px,env(safe-area-inset-top))] pr-[max(16px,env(safe-area-inset-right))] pb-[max(12px,env(safe-area-inset-bottom))] pl-[max(16px,env(safe-area-inset-left))] text-white select-none sm:pt-[max(32px,env(safe-area-inset-top))] sm:pr-[max(32px,env(safe-area-inset-right))] sm:pb-[max(32px,env(safe-area-inset-bottom))] sm:pl-[max(32px,env(safe-area-inset-left))] md:pt-[max(40px,env(safe-area-inset-top))] md:pr-[max(40px,env(safe-area-inset-right))] md:pb-[max(40px,env(safe-area-inset-bottom))] md:pl-[max(40px,env(safe-area-inset-left))] short:pt-[max(12px,env(safe-area-inset-top))] short:pb-[max(12px,env(safe-area-inset-bottom))]"
    >
      {/* Video / Backdrop Surface */}
      {streamSource.url ? (
        <video
          ref={videoRef}
          className="absolute inset-0 h-full w-full object-contain"
          playsInline
          onError={(e) => {
            // MEDIA_ERR_DECODE (3) / MEDIA_ERR_SRC_NOT_SUPPORTED (4): the format cannot play here.
            const code = e.currentTarget.error?.code;
            if (code === 3 || code === 4) {
              handleDecodeFailureRef.current();
            }
          }}
          onTimeUpdate={(e) => {
            if (!isScrubbingRef.current) {
              setCurrentTime(Math.floor(e.currentTarget.currentTime));
            }
          }}
        />
      ) : (
        <div className="absolute inset-0">
          <MediaArtwork
            src={getMediaBackdropUrl(media)}
            alt={media.title}
            art={media.art}
            variant="backdrop"
            objectPosition="center 25%"
          />
        </div>
      )}

      {/* Atmospheric top & bottom scrims (exact Kite 3.4 & 10.1) */}
      <div
        className={`kite-player-scrim pointer-events-none absolute inset-0 transition-opacity duration-300 ${
          controlsVisible || showStats || showTracksPopover ? 'opacity-100' : 'opacity-0'
        }`}
      />

      {/* Styled ASS and bitmap (Blu-ray PGS, DVD VobSub) subtitles, drawn over the picture above the scrims */}
      {streamSource.url && assSubtitleId && (
        <AssSubtitles
          key={`ass:${playable.id}:${assSubtitleId}`}
          videoRef={videoRef}
          mediaId={playable.id}
          trackId={assSubtitleId}
          offsetSeconds={subOffset}
          onFailure={() => setAssFallbackIds((ids) => new Set(ids).add(assSubtitleId))}
        />
      )}
      {streamSource.url && pgsSubtitleId && (
        <PgsSubtitles
          key={`pgs:${playable.id}:${pgsSubtitleId}`}
          videoRef={videoRef}
          mediaId={playable.id}
          trackId={pgsSubtitleId}
          offsetSeconds={subOffset}
          onFailure={() => setFailedSubIds((ids) => new Set(ids).add(pgsSubtitleId))}
        />
      )}

      {/* TOP HUD */}
      <div
        className={`relative z-10 flex items-start justify-between gap-4 transition-opacity duration-300 ${
          controlsVisible || showStats || showTracksPopover ? 'opacity-100' : 'opacity-0'
        }`}
      >
        <div className="flex min-w-0 flex-col gap-[18px]">
          <div className="flex min-w-0 items-center gap-3 sm:gap-4">
            <button
              type="button"
              onClick={() => backToDetails(media.id)}
              aria-label="Back to details"
              className="kite-glass-nav flex h-10 items-center gap-2 rounded-[20px] pr-4 pl-3 text-[14px] font-semibold text-white transition hover:bg-white/15"
            >
              <ArrowLeft className="h-[18px] w-[18px]" strokeWidth={2} />
              Back
            </button>
            <div className="flex min-w-0 flex-col gap-0.5">
              <h1 className="truncate text-[16px] leading-tight font-semibold text-white">{media.title}</h1>
              <p className="truncate text-[13px] text-white/60">{subtitleHeader}</p>
            </div>
          </div>

          {/* Playback Stats Overlay — exact Kite 10.1 Player — Skip Intro & Stats */}
          {showStats && (
            <div className="kite-glass-stats w-[min(340px,calc(100vw-32px))] rounded-[16px] px-[18px] py-4">
              <div className="flex items-center justify-between">
                <span className="text-[12px] font-semibold text-white">Playback Stats</span>
                <span className="font-mono text-[11px] font-semibold text-[#5BC883]">
                  {audioConvertedToOpus
                    ? 'Remux · Audio → Opus'
                    : playable.specs.directPlay
                      ? 'Direct Play'
                      : 'Transcode'}
                </span>
              </div>
              <div className="mt-2.5 space-y-1 font-mono text-[11.5px] leading-[1.6] text-white/75">
                <p>
                  Video: {playable.specs.videoCodec} · {playable.specs.width}×{playable.specs.height}
                </p>
                <p>HDR: {playable.specs.hdr}</p>
                <p>
                  Audio: {playable.specs.audioFormat} {playable.specs.audioChannels} ·{' '}
                  {playable.specs.bitrateMbps.toFixed(1)} Mbps
                </p>
                <p>
                  Buffer: {formatBuffer(liveStats.bufferSeconds)} · Dropped frames:{' '}
                  {formatDropped(liveStats.droppedFrames)}
                </p>
                <p>Server: {formatRam(serverStatus?.ramUsageMb)}</p>
              </div>
            </div>
          )}
        </div>

        {/* Top-Right Direct Play + Format Pill. Not on a phone held upright: the title needs the row. */}
        <div className="kite-glass-pill hidden h-[38px] shrink-0 items-center gap-[14px] rounded-[19px] px-4 sm:flex">
          <span className="flex items-center gap-1.5 text-[12px] font-semibold text-[#5BC883]">
            <span className="h-2 w-2 rounded-full bg-[#5BC883]" />
            <span>
              {audioConvertedToOpus
                ? 'Audio → Opus'
                : playable.specs.directPlay
                  ? 'Direct Play'
                  : 'Transcoding'}
            </span>
          </span>

          {playable.specs.hdr !== 'SDR' && (
            <>
              <span className="h-[14px] w-px bg-white/16" />
              {playable.specs.hdr === 'Dolby Vision' ? (
                <DolbyVisionLogo className="h-[13px] w-[88px]" />
              ) : (
                <span className="text-[12px] font-semibold text-white/90">{playable.specs.hdr}</span>
              )}
            </>
          )}

          <span className="h-[14px] w-px bg-white/16" />
          {playable.specs.audioFormat === 'Dolby Atmos' ? (
            <DolbyAtmosLogo className="h-[13px] w-[92px]" />
          ) : (
            <span className="text-[12px] font-semibold text-white/90">
              {playable.specs.audioFormat}
            </span>
          )}
        </div>
      </div>

      {/* BOTTOM AREA: Subtitles, Skip Intro, Audio/Sub Popover, Scrubber & Controls */}
      <div className="relative z-10 flex flex-col gap-3 sm:gap-5 short:gap-3">
        {/* Phones in landscape are only ~320-430 px high, even when wider than md: the subtitle row
            shrinks (the `short` variant, by height) to keep the controls on screen. */}
        <div className="relative flex min-h-[56px] items-end justify-center sm:min-h-[120px] md:min-h-[220px] short:min-h-[56px]">
          {/* Subtitle Pill (exact Kite 3.4 Player): the active cues of the chosen text track */}
          {streamSource.url && subtitleLines.length > 0 && (
            <div className="rounded-[10px] bg-[#141110]/56 px-5 py-2 text-center text-[17px] leading-[1.35] font-medium tracking-[-0.3px] whitespace-pre-line text-white backdrop-blur-[8px] sm:text-[22px] md:text-[24px]">
              {subtitleLines.map((line, i) => (
                // Each line takes its own direction: Hebrew and Arabic read from the right.
                <div key={i} className="[unicode-bidi:plaintext]">
                  <CueText text={line} />
                </div>
              ))}
            </div>
          )}
          {/* Why the video cannot play: the shared alert card, on a dark glass so it reads over the picture.
              The glass sits on its own wrapper: the card's tinted background would win over it. */}
          {stoppedMessage && (
            <div className="w-full max-w-[420px] rounded-[12px] bg-[#141110]/80 backdrop-blur-[8px]">
              <AlertCard icon={CircleAlert} title="Playback stopped" className="w-full">
                {stoppedMessage}
              </AlertCard>
            </div>
          )}
          {playbackMessage && !stoppedMessage && (
            <div className="w-full max-w-[420px] rounded-[12px] bg-[#141110]/80 backdrop-blur-[8px]">
              <AlertCard icon={CircleAlert} title="Can’t play this video" className="w-full">
                {playbackMessage}
              </AlertCard>
            </div>
          )}
          {/* Offline preview only: the mock-up's sample subtitle. */}
          {subtitlesEnabled && !showStats && !streamSource.url && !playbackMessage && (
            <div className="rounded-[10px] bg-[#141110]/56 px-5 py-2 text-center text-[17px] font-medium tracking-[-0.3px] text-white backdrop-blur-[8px] sm:text-[22px] md:text-[24px]">
              {media.tagline || 'May thy knife chip and shatter.'}
            </div>
          )}

          {/* Skip Intro Pill — exact Kite 10.1 Player — Skip Intro & Stats */}
          {skipPill && !showTracksPopover && (
            <button
              type="button"
              onClick={() => seekTo(skipPill.to)}
              className="absolute right-0 bottom-0 flex h-10 items-center gap-2 rounded-[20px] bg-white/94 px-4 text-[14px] sm:h-[46px] sm:rounded-[23px] sm:px-[22px] font-semibold text-[#141110] shadow-[0_12px_32px_rgba(0,0,0,0.45)] transition hover:bg-white"
            >
              <span>{skipPill.label}</span>
              <SkipForward className="h-4 w-4" />
            </button>
          )}

          {/* Phones: tapping the picture above the sheet closes it. */}
          {showTracksPopover && (
            <button
              type="button"
              aria-label="Close Audio & Subtitles"
              tabIndex={-1}
              onClick={() => setShowTracksPopover(false)}
              className="fixed inset-0 z-20 bg-black/45 sm:hidden"
            />
          )}

          {/* Audio & Subtitles Popover — exact Kite 3.4 Player; a bottom sheet on phones (Kite M6) */}
          {showTracksPopover && (
            <div
              ref={setTracksPopoverEl}
              style={tracksMaxHeight ? { maxHeight: tracksMaxHeight } : undefined}
              role="dialog"
              aria-label="Audio & Subtitles"
              className="fixed inset-x-0 bottom-0 z-30 flex w-full flex-col rounded-t-[24px] border-t border-white/10 bg-[#1E1916]/96 pb-[env(safe-area-inset-bottom)] shadow-[0_-24px_64px_rgba(0,0,0,0.72)] backdrop-blur-[36px] sm:absolute sm:right-0 sm:left-auto sm:w-[320px] sm:max-w-[calc(100vw-4rem)] sm:rounded-[18px] sm:border sm:bg-[#1E1916]/88 sm:pb-0 sm:shadow-[0_24px_64px_rgba(0,0,0,0.72)]"
            >
              <div className="flex shrink-0 flex-col px-4 pt-2 sm:hidden">
                <span className="mx-auto h-[5px] w-9 rounded-full bg-white/25" />
                <div className="flex items-center justify-between px-2 pt-2.5">
                  <span className="text-[16px] font-semibold text-white">Audio &amp; Subtitles</span>
                  <button
                    type="button"
                    aria-label="Close"
                    onClick={() => setShowTracksPopover(false)}
                    className="flex h-10 w-10 items-center justify-center rounded-full text-white/60 hover:text-white"
                  >
                    <X className="h-5 w-5" />
                  </button>
                </div>
              </div>
              {/* Long track lists (30+ subtitles) scroll inside the panel; Sync Offset stays pinned. */}
              <div
                className="min-h-0 flex-1 overflow-y-auto overscroll-contain p-4 pb-0"
              >
                <p className="px-2 text-[11px] font-semibold tracking-[0.1em] text-white/45 uppercase">
                  Audio
                </p>
                <div className="mt-2 space-y-1">
                  {playable.audioTracks.map((track) => {
                    const selected = track.id === selectedAudioId;
                    return (
                      <button
                        key={track.id}
                        type="button"
                        onClick={() => {
                          pickedRef.current.audio = true;
                          keepPositionForAudioRef.current(track.id);
                          setSelectedAudioId(track.id);
                          rememberTracks({ audioTrackId: track.id });
                        }}
                        className={`flex w-full items-center justify-between rounded-[10px] px-3 py-2 text-left text-[13px] transition ${
                          selected
                            ? 'bg-white/10 font-semibold text-white'
                            : 'text-white/70 hover:bg-white/[0.06] hover:text-white'
                        }`}
                      >
                        <span className="truncate">
                          {track.language} · {track.codec}
                          {track.codec.includes(track.channels) ? '' : ` ${track.channels}`}
                        </span>
                        {selected && <Check className="h-4 w-4 shrink-0 text-[#F0854C]" />}
                      </button>
                    );
                  })}
                </div>

                <div className="my-3.5 h-px bg-white/10" />

                <p className="px-2 text-[11px] font-semibold tracking-[0.1em] text-white/45 uppercase">
                  Subtitles
                </p>
                <div className="mt-2 space-y-1">
                  {subtitleChoices.map((track) => {
                    const selected = track.id === selectedSubId;
                    return (
                      <button
                        key={track.id}
                        type="button"
                        onClick={() => {
                          pickedRef.current.sub = true;
                          setSelectedSubId(track.id);
                          rememberTracks({ subtitleTrackId: track.id });
                        }}
                        className={`flex w-full items-center justify-between rounded-[10px] px-3 py-2 text-left text-[13px] transition ${
                          selected
                            ? 'bg-white/10 font-semibold text-white'
                            : 'text-white/70 hover:bg-white/[0.06] hover:text-white'
                        }`}
                      >
                        <span className="truncate">
                          {subtitleLabels.get(track.id) ?? track.title}
                          {failedSubIds.has(track.id) && (
                            <span className="text-white/40"> · could not be loaded</span>
                          )}
                          {track.id !== 'off' && subtitleRenderKind(track.format) === 'none' && (
                            <span className="text-white/40">
                              {' '}
                              · {track.format}, not shown in the browser
                            </span>
                          )}
                        </span>
                        {selected && <Check className="h-4 w-4 shrink-0 text-[#F0854C]" />}
                      </button>
                    );
                  })}
                  {session?.role === 'admin' && (
                    <button
                      type="button"
                      onClick={() => {
                        setShowTracksPopover(false);
                        setShowOnlineSubs(true);
                      }}
                      className="flex w-full items-center gap-2 rounded-[10px] px-3 py-2 text-left text-[13px] font-medium text-[#F0854C] transition hover:bg-white/[0.06]"
                    >
                      <SearchIcon className="h-4 w-4 shrink-0" />
                      <span className="flex-1 truncate">Find subtitles online…</span>
                      <ChevronRight className="h-4 w-4 shrink-0 text-white/35" />
                    </button>
                  )}
                </div>
              </div>

              <div className="mx-4 mt-3 mb-4 flex shrink-0 items-center justify-between border-t border-white/10 pt-3">
                <span className="text-[12px] text-white/48">Sync Offset</span>
                <div className="flex items-center gap-1.5 font-mono text-[11px]">
                  <button
                    type="button"
                    onClick={() => setSubOffset((o) => Number((o - 0.5).toFixed(1)))}
                    className="rounded-[6px] bg-white/[0.08] px-2 py-1 text-white/80 hover:bg-white/15"
                  >
                    -0.5s
                  </button>
                  <span className="min-w-[38px] text-center text-white">
                    {subOffset > 0 ? `+${subOffset.toFixed(1)}s` : `${subOffset.toFixed(1)}s`}
                  </span>
                  <button
                    type="button"
                    onClick={() => setSubOffset((o) => Number((o + 0.5).toFixed(1)))}
                    className="rounded-[6px] bg-white/[0.08] px-2 py-1 text-white/80 hover:bg-white/15"
                  >
                    +0.5s
                  </button>
                </div>
              </div>
            </div>
          )}
        </div>

        {/* Scrubber + Timestamps */}
        <div
          className={`flex flex-col gap-2.5 transition-opacity duration-300 ${
            controlsVisible || showStats || showTracksPopover ? 'opacity-100' : 'opacity-0'
          }`}
        >
          <div
            ref={scrubberRef}
            className="relative flex h-4 w-full items-center"
            onPointerMove={(e) => {
              const rect = e.currentTarget.getBoundingClientRect();
              if (rect.width <= 0 || totalDuration <= 0) return;
              const ratio = Math.min(1, Math.max(0, (e.clientX - rect.left) / rect.width));
              setHoverTime(ratio * totalDuration);
            }}
            onPointerLeave={() => {
              if (!isScrubbingRef.current) setHoverTime(null);
            }}
          >
            {hoverTime !== null && (
              <ScrubPreview
                mediaId={playable?.id}
                seconds={hoverTime}
                percent={totalDuration > 0 ? (hoverTime / totalDuration) * 100 : 0}
              />
            )}
            <div className="relative h-1 w-full rounded-[2px] bg-white/22">
              <div
                className="h-full rounded-[2px] bg-[#E25B13]"
                style={{ width: `${progressPct}%` }}
              />
              <div
                className="pointer-events-none absolute top-1/2 h-3 w-3 -translate-x-1/2 -translate-y-1/2 rounded-full bg-white shadow-[0_1px_6px_rgba(0,0,0,0.6)]"
                style={{ left: `${progressPct}%` }}
              />
            </div>
            <input
              type="range"
              min={0}
              max={totalDuration}
              value={currentTime}
              onPointerDown={() => {
                isScrubbingRef.current = true;
              }}
              onChange={(e) => previewSeek(Number(e.target.value))}
              onPointerUp={(e) => {
                isScrubbingRef.current = false;
                if (e.pointerType !== 'mouse') setHoverTime(null);
                commitProgress(Number(e.currentTarget.value));
              }}
              onPointerCancel={() => {
                isScrubbingRef.current = false;
                setHoverTime(null);
              }}
              onKeyUp={(e) => {
                if (
                  e.key === 'ArrowLeft' ||
                  e.key === 'ArrowRight' ||
                  e.key === 'ArrowUp' ||
                  e.key === 'ArrowDown' ||
                  e.key === 'Home' ||
                  e.key === 'End' ||
                  e.key === 'PageUp' ||
                  e.key === 'PageDown'
                ) {
                  commitProgress(Number(e.currentTarget.value));
                }
              }}
              onBlur={(e) => {
                if (isScrubbingRef.current) {
                  isScrubbingRef.current = false;
                  commitProgress(Number(e.currentTarget.value));
                }
              }}
              aria-label="Seek timeline"
              className="absolute inset-0 h-full w-full cursor-pointer opacity-0"
            />
          </div>

          <div className="flex items-center justify-between font-mono text-[12px] text-white/65">
            <span>
              {formatDuration(currentTime)}
              {activeSegment?.kind === 'intro' || inPreviewIntroWindow ? ' · Intro' : ''}
            </span>
            <span>-{formatDuration(remainingSeconds)}</span>
          </div>
        </div>

        {/* Bottom Controls Bar */}
        <div
          className={`flex items-center justify-between transition-opacity duration-300 ${
            controlsVisible || showTracksPopover ? 'opacity-100' : 'opacity-0'
          }`}
        >
          <div className="flex items-center gap-2 sm:gap-3">
            <button
              type="button"
              onClick={() => setIsPlaying((p) => !p)}
              aria-label={isPlaying ? 'Pause' : 'Play'}
              className="flex h-12 w-12 items-center justify-center rounded-full bg-white text-[#141110] transition hover:bg-white/92"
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
              className="kite-glass-btn flex h-10 w-10 items-center justify-center rounded-full text-white"
            >
              <RotateCcw className="h-[17px] w-[17px]" />
            </button>

            <button
              type="button"
              onClick={() => seekTo(currentTime + 10)}
              aria-label="Forward 10 seconds"
              className="kite-glass-btn flex h-10 w-10 items-center justify-center rounded-full text-white"
            >
              <RotateCw className="h-[17px] w-[17px]" />
            </button>

            {/* Phones set the volume with their own buttons: only the mute button stays. */}
            <div className="kite-glass-btn flex h-10 min-w-10 items-center justify-center gap-2.5 rounded-full px-3 sm:px-3.5">
              <button
                type="button"
                onClick={() => {
                  // The slider is hidden on phones: unmuting at volume 0 brings the sound back.
                  if (muted || volume === 0) {
                    setMuted(false);
                    if (volume === 0) setVolume(DEFAULT_VOLUME);
                  } else {
                    setMuted(true);
                  }
                }}
                aria-label={muted || volume === 0 ? 'Unmute' : 'Mute'}
                className="text-white/85 hover:text-white"
              >
                {muted || volume === 0 ? (
                  <VolumeX className="h-[17px] w-[17px]" />
                ) : (
                  <Volume2 className="h-[17px] w-[17px]" />
                )}
              </button>
              <input
                type="range"
                min={0}
                max={1}
                step={0.05}
                value={muted ? 0 : volume}
                onChange={(e) => {
                  setMuted(false);
                  setVolume(Number(e.target.value));
                }}
                aria-label="Volume"
                className="cinema-range hidden h-1 w-20 rounded-full accent-white sm:block"
                style={{
                  background: `linear-gradient(90deg, #FFFFFF ${(muted ? 0 : volume) * 100}%, rgba(255,255,255,0.22) ${(muted ? 0 : volume) * 100}%)`,
                }}
              />
            </div>
          </div>

          <div className="flex items-center gap-2 sm:gap-2.5">
            <button
              ref={tracksButtonRef}
              type="button"
              onClick={() => setShowTracksPopover((v) => !v)}
              aria-label="Audio & Subtitles"
              className={`kite-glass-btn flex h-10 min-w-10 items-center justify-center gap-2 rounded-full px-3 text-[13px] font-medium text-white sm:px-4 ${
                showTracksPopover ? 'bg-white/22' : ''
              }`}
            >
              <Subtitles className="h-4 w-4" />
              <span className="hidden sm:inline">Audio &amp; Subtitles</span>
            </button>

            <button
              type="button"
              onClick={() => setShowStats((v) => !v)}
              aria-label="Toggle Playback Stats"
              title="Playback Stats (I)"
              className={`kite-glass-btn flex h-10 w-10 items-center justify-center rounded-full text-white ${
                showStats ? 'border-[#5BC883]/60 text-[#5BC883]' : ''
              }`}
            >
              <Info className="h-[17px] w-[17px]" />
            </button>

            <button
              type="button"
              onClick={toggleFullscreen}
              aria-label={isFullscreen ? 'Exit fullscreen' : 'Fullscreen'}
              className="kite-glass-btn flex h-10 w-10 items-center justify-center rounded-full text-white"
            >
              {isFullscreen ? (
                <Minimize className="h-[17px] w-[17px]" />
              ) : (
                <Maximize className="h-[17px] w-[17px]" />
              )}
            </button>
          </div>
        </div>
      </div>
      {showOnlineSubs && (
        <OnlineSubtitlesDialog
          mediaId={playable.id}
          title={media.title}
          detail={subtitleHeader}
          onClose={() => setShowOnlineSubs(false)}
          returnFocus={tracksButtonRef}
          onAdded={(trackId) => {
            pickedRef.current.sub = true;
            setSelectedSubId(trackId);
            void queryClient.invalidateQueries({ queryKey: queryKeys.mediaItem(playable.id) });
          }}
        />
      )}
    </div>
  );
}

const CUE_ENTITIES: Record<string, string> = {
  '&amp;': '&',
  '&lt;': '<',
  '&gt;': '>',
};

/** Renders cue text from the server: only <i>, <b>, <u> markup and &amp; &lt; &gt; entities. */
function CueText({ text }: { text: string }) {
  const parts = text.split(/(<\/?[ibu]>)/);
  const nodes: React.ReactNode[] = [];
  const open = { i: false, b: false, u: false };
  parts.forEach((part, index) => {
    const tag = /^<(\/?)([ibu])>$/.exec(part);
    if (tag) {
      open[tag[2] as 'i' | 'b' | 'u'] = tag[1] !== '/';
      return;
    }
    if (!part) return;
    const content = part.replace(/&(amp|lt|gt);/g, (m) => CUE_ENTITIES[m] ?? m);
    nodes.push(
      <span
        key={index}
        className={`${open.i ? 'italic' : ''} ${open.b ? 'font-bold' : ''} ${open.u ? 'underline' : ''}`}
      >
        {content}
      </span>,
    );
  });
  return <>{nodes}</>;
}
