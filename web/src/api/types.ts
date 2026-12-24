export type MediaType = 'movie' | 'show';

export type Resolution = '4K' | '1080p' | '720p';

export type HdrFormat = 'Dolby Vision' | 'HDR10+' | 'HDR10' | 'SDR';

export type VideoCodec = 'HEVC' | 'AV1' | 'H.264' | 'VP9' | (string & {});

export type AudioFormat = 'Dolby Atmos' | 'DTS-HD MA' | 'TrueHD 7.1' | 'EAC3 5.1' | 'AAC 5.1';

export type ContainerFormat = 'MKV' | 'MP4' | 'MOV' | 'TS' | 'M2TS' | 'AVI';

export interface AudioTrack {
  id: string;
  language: string;
  languageCode: string;
  codec: AudioFormat;
  channels: string;
  title: string;
  isDefault?: boolean;
  directPlay: boolean;
  /** The track's index in the file, which the HLS routes take as `audio_track`. */
  streamIndex?: number;
  /** A Night Mode entry (dialogue boost, stereo): `streamIndex` is 1000 + the real track's. */
  nightMode?: boolean;
  /** Plays silent from the file in Chrome and Edge (ALAC, a few PCM kinds): HLS converts it. */
  needsConversion?: boolean;
}

export interface SubtitleTrack {
  id: string;
  language: string;
  languageCode: string;
  format: 'SRT' | 'ASS' | 'PGS' | 'WebVTT';
  title: string;
  isForced?: boolean;
  isDefault?: boolean;
}

/** One text subtitle cue from `GET /api/v1/subtitles/{trackId}` (times in milliseconds). */
export interface SubtitleCue {
  startMs: number;
  endMs: number;
  text: string;
}

export interface CastMember {
  id: string;
  name: string;
  role: string;
  character?: string;
  isDirectorOrCreator?: boolean;
  initials: string;
  tone: string;
}

export interface TechnicalSpecs {
  resolution: Resolution;
  width: number;
  height: number;
  hdr: HdrFormat;
  videoCodec: VideoCodec;
  audioFormat: AudioFormat;
  audioChannels: string;
  container: ContainerFormat;
  bitrateMbps: number;
  fileSizeGb: number;
  directPlay: boolean;
  filePath: string;
  /** Series only, when episodes differ: lowest to highest resolution (e.g. `1080p–4K`). */
  resolutionRange?: string;
}

export interface Episode {
  id: string;
  seasonNumber: number;
  episodeNumber: number;
  title: string;
  synopsis: string;
  durationSeconds: number;
  progressSeconds?: number;
  /** Set by the server: finished or marked as watched. */
  watched?: boolean;
  /** The episode's own image (TMDB still or local thumbnail); falls back to the series image. */
  stillUrl?: string;
  /** The episode file's resolution; absent when the episode has no file. */
  resolution?: Resolution;
}

/** Where to pick up a title shown in the home hero carousel. */
export interface HeroResume {
  /** The episode to resume, when the title is a series. */
  episodeId?: string;
  seasonNumber?: number;
  episodeNumber?: number;
  episodeTitle?: string;
  positionSeconds: number;
  durationSeconds: number;
}

export interface ArtPalette {
  /** Base deep cinema color */
  base: string;
  /** Secondary atmospheric color */
  mid: string;
  /** Subtle cinema highlight tone */
  highlight: string;
  /** Subtle monochrome/warm tint for poster horizon */
  horizon: string;
  /** Optional editorial motif for poster/backdrop */
  motif: 'dune' | 'noir' | 'horizon' | 'monolith' | 'cosmos' | 'studio' | 'vault' | 'orbit';
}

export interface MediaItem {
  id: string;
  type: MediaType;
  title: string;
  tagline: string;
  year: number;
  /** Full release / first-air date, ISO `YYYY-MM-DD`, when the server knows it. */
  releaseDate?: string;
  runtimeMinutes: number;
  durationSeconds: number;
  progressSeconds?: number;
  /** Set by the server: finished or marked as watched (a series: every episode). */
  watched?: boolean;
  rating: string;
  /** TMDB score out of 10 (or the local `.nfo` score); 0 when unknown. */
  score: number;
  /** TMDB vote count, only sent when `score` is TMDB's own. */
  scoreVotes?: number;
  genres: string[];
  synopsis: string;
  addedAt: string;
  featured?: boolean;
  seasonCount?: number;
  episodeCount?: number;
  episodes?: Episode[];
  collectionIds: string[];
  backdropUrl?: string;
  posterUrl?: string;
  logoUrl?: string;
  streamUrl?: string;
  hlsUrl?: string;
  /** HLS stream with the video converted to H.264 by the server (CAR-18). */
  transcodeUrl?: string;
  art: ArtPalette;
  specs: TechnicalSpecs;
  /** The film or series' original language (ISO 639-1, from TMDB), when known. */
  originalLanguage?: string;
  audioTracks: AudioTrack[];
  subtitleTracks: SubtitleTrack[];
  cast: CastMember[];
}

export interface Collection {
  id: string;
  title: string;
  subtitle: string;
  description: string;
  itemIds: string[];
  art: ArtPalette;
  backdropUrl?: string;
  /** ISO 8601; absent in the offline preview. */
  updatedAt?: string;
}

export interface LibraryFolder {
  id: string;
  name: string;
  type: MediaType;
  path: string;
  itemCount: number;
  lastScannedAt: string;
  isScanning?: boolean;
}

/** The signed-in user as `/status` describes them (empty when nobody is signed in). */
export interface AdminAccount {
  username: string;
  role: 'Administrator' | 'Member' | '';
  createdAt: string;
}

export interface ServerStatus {
  version: string;
  uptime: string;
  directPlayReady: boolean;
  telemetryEnabled: false;
  ramUsageMb: number;
  probeEngine: string;
  onboardingCompleted: boolean;
  apiConnected: boolean;
  account: AdminAccount;
}

/** Signed-in user as returned by `GET /api/v1/auth/me` and `POST /api/v1/auth/login`. */
export interface SessionUser {
  id: string;
  username: string;
  display_name: string;
  role: 'admin' | 'member';
  /** Playback preferences of the account (CAR-313); missing from older servers (= on). */
  show_night_mode_tracks?: boolean;
  prefer_direct_play?: boolean;
  prefer_original_audio?: boolean;
  auto_subtitles?: boolean;
  created_at: string;
  updated_at: string;
}

/** The switches of Settings › Playback and Subtitles & Audio, kept per account (CAR-313). */
export interface PlaybackPreferences {
  preferDirectPlay: boolean;
  preferOriginalAudio: boolean;
  autoSubtitles: boolean;
}

/** The device waiting behind a Quick Connect code (`GET /quick-connect/{code}`). */
export interface QuickConnectDevice {
  code: string;
  deviceName: string;
  appName: string;
  appVersion: string;
  requestedAt: string;
  approved: boolean;
}

export interface CreateUserPayload {
  username: string;
  displayName: string;
  password: string;
  role: 'admin' | 'member';
}

export interface OnboardingPayload {
  username: string;
  password: string;
  libraryName: string;
  libraryType: MediaType;
  libraryPath: string;
}

export interface CreateLibraryPayload {
  name: string;
  type: MediaType;
  path: string;
}

/** Where the TMDB key in use comes from (the key itself is never sent to the browser). */
export type TmdbKeySource = 'own' | 'environment' | 'builtIn' | 'none' | 'disabled';

export interface MetadataSettings {
  tmdbConfigured: boolean;
  /** Absent on servers older than v0.3.0. */
  tmdbKeySource?: TmdbKeySource;
  /** `false`: TMDB is turned off, only local `.nfo` files and pictures are used. Absent on older servers. */
  tmdbEnabled?: boolean;
  /** `true`: turned off by `CARAMEL_TMDB_DISABLED` on the server; Settings cannot change it. */
  tmdbDisabledByEnvironment?: boolean;
  /** Ask TheIntroDB for "Skip Intro" / "Skip Credits" times (on by default). */
  onlineSkipTimes?: boolean;
  /** Language asked from TMDB (`en-US`, `fr-FR`…), for the whole server. Absent on older servers. */
  metadataLanguage?: string;
}

/** Why the video chip is not used, when the server can tell (CAR-320). */
export type ChipProblem = 'containerWithoutDevice' | 'noChip' | 'notInThisBuild' | 'driverFailed';

/** What the server found on its machine and whether it uses it (CAR-320). */
export interface HardwareInfo {
  videoChip: {
    /** `VideoToolbox`, `NVENC`, `VA-API`, `Media Foundation`, when an encoder opened. */
    backend: string | null;
    /** `Apple M2 Pro`, `Intel`, `AMD`, `NVIDIA`, when the server can tell. */
    name: string | null;
    inUse: boolean;
    onByDefault: boolean;
    /** Position of the switch. */
    enabled: boolean;
    /** `CARAMEL_TRANSCODE_HW` decides: the switch is locked. */
    setByEnvironment: boolean;
    /** The switch applies when Caramel starts again (Synology Intel). */
    appliesAfterRestart: boolean;
    problem: ChipProblem | null;
    failures: string[];
  };
  processor: { model: string | null; threads: number };
  memory: {
    totalBytes: number | null;
    availableBytes: number | null;
    caramelBytes: number | null;
    guarded: boolean;
  };
}

/** Memory of the TV app lists (Jellyfin API), Settings › Playback (CAR-352). */
export interface ListCacheSettings {
  /** `chosen` in Settings, or set by `CARAMEL_LIST_CACHE_MB` (`environment`, locked). */
  source: 'auto' | 'chosen' | 'environment';
  /** Ceiling in force. Nothing is reserved. */
  limitBytes: number;
  /** What Auto gives on this server. */
  autoBytes: number;
  /** Held right now; 0 after 5 minutes without a request. */
  usedBytes: number;
  /** Memory Auto counts (a container's limit inside Docker), when known. */
  memoryBytes: number | null;
}

/** Update channel of the desktop app (CAR-209). */
export interface UpdateSettings {
  /** `true` only when this server is the Mac/Windows app, which updates itself. */
  available: boolean;
  /** Offer betas as well as stable versions. */
  receiveBetaUpdates: boolean;
  /** The version that runs is a beta (the default of the switch until it is changed). */
  installedIsBeta: boolean;
}

/** Trailer of a film or a series, a YouTube video found on TMDB (CAR-312). */
export interface Trailer {
  youtubeKey: string;
  name: string;
  /** Two-letter language of the video (`fr`, `en`…), when known. */
  language: string | null;
}

/** A skippable part of a movie or episode (CAR-26). */
export type SkipSegmentKind = 'recap' | 'intro' | 'credits' | 'preview';

export interface SkipSegment {
  kind: SkipSegmentKind;
  startSeconds: number;
  endSeconds: number;
  source: 'chapters' | 'the_intro_db';
}

/**
 * Guarantees Director / Creator always appears first in any cast row.
 */
export function orderCastWithDirectorFirst(cast: CastMember[]): CastMember[] {
  const directors: CastMember[] = [];
  const others: CastMember[] = [];

  for (const member of cast) {
    const roleLower = member.role.toLowerCase();
    if (
      member.isDirectorOrCreator ||
      roleLower === 'director' ||
      roleLower === 'creator' ||
      roleLower.includes('director') ||
      roleLower.includes('creator')
    ) {
      directors.push(member);
    } else {
      others.push(member);
    }
  }

  return [...directors, ...others];
}

export function formatDuration(totalSeconds: number): string {
  const safe = Math.max(0, Math.floor(totalSeconds));
  const hours = Math.floor(safe / 3600);
  const minutes = Math.floor((safe % 3600) / 60);
  const seconds = safe % 60;

  if (hours > 0) {
    return `${hours}:${String(minutes).padStart(2, '0')}:${String(seconds).padStart(2, '0')}`;
  }
  return `${minutes}:${String(seconds).padStart(2, '0')}`;
}

export function formatRuntime(minutes: number): string {
  const h = Math.floor(minutes / 60);
  const m = minutes % 60;
  if (h === 0) return `${m}m`;
  if (m === 0) return `${h}h`;
  return `${h}h ${m}m`;
}

export function formatRemaining(durationSeconds: number, progressSeconds: number): string {
  const remainingMinutes = Math.max(1, Math.round((durationSeconds - progressSeconds) / 60));
  if (remainingMinutes >= 60) {
    const h = Math.floor(remainingMinutes / 60);
    const m = remainingMinutes % 60;
    return m > 0 ? `${h}h ${m}m left` : `${h}h left`;
  }
  return `${remainingMinutes}m left`;
}

/** One slide of the home hero carousel (`GET /home/featured`). */
export interface HeroItem extends MediaItem {
  resume?: HeroResume;
}

/** One folder on the Caramel server, offered by the folder picker. */
export interface DirectoryEntry {
  name: string;
  path: string;
}

/** `GET /api/v1/filesystem/directories`: the roots (path null) or the subfolders of a folder. */
export interface DirectoryListing {
  path: string | null;
  parent: string | null;
  directories: DirectoryEntry[];
  truncated: boolean;
}

/** One poster of the welcome screen wall (`GET /api/v1/onboarding/posters`). */
export interface WallPoster {
  title: string;
  url: string;
  /** One of the titles always shown, placed in the first visible slots. */
  fixed: boolean;
}

export interface PosterWall {
  /** Empty without a TMDB key or Internet: cards in Caramel colours are shown instead. */
  posters: WallPoster[];
}

/** `GET /api/v1/filesystem/video-count` */
export interface VideoCount {
  path: string;
  count: number;
  /** Counting stopped early (huge folder): `count` is a minimum. */
  truncated: boolean;
}

export type LibraryScanState = 'pending' | 'scanning' | 'metadata' | 'done' | 'failed';

export interface LibraryScanStatus {
  id: string;
  name: string;
  path: string;
  state: LibraryScanState;
  totalFiles: number;
  processedFiles: number;
  error: string | null;
}

/** Background scan of every library (`/api/v1/libraries/scan`). */
export interface ScanJobStatus {
  state: 'idle' | 'running' | 'done';
  startedAt: string | null;
  finishedAt: string | null;
  totalFiles: number;
  processedFiles: number;
  matched: number;
  needsAttention: number;
  currentFile: string | null;
  libraries: LibraryScanStatus[];
  recent: { id: string; title: string; posterUrl: string | null }[];
}

/** Settings › Active Streams (`/api/v1/streams`, `CAR-114`). */
export type StreamNetwork = 'this_computer' | 'local' | 'tailscale' | 'internet';
export type StreamEventLevel = 'info' | 'warning' | 'problem';

export interface ActiveStream {
  id: string;
  userId: string;
  userName: string;
  avatarColor: string;
  itemId: string;
  title: string;
  /** `S1 · E3 · Episode title` for an episode. */
  subtitle: string | null;
  posterUrl: string | null;
  durationSecs: number | null;
  startedAt: string;
  client: {
    app: string;
    version: string | null;
    device: string | null;
    os: string | null;
    /** `browser`: read from the browser; `detected`: guessed from the app. */
    osSource: 'browser' | 'detected' | null;
  };
  network: StreamNetwork;
  address: string;
  delivery: {
    mode: 'direct' | 'remux' | 'conversion' | null;
    videoConvertedTo: string | null;
    dolbyVision: string | null;
    audioConvertedTo: string | null;
    nightMode: boolean;
    dtsCore: boolean;
    audioTrack: number | null;
  };
  source: {
    video: string | null;
    audio: string | null;
    subtitleTracks: number;
    /** Subtitle track the player says it shows (`Off` for none); `null` when it never said. */
    subtitle: string | null;
    /** Average bitrate of the file. */
    fileBitrateMbps: number | null;
  };
  positionSecs: number | null;
  paused: boolean;
  bufferAheadSecs: number | null;
  /** `player`: the web player says it; `server`: worked out from what was sent. */
  bufferSource: 'player' | 'server' | null;
  preparationSpeed: number | null;
  bitrateMbps: number;
  /** Bytes of film sent since the start. */
  sentBytes: number;
  fallingBehind: boolean;
  problems: number;
}

export interface ActiveStreams {
  streams: ActiveStream[];
  streamsPerAccount: number;
}

export interface StreamEvent {
  at: string;
  level: StreamEventLevel;
  text: string;
  detail?: string;
}

export interface StreamSample {
  at: string;
  positionSecs: number | null;
  bufferAheadSecs: number | null;
  preparationSpeed: number | null;
  bitrateMbps: number;
  segment: number | null;
}

export interface StreamLogs {
  stream: ActiveStream;
  events: StreamEvent[];
}

export interface StreamServer {
  version: string;
  os: string;
  arch: string;
  /** Other films playing now. */
  otherStreams: number;
}

export interface StreamGraph {
  stream: ActiveStream;
  samples: StreamSample[];
  events: StreamEvent[];
  server: StreamServer;
}

export interface StreamHeartbeat {
  mediaId: string;
  positionSeconds: number;
  bufferedAheadSeconds: number | null;
  paused: boolean;
  /** Subtitle track shown: its id, `''` for none. */
  subtitleTrackId?: string;
  ended: boolean;
}

/** The addresses that open Caramel on the home network (CAR-360), `GET /settings/network`. */
export interface NetworkAddresses {
  /** `http://caramel.local`, with the port unless Caramel also answers on port 80. */
  nameUrl: string | null;
  /** `http://<home network IP>:<port>`, for TVs and players that do not know `.local` names. */
  ipUrl: string | null;
  /** Caramel also answers on port 80. */
  port80: boolean;
}

/** A subtitle file OpenSubtitles.com or SubDL offers for a video (CAR-169). */
export interface OnlineSubtitleCandidate {
  provider: 'opensubtitles' | 'subdl';
  /** What the server sends back to the service to download this file. */
  downloadId: string;
  /** ISO 639-1, lowercase (`fr`). */
  language: string;
  /** Release name the file was timed for. */
  release: string;
  hearingImpaired: boolean;
  /** How many times it was downloaded, when the service says (SubDL does not). */
  downloads: number | null;
  /** Timed for this exact file (OpenSubtitles hash match). */
  hashMatch: boolean;
}

/** `GET /api/v1/media/{id}/online-subtitles` (admins). */
export interface OnlineSubtitleSearch {
  candidates: OnlineSubtitleCandidate[];
  /** Which services this server can ask (a build without keys asks none). */
  providers: { openSubtitles: boolean; subDl: boolean };
  /** The services that failed, and why; the others still answered. */
  errors: { provider: OnlineSubtitleCandidate['provider']; message: string }[];
}

/** `POST /api/v1/media/{id}/online-subtitles`: the file saved next to the video. */
export interface OnlineSubtitleSaved {
  trackId: string;
  fileName: string;
  /** Downloads left today, when the service says. */
  remaining: number | null;
}

/** `GET /api/v1/settings/opensubtitles-account` (admins). */
export interface OpenSubtitlesAccount {
  /** `false`: this build has no OpenSubtitles key, an account changes nothing. */
  available: boolean;
  username: string | null;
  /** OpenSubtitles refused the saved account: downloads go without it. */
  refused: boolean;
  /** Downloads a day, once signed in and when the service says. */
  allowedDownloads: number | null;
}

/** `GET /api/v1/settings/auto-subtitles` (admins). */
export interface MissingSubtitlesSettings {
  providers: OnlineSubtitleSearch['providers'];
  enabled: boolean;
  /** Two-letter codes; empty until first turned on. */
  languages: string[];
}
