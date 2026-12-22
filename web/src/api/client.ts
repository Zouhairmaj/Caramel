import type { EmbeddedFont, PgsCue } from '@/lib/subtitleRender';
import { pickDiscoverItems } from '@/lib/discover';
import { pickPreviewHeroItems } from '@/lib/heroSelection';
import type {
  ActiveStreams,
  Collection,
  HeroItem,
  CreateLibraryPayload,
  CreateUserPayload,
  DirectoryListing,
  LibraryFolder,
  MediaItem,
  MediaType,
  MetadataSettings,
  PlaybackPreferences,
  OnboardingPayload,
  PosterWall,
  QuickConnectDevice,
  ScanJobStatus,
  ServerStatus,
  SessionUser,
  SkipSegment,
  StreamGraph,
  StreamHeartbeat,
  StreamLogs,
  SubtitleCue,
  Trailer,
  UpdateSettings,
  HardwareInfo,
  ListCacheSettings,
  MissingSubtitlesSettings,
  OpenSubtitlesAccount,
  NetworkAddresses,
  OnlineSubtitleCandidate,
  OnlineSubtitleSaved,
  OnlineSubtitleSearch,
  VideoCount,
} from './types';

const API_BASE = '/api/v1';
const CATALOG_LIMIT = 2000;
const REQUEST_TIMEOUT_MS = 8000;
const LONG_REQUEST_TIMEOUT_MS = 300_000;
/** The server closes a forgotten system folder dialog after 5 minutes. */
const NATIVE_DIALOG_TIMEOUT_MS = 330_000;
const STORAGE_KEY_LIBRARIES = 'caramel.preview.libraries.v1';
const STORAGE_KEY_STATUS = 'caramel.preview.status.v1';
const STORAGE_KEY_PROGRESS = 'caramel.preview.progress.v1';
const STORAGE_KEY_TMDB = 'caramel.settings.tmdb_key.v1';

export class ApiUnavailableError extends Error {
  /** The HTTP status that made the API look missing (404, 502…), when there was a response. */
  readonly status: number | undefined;

  constructor(message: string, status?: number) {
    super(message);
    this.name = 'ApiUnavailableError';
    this.status = status;
  }
}

export class ApiHttpError extends Error {
  readonly status: number;

  constructor(status: number, message: string) {
    super(message);
    this.name = 'ApiHttpError';
    this.status = status;
  }
}

/** The server's error body (`{"code": "…", "error": "…"}`) from an [`ApiHttpError`], if any. */
function apiErrorBody(err: unknown): { code?: unknown; error?: unknown } {
  if (err instanceof ApiHttpError) {
    try {
      const parsed: unknown = JSON.parse(err.message.replace(/^API \d+: /, ''));
      if (parsed && typeof parsed === 'object') return parsed;
    } catch {
      // Not JSON: no body to read.
    }
  }
  return {};
}

/** The server's own error sentence, or `fallback`. */
export function apiErrorMessage(err: unknown, fallback: string): string {
  const { error } = apiErrorBody(err);
  return typeof error === 'string' && error.trim() ? error : fallback;
}

/** The server's error code (`download_limit`, `provider_failed`…), if any. */
export function apiErrorCode(err: unknown): string | undefined {
  const { code } = apiErrorBody(err);
  return typeof code === 'string' ? code : undefined;
}

function isUnavailableError(err: unknown): boolean {
  return err instanceof ApiUnavailableError;
}

/** Set once any real Caramel API response arrives; the offline preview never sets it. */
let realServerSeen = false;

type UnauthorizedHandler = () => void;
let unauthorizedHandler: UnauthorizedHandler | null = null;
let sessionCheck: Promise<void> | null = null;

/**
 * Register what happens when a write is rejected because the session is gone
 * (the router sends the user to `/login`). Returns an unregister function.
 */
export function setUnauthorizedHandler(handler: UnauthorizedHandler): () => void {
  unauthorizedHandler = handler;
  return () => {
    if (unauthorizedHandler === handler) unauthorizedHandler = null;
  };
}

/**
 * A 401 on a write can also mean "wrong current password" while the session is fine,
 * so confirm with `GET /auth/me` before treating it as a lost session.
 * Concurrent 401s share one check.
 */
function confirmSessionLost(): Promise<void> {
  sessionCheck ??= (async () => {
    try {
      const user = await caramelApi.getSessionUser();
      if (user === null) unauthorizedHandler?.();
    } catch {
      // Server unreachable or erroring: keep the user where they are.
    } finally {
      sessionCheck = null;
    }
  })();
  return sessionCheck;
}

/**
 * Since the whole library needs a session (reads included), any 401 outside `/auth/*` may
 * mean the session ended (expired, password changed, account removed). `/auth/me` decides.
 */
function isSessionLostCandidate(path: string, status: number): boolean {
  if (status !== 401) return false;
  return !path.startsWith('/auth/');
}

async function fetchJson<T>(
  path: string,
  init?: RequestInit,
  timeoutMs: number = REQUEST_TIMEOUT_MS,
): Promise<T> {
  const controller = new AbortController();
  const timeout = window.setTimeout(() => controller.abort(), timeoutMs);
  // A caller's own signal (e.g. a subtitle window no longer needed) cancels the request too.
  const callerSignal = init?.signal;
  const onCallerAbort = () => controller.abort();
  if (callerSignal?.aborted) controller.abort();
  else callerSignal?.addEventListener('abort', onCallerAbort, { once: true });

  try {
    let response: Response;
    try {
      response = await fetch(`${API_BASE}${path}`, {
        ...init,
        headers: {
          'Content-Type': 'application/json',
          ...(init?.headers ?? {}),
        },
        signal: controller.signal,
      });
    } catch (err) {
      throw new ApiUnavailableError(
        err instanceof Error ? err.message : 'Network error reaching Caramel API',
      );
    }

    // 404 / 502 / 503 / 504 indicate the backend API is not reachable/mounted yet.
    if (
      response.status === 404 ||
      response.status === 502 ||
      response.status === 503 ||
      response.status === 504
    ) {
      throw new ApiUnavailableError(`API unavailable (${response.status})`, response.status);
    }

    if (!response.ok) {
      let detail = response.statusText;
      try {
        const errText = await response.text();
        if (errText.trim()) detail = errText.trim();
      } catch {
        // Ignore body read failure.
      }
      // Any HTTP error that is not "API missing" still came from a real Caramel server.
      realServerSeen = true;
      if (isSessionLostCandidate(path, response.status)) {
        await confirmSessionLost();
      }
      throw new ApiHttpError(response.status, `API ${response.status}: ${detail}`);
    }

    // Handle 204 No Content or empty bodies cleanly without JSON parse error.
    // The SPA fallback always answers with HTML, so an empty success is a real server too.
    if (response.status === 204 || response.headers.get('content-length') === '0') {
      realServerSeen = true;
      return undefined as T;
    }

    const text = await response.text();
    if (!text.trim()) {
      realServerSeen = true;
      return undefined as T;
    }

    const contentType = response.headers.get('content-type') ?? '';
    if (!contentType.includes('application/json')) {
      throw new ApiUnavailableError('Non-JSON response from API (likely SPA fallback)');
    }
    realServerSeen = true;

    return JSON.parse(text) as T;
  } finally {
    window.clearTimeout(timeout);
    callerSignal?.removeEventListener('abort', onCallerAbort);
  }
}

function readStored<T>(key: string, fallback: T): T {
  try {
    const raw = window.localStorage.getItem(key);
    if (!raw) return fallback;
    return JSON.parse(raw) as T;
  } catch {
    return fallback;
  }
}

function writeStored<T>(key: string, value: T): void {
  try {
    window.localStorage.setItem(key, JSON.stringify(value));
  } catch {
    // Ignore storage quota errors in private browsing.
  }
}

/** What the preview stores in place of a TMDB key. */
const PREVIEW_TMDB_MARKER = 'preview';

/**
 * Removes what the offline preview keeps in the browser (watch progress, the "TMDB key
 * entered" marker). Against a real server those copies are leftovers of older versions,
 * which stored the real key and real progress there: they go at sign-out and at the next
 * saved key, so the next person on this browser finds nothing.
 */
function clearBrowserCopies(): void {
  if (!realServerSeen) return;
  try {
    window.localStorage.removeItem(STORAGE_KEY_TMDB);
    window.localStorage.removeItem(STORAGE_KEY_PROGRESS);
  } catch {
    // Ignore storage errors in private browsing.
  }
}

function getPreviewProgressMap(): Record<string, number> {
  return readStored<Record<string, number>>(STORAGE_KEY_PROGRESS, {});
}

function applyPreviewProgress(items: MediaItem[]): MediaItem[] {
  const progressMap = getPreviewProgressMap();
  return items.map((item) => {
    const saved = progressMap[item.id];
    const updatedEpisodes = item.episodes?.map((ep) => {
      const epSaved = progressMap[`${item.id}:${ep.id}`];
      return typeof epSaved === 'number' ? { ...ep, progressSeconds: epSaved } : ep;
    });

    return {
      ...item,
      ...(typeof saved === 'number' ? { progressSeconds: saved } : {}),
      ...(updatedEpisodes ? { episodes: updatedEpisodes } : {}),
    };
  });
}

type MockDataModule = typeof import('./mockData');
let mockDataPromise: Promise<MockDataModule> | null = null;

function loadMockData(): Promise<MockDataModule> {
  mockDataPromise ??= import('./mockData');
  return mockDataPromise;
}

async function previewSessionUser(): Promise<SessionUser> {
  const { MOCK_SERVER_STATUS } = await loadMockData();
  const status = readStored<ServerStatus>(STORAGE_KEY_STATUS, MOCK_SERVER_STATUS);
  return {
    id: 'preview',
    username: status.account.username,
    display_name: status.account.username,
    role: 'admin',
    created_at: status.account.createdAt,
    updated_at: status.account.createdAt,
  };
}

/**
 * The offline preview (no Caramel API mounted) is always signed in. A real server that is
 * momentarily unreachable (502 behind a proxy, timeout) must not fall back to that fake session:
 * only treat auth as preview when the status endpoint is unreachable too.
 */
async function isOfflinePreview(): Promise<boolean> {
  // Once a real server answered in this tab, a failure means it is down, not a preview.
  if (realServerSeen) return false;
  try {
    await fetchJson<ServerStatus>('/system/status');
    return false;
  } catch (err) {
    // A concurrent request may have reached the real server while this probe failed.
    return isUnavailableError(err) && !realServerSeen;
  }
}

/** Offline preview (no server): the onboarding scan is over at once. */
const PREVIEW_SCAN_DONE: ScanJobStatus = {
  state: 'done',
  startedAt: null,
  finishedAt: null,
  totalFiles: 0,
  processedFiles: 0,
  matched: 0,
  needsAttention: 0,
  currentFile: null,
  libraries: [],
  recent: [],
};

export const caramelApi = {
  /** Current session user, `null` when signed out. The offline preview is always signed in. */
  async getSessionUser(): Promise<SessionUser | null> {
    try {
      const data = await fetchJson<{ user: SessionUser }>('/auth/me');
      return data?.user ?? null;
    } catch (err) {
      if (err instanceof ApiHttpError && err.status === 401) return null;
      if (isUnavailableError(err) && (await isOfflinePreview())) return await previewSessionUser();
      throw err;
    }
  },

  async login(username: string, password: string): Promise<SessionUser> {
    try {
      const data = await fetchJson<{ user: SessionUser }>('/auth/login', {
        method: 'POST',
        body: JSON.stringify({ username, password }),
      });
      return data.user;
    } catch (err) {
      if (isUnavailableError(err) && (await isOfflinePreview())) return await previewSessionUser();
      throw err;
    }
  },

  /**
   * Throws unless the server cleared the session cookie (it is HttpOnly and lasts 30 days).
   * No preview fallback: after a reload with the NAS down, the tab cannot tell an outage from
   * the offline preview, and pretending the sign-out worked would bring the user back later.
   */
  async logout(): Promise<void> {
    await fetchJson<void>('/auth/logout', { method: 'POST' });
    clearBrowserCopies();
  },

  async getServerStatus(): Promise<ServerStatus> {
    try {
      const data = await fetchJson<ServerStatus>('/system/status');
      return { ...data, apiConnected: true };
    } catch (err) {
      if (!isUnavailableError(err)) throw err;
      const { MOCK_SERVER_STATUS } = await loadMockData();
      return readStored<ServerStatus>(STORAGE_KEY_STATUS, MOCK_SERVER_STATUS);
    }
  },

  /**
   * The catalog as cards: what grids and rails show (poster, title, genres, badges,
   * progress). Cast, tracks and synopsis come empty; a title's own page loads them with
   * `getMediaById`. About ten times lighter than the full records.
   */
  async getMediaList(type?: MediaType, limit = CATALOG_LIMIT): Promise<MediaItem[]> {
    try {
      const params = new URLSearchParams({ limit: String(limit), fields: 'card' });
      if (type) params.set('type', type);
      return await fetchJson<MediaItem[]>(`/media?${params.toString()}`);
    } catch (err) {
      if (!isUnavailableError(err) || !(await isOfflinePreview())) throw err;
      const { MOCK_MEDIA } = await loadMockData();
      const items = applyPreviewProgress(MOCK_MEDIA);
      return type ? items.filter((item) => item.type === type) : items;
    }
  },

  async searchMedia(query: string, limit = 50): Promise<MediaItem[]> {
    const trimmed = query.trim();
    if (!trimmed) return [];
    try {
      const params = new URLSearchParams({ q: trimmed, limit: String(limit) });
      return await fetchJson<MediaItem[]>(`/search?${params.toString()}`);
    } catch (err) {
      if (!isUnavailableError(err) || !(await isOfflinePreview())) throw err;
      const { MOCK_MEDIA } = await loadMockData();
      const needle = trimmed.toLowerCase();
      return applyPreviewProgress(MOCK_MEDIA)
        .filter((item) => {
          const hay = [
            item.title,
            item.tagline,
            String(item.year),
            ...item.genres,
            ...item.cast.map((c) => c.name),
            ...item.cast.map((c) => c.character ?? ''),
          ]
            .join(' ')
            .toLowerCase();
          return hay.includes(needle);
        })
        .slice(0, limit);
    }
  },

  /** Titles for the home hero carousel: in-progress first, then the latest additions. */
  async getHomeFeatured(): Promise<HeroItem[]> {
    try {
      return await fetchJson<HeroItem[]>('/home/featured');
    } catch (err) {
      if (!isUnavailableError(err) || !(await isOfflinePreview())) throw err;
      const { MOCK_MEDIA } = await loadMockData();
      return pickPreviewHeroItems(applyPreviewProgress(MOCK_MEDIA));
    }
  },

  /** The home « Discover » rail: best rated titles of the whole library, not watched yet. */
  async getHomeDiscover(): Promise<MediaItem[]> {
    try {
      return await fetchJson<MediaItem[]>('/home/discover');
    } catch (err) {
      if (!isUnavailableError(err) || !(await isOfflinePreview())) throw err;
      const { MOCK_MEDIA } = await loadMockData();
      return pickDiscoverItems(applyPreviewProgress(MOCK_MEDIA));
    }
  },

  async getMediaById(id: string): Promise<MediaItem | null> {
    try {
      return await fetchJson<MediaItem>(`/media/${encodeURIComponent(id)}`);
    } catch (err) {
      if (!isUnavailableError(err)) throw err;
      const { MOCK_MEDIA } = await loadMockData();
      const items = applyPreviewProgress(MOCK_MEDIA);
      return items.find((item) => item.id === id) ?? null;
    }
  },

  /** Titles that share the most genres with `id`, as cards (the "More like this" row). */
  async getRelatedMedia(id: string, limit = 8): Promise<MediaItem[]> {
    try {
      return await fetchJson<MediaItem[]>(
        `/media/${encodeURIComponent(id)}/related?limit=${limit}`,
      );
    } catch (err) {
      if (!isUnavailableError(err) || !(await isOfflinePreview())) throw err;
      const { MOCK_MEDIA } = await loadMockData();
      const items = applyPreviewProgress(MOCK_MEDIA);
      const media = items.find((item) => item.id === id);
      if (!media) return [];
      const shared = (item: MediaItem) =>
        item.genres.filter((g) => media.genres.includes(g)).length;
      return items
        .filter((item) => item.id !== id)
        .sort((a, b) => shared(b) - shared(a))
        .slice(0, limit);
    }
  },

  async getCollections(): Promise<Collection[]> {
    try {
      return await fetchJson<Collection[]>('/collections');
    } catch (err) {
      // Sample collections are for the offline preview only, never for a real server that is down.
      if (!isUnavailableError(err) || !(await isOfflinePreview())) throw err;
      const { MOCK_COLLECTIONS } = await loadMockData();
      return MOCK_COLLECTIONS;
    }
  },

  async getLibraries(): Promise<LibraryFolder[]> {
    try {
      return await fetchJson<LibraryFolder[]>('/libraries');
    } catch (err) {
      if (!isUnavailableError(err)) throw err;
      const { MOCK_LIBRARIES } = await loadMockData();
      return readStored<LibraryFolder[]>(STORAGE_KEY_LIBRARIES, MOCK_LIBRARIES);
    }
  },

  /** Folders on the server (roots when `path` is empty), for the folder picker. */
  async listDirectories(path?: string): Promise<DirectoryListing> {
    const query = path ? `?path=${encodeURIComponent(path)}` : '';
    return fetchJson<DirectoryListing>(`/filesystem/directories${query}`);
  },

  /** Whether "Browse…" can open the system folder dialog (browser on the server's computer). */
  async nativeFolderPickerAvailable(): Promise<boolean> {
    try {
      const res = await fetchJson<{ available: boolean }>('/filesystem/native-picker');
      return Boolean(res?.available);
    } catch {
      return false;
    }
  },

  /** Opens Finder / Explorer on the server's computer; `null` when the user cancels. */
  async openNativeFolderPicker(): Promise<string | null> {
    const res = await fetchJson<{ path: string | null }>(
      '/filesystem/native-picker',
      { method: 'POST' },
      NATIVE_DIALOG_TIMEOUT_MS,
    );
    return res?.path ?? null;
  },

  /** Welcome screen posters; none when the server is unreachable (preview). */
  async getPosterWall(): Promise<PosterWall> {
    try {
      return await fetchJson<PosterWall>('/onboarding/posters', undefined, 40_000);
    } catch (err) {
      if (!isUnavailableError(err)) throw err;
      return { posters: [] };
    }
  },

  async countVideos(path: string): Promise<VideoCount> {
    return fetchJson<VideoCount>(
      `/filesystem/video-count?path=${encodeURIComponent(path)}`,
      undefined,
      30_000,
    );
  },

  /** Scan every library in the background; progress via {@link getScanStatus}. */
  async startScanAll(): Promise<ScanJobStatus> {
    try {
      return await fetchJson<ScanJobStatus>('/libraries/scan', { method: 'POST' });
    } catch (err) {
      if (!isUnavailableError(err) || !(await isOfflinePreview())) throw err;
      return PREVIEW_SCAN_DONE;
    }
  },

  async getScanStatus(): Promise<ScanJobStatus> {
    try {
      return await fetchJson<ScanJobStatus>('/libraries/scan');
    } catch (err) {
      if (!isUnavailableError(err) || !(await isOfflinePreview())) throw err;
      return PREVIEW_SCAN_DONE;
    }
  },

  async addLibrary(payload: CreateLibraryPayload): Promise<LibraryFolder> {
    try {
      return await fetchJson<LibraryFolder>('/libraries', {
        method: 'POST',
        body: JSON.stringify(payload),
      });
    } catch (err) {
      if (!isUnavailableError(err)) throw err;
      const { MOCK_LIBRARIES } = await loadMockData();
      const libraries = readStored<LibraryFolder[]>(STORAGE_KEY_LIBRARIES, MOCK_LIBRARIES);
      const created: LibraryFolder = {
        id: `lib-${Date.now()}`,
        name: payload.name.trim(),
        type: payload.type,
        path: payload.path.trim(),
        itemCount: 0,
        lastScannedAt: 'Just now',
      };
      writeStored(STORAGE_KEY_LIBRARIES, [...libraries, created]);
      return created;
    }
  },

  async scanLibrary(id: string): Promise<LibraryFolder> {
    try {
      return await fetchJson<LibraryFolder>(
        `/libraries/${encodeURIComponent(id)}/scan`,
        {
          method: 'POST',
        },
        LONG_REQUEST_TIMEOUT_MS,
      );
    } catch (err) {
      if (!isUnavailableError(err)) throw err;
      await new Promise((resolve) => window.setTimeout(resolve, 750));
      const { MOCK_LIBRARIES } = await loadMockData();
      const libraries = readStored<LibraryFolder[]>(STORAGE_KEY_LIBRARIES, MOCK_LIBRARIES);
      const updated = libraries.map((lib) =>
        lib.id === id
          ? {
              ...lib,
              lastScannedAt: 'Just now',
              itemCount: lib.itemCount > 0 ? lib.itemCount : lib.type === 'movie' ? 18 : 6,
            }
          : lib,
      );
      writeStored(STORAGE_KEY_LIBRARIES, updated);
      const match = updated.find((lib) => lib.id === id);
      if (!match) {
        throw new Error('Library not found');
      }
      return match;
    }
  },

  async removeLibrary(id: string): Promise<void> {
    try {
      await fetchJson<void>(`/libraries/${encodeURIComponent(id)}`, {
        method: 'DELETE',
      });
    } catch (err) {
      if (!isUnavailableError(err)) throw err;
      const { MOCK_LIBRARIES } = await loadMockData();
      const libraries = readStored<LibraryFolder[]>(STORAGE_KEY_LIBRARIES, MOCK_LIBRARIES);
      writeStored(
        STORAGE_KEY_LIBRARIES,
        libraries.filter((lib) => lib.id !== id),
      );
    }
  },

  async completeOnboarding(payload: OnboardingPayload): Promise<ServerStatus> {
    try {
      return await fetchJson<ServerStatus>(
        '/onboarding/complete',
        {
          method: 'POST',
          body: JSON.stringify(payload),
        },
        LONG_REQUEST_TIMEOUT_MS,
      );
    } catch (err) {
      if (!isUnavailableError(err)) throw err;
      const { MOCK_LIBRARIES, MOCK_SERVER_STATUS } = await loadMockData();
      const currentStatus = readStored<ServerStatus>(STORAGE_KEY_STATUS, MOCK_SERVER_STATUS);
      const nextStatus: ServerStatus = {
        ...currentStatus,
        onboardingCompleted: true,
        account: {
          username: payload.username.trim(),
          role: 'Administrator',
          createdAt: new Date().toISOString().slice(0, 10),
        },
      };
      writeStored(STORAGE_KEY_STATUS, nextStatus);

      const libraries = readStored<LibraryFolder[]>(STORAGE_KEY_LIBRARIES, MOCK_LIBRARIES);
      const exists = libraries.some((lib) => lib.path === payload.libraryPath.trim());
      if (!exists && payload.libraryPath.trim()) {
        const added: LibraryFolder = {
          id: `lib-${Date.now()}`,
          name:
            payload.libraryName.trim() ||
            (payload.libraryType === 'movie' ? 'Movies' : 'Series'),
          type: payload.libraryType,
          path: payload.libraryPath.trim(),
          itemCount: payload.libraryType === 'movie' ? 8 : 4,
          lastScannedAt: 'Just now',
        };
        writeStored(STORAGE_KEY_LIBRARIES, [added, ...libraries]);
      }

      return nextStatus;
    }
  },

  /** The title's trailer; `null` when it has none or when the server is offline. */
  async getMediaTrailer(mediaId: string): Promise<Trailer | null> {
    try {
      return await fetchJson<Trailer | null>(`/media/${encodeURIComponent(mediaId)}/trailer`);
    } catch (err) {
      if (isUnavailableError(err)) return null;
      throw err;
    }
  },

  /** "Skip Intro" / "Skip Credits" times; empty when unknown or when the server is offline. */
  async getMediaSegments(mediaId: string): Promise<SkipSegment[]> {
    try {
      return await fetchJson<SkipSegment[]>(
        `/media/${encodeURIComponent(mediaId)}/segments`,
        undefined,
        20_000,
      );
    } catch (err) {
      if (isUnavailableError(err)) return [];
      throw err;
    }
  },

  /**
   * Tracks an episode should start with, from the languages this account last chose in its
   * series (CAR-111). `null` keeps the file's own default; `'off'` turns subtitles off.
   */
  async getTrackPrefs(
    episodeId: string,
  ): Promise<{ audioTrackId: string | null; subtitleTrackId: string | null }> {
    try {
      return await fetchJson<{ audioTrackId: string | null; subtitleTrackId: string | null }>(
        `/media/${encodeURIComponent(episodeId)}/track-prefs`,
      );
    } catch (err) {
      if (isUnavailableError(err)) return { audioTrackId: null, subtitleTrackId: null };
      throw err;
    }
  },

  /** Remembers the audio or subtitle track just picked in an episode, for its series. */
  async saveTrackPrefs(
    episodeId: string,
    prefs: { audioTrackId?: string; subtitleTrackId?: string },
  ): Promise<void> {
    try {
      await fetchJson<void>(`/media/${encodeURIComponent(episodeId)}/track-prefs`, {
        method: 'PUT',
        body: JSON.stringify(prefs),
      });
    } catch (err) {
      if (!isUnavailableError(err)) throw err;
    }
  },

  /** Subtitles OpenSubtitles.com and SubDL offer for a video, in these languages (admins). */
  async searchOnlineSubtitles(
    mediaId: string,
    languages: string[],
    signal?: AbortSignal,
  ): Promise<OnlineSubtitleSearch> {
    const query = languages.length ? `?languages=${languages.map(encodeURIComponent).join(',')}` : '';
    return fetchJson<OnlineSubtitleSearch>(
      `/media/${encodeURIComponent(mediaId)}/online-subtitles${query}`,
      { signal },
      30_000,
    );
  },

  /** Downloads one of them and saves it next to the video; it becomes a subtitle track. */
  async downloadOnlineSubtitle(
    mediaId: string,
    candidate: OnlineSubtitleCandidate,
  ): Promise<OnlineSubtitleSaved> {
    return fetchJson<OnlineSubtitleSaved>(
      `/media/${encodeURIComponent(mediaId)}/online-subtitles`,
      {
        method: 'POST',
        body: JSON.stringify({
          provider: candidate.provider,
          downloadId: candidate.downloadId,
          language: candidate.language,
          hearingImpaired: candidate.hearingImpaired,
        }),
      },
      60_000,
    );
  },

  /** Text subtitle cues of `trackId` that start in `[startMs, endMs)` (milliseconds). */
  async getSubtitleCues(trackId: string, startMs: number, endMs: number): Promise<SubtitleCue[]> {
    const query = `start_ms=${Math.max(0, Math.floor(startMs))}&end_ms=${Math.floor(endMs)}`;
    const body = await fetchJson<{ cues: SubtitleCue[] }>(
      `/subtitles/${encodeURIComponent(trackId)}?${query}`,
      undefined,
      60_000,
    );
    return body.cues;
  },

  /** MKV font attachments of a media file (ASS styling); empty when it has none. */
  async getMediaFonts(mediaId: string): Promise<EmbeddedFont[]> {
    try {
      return await fetchJson<EmbeddedFont[]>(
        `/media/${encodeURIComponent(mediaId)}/fonts`,
        undefined,
        30_000,
      );
    } catch (err) {
      if (isUnavailableError(err)) return [];
      throw err;
    }
  },

  /** URL of the raw ASS/SSA script of an embedded track, for JASSUB. */
  assSubtitleUrl(mediaId: string, trackId: string): string {
    return `${API_BASE}/media/${encodeURIComponent(mediaId)}/subtitles/${encodeURIComponent(trackId)}.ass`;
  },

  /** Decoded Blu-ray PGS bitmaps of `trackId` shown in `[startMs, endMs)` (≤ 10 minutes). */
  async getPgsCues(
    mediaId: string,
    trackId: string,
    startMs: number,
    endMs: number,
    signal?: AbortSignal,
  ): Promise<PgsCue[]> {
    const query = `start_ms=${Math.max(0, Math.floor(startMs))}&end_ms=${Math.floor(endMs)}`;
    return fetchJson<PgsCue[]>(
      `/media/${encodeURIComponent(mediaId)}/subtitles/${encodeURIComponent(trackId)}/pgs?${query}`,
      { signal },
      60_000,
    );
  },

  async updatePlaybackProgress(
    mediaId: string,
    progressSeconds: number,
    episodeId?: string,
  ): Promise<void> {
    try {
      await fetchJson<void>(`/media/${encodeURIComponent(mediaId)}/progress`, {
        method: 'PUT',
        body: JSON.stringify({ progressSeconds, episodeId }),
      });
    } catch (err) {
      // Preview only: a real server that is briefly unreachable must not leave what this
      // account watched in the browser, readable by whoever uses it next.
      if (!isUnavailableError(err) || !(await isOfflinePreview())) throw err;
      const progressMap = getPreviewProgressMap();
      const clamped = Math.max(0, Math.floor(progressSeconds));
      if (episodeId) {
        progressMap[`${mediaId}:${episodeId}`] = clamped;
      }
      progressMap[mediaId] = clamped;
      writeStored(STORAGE_KEY_PROGRESS, progressMap);
    }
  },

  /**
   * Mark a title (or one episode) as watched or unwatched on the server.
   * Watched stores the full duration as progress; unwatched resets it to zero.
   */
  async setWatched(
    mediaId: string,
    watched: boolean,
    durationSeconds: number,
    episodeId?: string,
  ): Promise<void> {
    const progressSeconds = watched ? Math.max(0, Math.floor(durationSeconds)) : 0;
    try {
      await fetchJson<void>(`/media/${encodeURIComponent(mediaId)}/progress`, {
        method: 'PUT',
        body: JSON.stringify({ progressSeconds, completed: watched, episodeId }),
      });
    } catch (err) {
      if (!isUnavailableError(err) || !(await isOfflinePreview())) throw err;
      const progressMap = getPreviewProgressMap();
      progressMap[episodeId ? `${mediaId}:${episodeId}` : mediaId] = progressSeconds;
      writeStored(STORAGE_KEY_PROGRESS, progressMap);
    }
  },

  /** Every account (admin only). The offline preview has just its own fake admin. */
  async listUsers(): Promise<SessionUser[]> {
    try {
      return await fetchJson<SessionUser[]>('/users');
    } catch (err) {
      if (isUnavailableError(err) && (await isOfflinePreview())) return [await previewSessionUser()];
      throw err;
    }
  },

  async createUser(payload: CreateUserPayload): Promise<SessionUser> {
    return fetchJson<SessionUser>('/users', {
      method: 'POST',
      body: JSON.stringify(payload),
    });
  },

  async deleteUser(id: string): Promise<void> {
    await fetchJson<void>(`/users/${encodeURIComponent(id)}`, { method: 'DELETE' });
  },

  async resetUserPassword(id: string, password: string): Promise<void> {
    await fetchJson<void>(`/users/${encodeURIComponent(id)}/password`, {
      method: 'PUT',
      body: JSON.stringify({ password }),
    });
  },

  async updatePassword(currentPassword: string, nextPassword: string): Promise<void> {
    await fetchJson<void>('/account/password', {
      method: 'POST',
      body: JSON.stringify({ currentPassword, nextPassword }),
    });
  },

  async findQuickConnectDevice(code: string): Promise<QuickConnectDevice> {
    return fetchJson<QuickConnectDevice>(`/quick-connect/${encodeURIComponent(code)}`);
  },

  async approveQuickConnect(code: string, userId?: string): Promise<void> {
    await fetchJson<void>(`/quick-connect/${encodeURIComponent(code)}/approve`, {
      method: 'POST',
      body: JSON.stringify(userId ? { userId } : {}),
    });
  },

  async getMetadataSettings(): Promise<MetadataSettings> {
    try {
      return await fetchJson<MetadataSettings>('/settings/metadata');
    } catch (err) {
      if (!isUnavailableError(err)) throw err;
      let saved = '';
      try {
        saved = window.localStorage.getItem(STORAGE_KEY_TMDB) ?? '';
      } catch {
        // Ignore storage errors in private browsing.
      }
      return { tmdbConfigured: saved.trim().length > 0 };
    }
  },

  /** Saves some of the signed-in account's playback preferences (CAR-313). */
  async updatePlaybackPreferences(prefs: Partial<PlaybackPreferences>): Promise<SessionUser> {
    return await fetchJson<SessionUser>('/users/me', {
      method: 'PATCH',
      body: JSON.stringify(prefs),
    });
  },

  async setOnlineSkipTimes(enabled: boolean): Promise<MetadataSettings> {
    return await fetchJson<MetadataSettings>('/settings/metadata', {
      method: 'PUT',
      body: JSON.stringify({ onlineSkipTimes: enabled }),
    });
  },

  async getNetworkAddresses(): Promise<NetworkAddresses> {
    return await fetchJson<NetworkAddresses>('/settings/network');
  },

  async getHardware(): Promise<HardwareInfo> {
    return await fetchJson<HardwareInfo>('/settings/hardware');
  },

  async setVideoChipEnabled(enabled: boolean): Promise<HardwareInfo> {
    return await fetchJson<HardwareInfo>('/settings/hardware', {
      method: 'PUT',
      body: JSON.stringify({ videoChipEnabled: enabled }),
    });
  },

  async getListCache(): Promise<ListCacheSettings> {
    return await fetchJson<ListCacheSettings>('/settings/list-cache');
  },

  /** `null`: back to Auto. */
  async setListCacheLimit(limitMb: number | null): Promise<ListCacheSettings> {
    return await fetchJson<ListCacheSettings>('/settings/list-cache', {
      method: 'PUT',
      body: JSON.stringify({ limitMb }),
    });
  },

  async clearListCache(): Promise<ListCacheSettings> {
    return await fetchJson<ListCacheSettings>('/settings/list-cache/clear', { method: 'POST' });
  },

  async getOpenSubtitlesAccount(): Promise<OpenSubtitlesAccount> {
    return await fetchJson<OpenSubtitlesAccount>('/settings/opensubtitles-account');
  },

  async connectOpenSubtitles(username: string, password: string): Promise<OpenSubtitlesAccount> {
    return await fetchJson<OpenSubtitlesAccount>('/settings/opensubtitles-account', {
      method: 'PUT',
      body: JSON.stringify({ username, password }),
    });
  },

  async removeOpenSubtitlesAccount(): Promise<OpenSubtitlesAccount> {
    return await fetchJson<OpenSubtitlesAccount>('/settings/opensubtitles-account', {
      method: 'DELETE',
    });
  },

  async getMissingSubtitles(): Promise<MissingSubtitlesSettings> {
    return await fetchJson<MissingSubtitlesSettings>('/settings/auto-subtitles');
  },

  async setMissingSubtitles(enabled: boolean, languages: string[]): Promise<MissingSubtitlesSettings> {
    return await fetchJson<MissingSubtitlesSettings>('/settings/auto-subtitles', {
      method: 'PUT',
      body: JSON.stringify({ enabled, languages }),
    });
  },

  async getUpdateSettings(): Promise<UpdateSettings> {
    return await fetchJson<UpdateSettings>('/settings/updates');
  },

  async setReceiveBetaUpdates(enabled: boolean): Promise<UpdateSettings> {
    return await fetchJson<UpdateSettings>('/settings/updates', {
      method: 'PUT',
      body: JSON.stringify({ receiveBetaUpdates: enabled }),
    });
  },

  async setMetadataLanguage(language: string): Promise<MetadataSettings> {
    return await fetchJson<MetadataSettings>('/settings/metadata', {
      method: 'PUT',
      body: JSON.stringify({ metadataLanguage: language }),
    });
  },

  async setTmdbEnabled(enabled: boolean): Promise<MetadataSettings> {
    return await fetchJson<MetadataSettings>('/settings/metadata', {
      method: 'PUT',
      body: JSON.stringify({ tmdbEnabled: enabled }),
    });
  },

  async updateMetadataSettings(tmdbApiKey: string): Promise<MetadataSettings> {
    const trimmed = tmdbApiKey.trim();
    try {
      const saved = await fetchJson<MetadataSettings>('/settings/metadata', {
        method: 'PUT',
        body: JSON.stringify({ tmdbApiKey: trimmed }),
      });
      clearBrowserCopies();
      return saved;
    } catch (err) {
      if (!isUnavailableError(err) || !(await isOfflinePreview())) throw err;
      try {
        if (trimmed) {
          // The preview only needs to know that a key was entered, never the key itself.
          window.localStorage.setItem(STORAGE_KEY_TMDB, PREVIEW_TMDB_MARKER);
        } else {
          window.localStorage.removeItem(STORAGE_KEY_TMDB);
        }
      } catch {
        // Ignore storage errors in private browsing.
      }
      return { tmdbConfigured: trimmed.length > 0 };
    }
  },

  /** Films being watched right now (admin only, `CAR-114`). */
  async listStreams(): Promise<ActiveStreams> {
    return fetchJson<ActiveStreams>('/streams');
  },

  async streamLogs(id: string): Promise<StreamLogs> {
    return fetchJson<StreamLogs>(`/streams/${encodeURIComponent(id)}/logs`);
  },

  async streamGraph(id: string): Promise<StreamGraph> {
    return fetchJson<StreamGraph>(`/streams/${encodeURIComponent(id)}/graph`);
  },

  /** Stops a stream for 10 minutes; the message shows in the Caramel web player. */
  async stopStream(id: string, message: string): Promise<void> {
    await fetchJson<void>(`/streams/${encodeURIComponent(id)}/stop`, {
      method: 'POST',
      body: JSON.stringify({ message: message.trim() || null }),
    });
  },

  async setStreamsPerAccount(streamsPerAccount: number): Promise<void> {
    await fetchJson<void>('/settings/streams', {
      method: 'PUT',
      body: JSON.stringify({ streamsPerAccount }),
    });
  },

  /**
   * The web player says where it is. Resolves to the admin's message when the stream
   * was stopped (`403 stream_stopped`), else `null`.
   */
  async sendHeartbeat(beat: StreamHeartbeat): Promise<string | null> {
    try {
      await fetchJson<void>('/streams/heartbeat', {
        method: 'POST',
        body: JSON.stringify(beat),
      });
      return null;
    } catch (err) {
      if (err instanceof ApiHttpError && err.status === 403) {
        return apiErrorMessage(err, "The server's owner stopped this stream.");
      }
      // Offline preview, older server or a network hiccup: nothing to say.
      return null;
    }
  },
};
