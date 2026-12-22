import {
  type QueryClient,
  keepPreviousData,
  queryOptions,
  useMutation,
  useQuery,
  useQueryClient,
} from '@tanstack/react-query';
import { ApiHttpError, ApiUnavailableError, caramelApi } from './client';
import { isUserScopedQuery } from './queryClient';
import type {
  CreateLibraryPayload,
  CreateUserPayload,
  MediaItem,
  MediaType,
  OnboardingPayload,
  PlaybackPreferences,
  SessionUser,
} from './types';

export const queryKeys = {
  session: ['auth', 'session'] as const,
  status: ['system', 'status'] as const,
  mediaAll: ['media'] as const,
  mediaList: (type?: MediaType) => ['media', 'list', type ?? 'all'] as const,
  mediaSearch: (query: string) => ['media', 'search', query] as const,
  mediaItem: (id: string) => ['media', 'item', id] as const,
  mediaRelated: (id: string) => ['media', 'related', id] as const,
  mediaSegments: (id: string) => ['media', 'segments', id] as const,
  mediaTrailer: (id: string) => ['media', 'trailer', id] as const,
  onlineSubtitles: (id: string, languages: string[]) =>
    ['media', 'online-subtitles', id, ...languages] as const,
  collections: ['collections'] as const,
  homeFeatured: ['media', 'home-featured'] as const,
  homeDiscover: ['media', 'home-discover'] as const,
  libraries: ['libraries'] as const,
  metadataSettings: ['settings', 'metadata'] as const,
  updateSettings: ['settings', 'updates'] as const,
  hardware: ['settings', 'hardware'] as const,
  listCache: ['settings', 'list-cache'] as const,
  openSubtitlesAccount: ['settings', 'opensubtitles-account'] as const,
  missingSubtitles: ['settings', 'auto-subtitles'] as const,
  network: ['settings', 'network'] as const,
  users: ['users'] as const,
  streams: ['streams'] as const,
  streamLogs: (id: string) => ['streams', 'logs', id] as const,
  streamGraph: (id: string) => ['streams', 'graph', id] as const,
};

export const statusQueryOptions = queryOptions({
  queryKey: queryKeys.status,
  queryFn: () => caramelApi.getServerStatus(),
  staleTime: 30_000,
});

export const sessionQueryOptions = queryOptions({
  queryKey: queryKeys.session,
  queryFn: () => caramelApi.getSessionUser(),
  staleTime: 60_000,
});

export function useServerStatus() {
  return useQuery(statusQueryOptions);
}

export function useSession() {
  return useQuery(sessionQueryOptions);
}

export function useLogin() {
  const queryClient = useQueryClient();
  return useMutation({
    // The NAS is on the LAN: a browser that reports offline must not pause sign-in.
    networkMode: 'always',
    mutationFn: ({ username, password }: { username: string; password: string }) =>
      caramelApi.login(username, password),
    onSuccess: (user) => {
      // Drop data cached for a previous account (progress, settings) before the new
      // user's views mount, so it never flashes; it refetches for this user.
      queryClient.removeQueries({ predicate: isUserScopedQuery });
      queryClient.setQueryData(queryKeys.session, user);
    },
  });
}

export function useLogout() {
  const queryClient = useQueryClient();
  return useMutation({
    networkMode: 'always',
    mutationFn: () => caramelApi.logout(),
    // Only once the server cleared the cookie: otherwise the next visitor would still be signed in.
    onSuccess: async () => {
      // A /auth/me started before sign-out must not restore the previous user.
      await queryClient.cancelQueries({ queryKey: queryKeys.session });
      queryClient.setQueryData(queryKeys.session, null);
      // Drop the previous user's progress and settings so they never flash for the next one.
      queryClient.removeQueries({ predicate: isUserScopedQuery });
    },
  });
}

export function useMediaList(type?: MediaType, enabled = true) {
  return useQuery({
    queryKey: queryKeys.mediaList(type),
    queryFn: () => caramelApi.getMediaList(type),
    staleTime: 30_000,
    enabled,
  });
}

export function useSearchMedia(query: string) {
  const trimmed = query.trim();
  return useQuery({
    queryKey: queryKeys.mediaSearch(trimmed),
    queryFn: () => caramelApi.searchMedia(trimmed, 50),
    enabled: trimmed.length > 0,
    staleTime: 30_000,
    placeholderData: keepPreviousData,
  });
}

export function useHomeFeatured() {
  return useQuery({
    queryKey: queryKeys.homeFeatured,
    queryFn: () => caramelApi.getHomeFeatured(),
    staleTime: 30_000,
  });
}

export function useHomeDiscover() {
  return useQuery({
    queryKey: queryKeys.homeDiscover,
    queryFn: () => caramelApi.getHomeDiscover(),
    staleTime: 30_000,
  });
}

export function useMediaItem(id: string, enabled: boolean = true) {
  return useQuery({
    queryKey: queryKeys.mediaItem(id),
    queryFn: () => caramelApi.getMediaById(id),
    staleTime: 30_000,
    enabled,
  });
}

export function useRelatedMedia(id: string, enabled: boolean = true) {
  return useQuery({
    queryKey: queryKeys.mediaRelated(id),
    queryFn: () => caramelApi.getRelatedMedia(id),
    staleTime: 60_000,
    enabled,
  });
}

export function useCollections() {
  return useQuery({
    queryKey: queryKeys.collections,
    queryFn: () => caramelApi.getCollections(),
    staleTime: 60_000,
  });
}

export function useLibraries() {
  return useQuery({
    queryKey: queryKeys.libraries,
    queryFn: () => caramelApi.getLibraries(),
    staleTime: 15_000,
  });
}

export function useAddLibrary() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (payload: CreateLibraryPayload) => caramelApi.addLibrary(payload),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.libraries });
    },
  });
}

export function useScanLibrary() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (id: string) => caramelApi.scanLibrary(id),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.libraries });
    },
  });
}

export function useRemoveLibrary() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (id: string) => caramelApi.removeLibrary(id),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.libraries });
    },
  });
}

export function useCompleteOnboarding() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (payload: OnboardingPayload) => caramelApi.completeOnboarding(payload),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.status });
      void queryClient.invalidateQueries({ queryKey: queryKeys.libraries });
    },
  });
}

export function useUpdateProgress() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: ({
      mediaId,
      progressSeconds,
      episodeId,
    }: {
      mediaId: string;
      progressSeconds: number;
      episodeId?: string;
    }) => caramelApi.updatePlaybackProgress(mediaId, progressSeconds, episodeId),
    onSuccess: (_data, variables) => {
      // Update cached progress in place and mark media queries stale without refetching
      // active queries (like PlayerPage's mediaItem) mid-playback.
      queryClient.setQueryData<MediaItem | null>(
        queryKeys.mediaItem(variables.mediaId),
        (prev) => {
          if (!prev) return prev;
          const rounded = Math.max(0, Math.floor(variables.progressSeconds));
          if (variables.episodeId && prev.episodes) {
            return {
              ...prev,
              progressSeconds: rounded,
              episodes: prev.episodes.map((ep) =>
                ep.id === variables.episodeId ? { ...ep, progressSeconds: rounded } : ep,
              ),
            };
          }
          return { ...prev, progressSeconds: rounded };
        },
      );
      void queryClient.invalidateQueries({
        queryKey: queryKeys.mediaAll,
        refetchType: 'none',
      });
    },
  });
}

/** One title or episode to mark as watched or unwatched. */
export interface WatchedTarget {
  episodeId?: string;
  durationSeconds: number;
}

export function useSetWatched() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async ({
      mediaId,
      watched,
      targets,
    }: {
      mediaId: string;
      watched: boolean;
      targets: WatchedTarget[];
    }) => {
      for (const target of targets) {
        await caramelApi.setWatched(mediaId, watched, target.durationSeconds, target.episodeId);
      }
    },
    // Also on failure: some targets may already be saved.
    onSettled: (_data, _error, variables) => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.mediaAll });
      void queryClient.invalidateQueries({ queryKey: queryKeys.mediaItem(variables.mediaId) });
    },
  });
}

export function useMetadataSettings(enabled = true) {
  return useQuery({
    queryKey: queryKeys.metadataSettings,
    queryFn: () => caramelApi.getMetadataSettings(),
    staleTime: 30_000,
    enabled,
  });
}

export function useUpdateMetadataSettings() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (tmdbApiKey: string) => caramelApi.updateMetadataSettings(tmdbApiKey),
    onSuccess: (data) => {
      queryClient.setQueryData(queryKeys.metadataSettings, data);
    },
  });
}

/** Trailer of a film or a series; `null` hides the trailer button. */
export function useMediaTrailer(id: string | undefined, enabled = true) {
  return useQuery({
    queryKey: queryKeys.mediaTrailer(id ?? ''),
    queryFn: () => caramelApi.getMediaTrailer(id ?? ''),
    enabled: enabled && Boolean(id),
    staleTime: 60 * 60_000,
    retry: false,
  });
}

/** "Skip Intro" / "Skip Credits" times of a movie or episode (computed once, then cached). */
export function useMediaSegments(id: string | undefined, enabled = true) {
  return useQuery({
    queryKey: queryKeys.mediaSegments(id ?? ''),
    queryFn: () => caramelApi.getMediaSegments(id ?? ''),
    enabled: enabled && Boolean(id),
    staleTime: 10 * 60_000,
  });
}

/** « Receive Beta Updates » of the desktop app; `available` is false on a NAS. */
export function useUpdateSettings(enabled = true) {
  return useQuery({
    queryKey: queryKeys.updateSettings,
    queryFn: () => caramelApi.getUpdateSettings(),
    staleTime: 30_000,
    enabled,
    // An older server has no such route (404): nothing to show, nothing to retry. Any other
    // failure is retried twice, so a passing error does not leave Settings › About without
    // its list of outside services (CAR-373).
    retry: retryUnlessMissingRoute,
  });
}

/** Retries a failed read twice, except when the server has no such route. */
export function retryUnlessMissingRoute(failures: number, error: unknown): boolean {
  // The client reports a missing route (404) as the API being unavailable.
  if (error instanceof ApiUnavailableError && error.status === 404) return false;
  if (error instanceof ApiHttpError && error.status === 404) return false;
  return failures < 2;
}

/** The home network addresses of the server (CAR-360), for admins. */
export function useNetworkAddresses(enabled = true) {
  return useQuery({
    queryKey: queryKeys.network,
    queryFn: () => caramelApi.getNetworkAddresses(),
    staleTime: 30_000,
    enabled,
    // An older server has no such route: the card is left out.
    retry: false,
  });
}

export function useHardware(enabled = true) {
  return useQuery({
    queryKey: queryKeys.hardware,
    queryFn: () => caramelApi.getHardware(),
    staleTime: 30_000,
    enabled,
    // An older server has no such route: the card is left out.
    retry: false,
  });
}

export function useSetVideoChipEnabled() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (enabled: boolean) => caramelApi.setVideoChipEnabled(enabled),
    onSuccess: (data) => {
      queryClient.setQueryData(queryKeys.hardware, data);
    },
  });
}

/** Memory of the TV app lists, read again every 10 s while Settings is open (CAR-352). */
export function useListCache(enabled = true) {
  return useQuery({
    queryKey: queryKeys.listCache,
    queryFn: () => caramelApi.getListCache(),
    refetchInterval: 10_000,
    enabled,
    // An older server has no such route: the card is left out.
    retry: false,
  });
}

export function useSetListCacheLimit() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (limitMb: number | null) => caramelApi.setListCacheLimit(limitMb),
    onSuccess: (data) => {
      queryClient.setQueryData(queryKeys.listCache, data);
    },
  });
}

export function useClearListCache() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: () => caramelApi.clearListCache(),
    onSuccess: (data) => {
      queryClient.setQueryData(queryKeys.listCache, data);
    },
  });
}

/** The owner's OpenSubtitles account (CAR-169), admins only. */
export function useOpenSubtitlesAccount(enabled = true) {
  return useQuery({
    queryKey: queryKeys.openSubtitlesAccount,
    queryFn: () => caramelApi.getOpenSubtitlesAccount(),
    enabled,
  });
}

/** Connects the account, or removes it with `null`. */
export function useSaveOpenSubtitlesAccount() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (account: { username: string; password: string } | null) =>
      account
        ? caramelApi.connectOpenSubtitles(account.username, account.password)
        : caramelApi.removeOpenSubtitlesAccount(),
    onSuccess: (data) => {
      queryClient.setQueryData(queryKeys.openSubtitlesAccount, data);
    },
  });
}

/** Subtitles added on their own to new titles (CAR-169), admins only. */
export function useMissingSubtitles(enabled = true) {
  return useQuery({
    queryKey: queryKeys.missingSubtitles,
    queryFn: () => caramelApi.getMissingSubtitles(),
    enabled,
  });
}

export function useSetMissingSubtitles() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: ({ enabled, languages }: { enabled: boolean; languages: string[] }) =>
      caramelApi.setMissingSubtitles(enabled, languages),
    onSuccess: (data) => {
      queryClient.setQueryData(queryKeys.missingSubtitles, data);
    },
  });
}

export function useSetReceiveBetaUpdates() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (enabled: boolean) => caramelApi.setReceiveBetaUpdates(enabled),
    onSuccess: (data) => {
      queryClient.setQueryData(queryKeys.updateSettings, data);
    },
  });
}

export function useSetTmdbEnabled() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (enabled: boolean) => caramelApi.setTmdbEnabled(enabled),
    onSuccess: (data) => {
      queryClient.setQueryData(queryKeys.metadataSettings, data);
    },
  });
}

export function useSetMetadataLanguage() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (language: string) => caramelApi.setMetadataLanguage(language),
    onSuccess: (data) => {
      queryClient.setQueryData(queryKeys.metadataSettings, data);
    },
  });
}

export function useSetOnlineSkipTimes() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (enabled: boolean) => caramelApi.setOnlineSkipTimes(enabled),
    onSuccess: (data) => {
      queryClient.setQueryData(queryKeys.metadataSettings, data);
      void queryClient.invalidateQueries({ queryKey: ['media', 'segments'] });
    },
  });
}

/** The account's playback switches (CAR-313); on when the server does not say (older server). */
export function playbackPreferences(user: SessionUser | null | undefined): PlaybackPreferences {
  return {
    preferDirectPlay: user?.prefer_direct_play ?? true,
    preferOriginalAudio: user?.prefer_original_audio ?? true,
    autoSubtitles: user?.auto_subtitles ?? true,
  };
}

const PREFERENCE_FIELDS = {
  preferDirectPlay: 'prefer_direct_play',
  preferOriginalAudio: 'prefer_original_audio',
  autoSubtitles: 'auto_subtitles',
} as const satisfies Record<keyof PlaybackPreferences, keyof SessionUser>;

/** Saves of the Settings playback switches, counted to know when the last one ends. */
const PLAYBACK_PREFERENCES_MUTATION_KEY = ['auth', 'session', 'preferences'] as const;

/**
 * Saves one playback switch; the switch moves at once. When the last save ends, the session is
 * read again from the server, which keeps every switch it saved (CAR-353): a failed save then
 * shows its switch back as it was without undoing another one saved meanwhile. A save that ends
 * after another account signed in leaves that account's session alone.
 */
export function playbackPreferencesMutationOptions(
  queryClient: QueryClient,
  save: (prefs: Partial<PlaybackPreferences>) => Promise<SessionUser> = (prefs) =>
    caramelApi.updatePlaybackPreferences(prefs),
) {
  const sessionUser = () => queryClient.getQueryData<SessionUser | null>(queryKeys.session);
  return {
    mutationKey: PLAYBACK_PREFERENCES_MUTATION_KEY,
    networkMode: 'always' as const,
    mutationFn: save,
    onMutate: async (prefs: Partial<PlaybackPreferences>) => {
      await queryClient.cancelQueries({ queryKey: queryKeys.session });
      const before = sessionUser();
      if (before) {
        const next = { ...before };
        for (const key of Object.keys(prefs) as (keyof PlaybackPreferences)[]) {
          next[PREFERENCE_FIELDS[key]] = prefs[key];
        }
        queryClient.setQueryData(queryKeys.session, next);
      }
      return { userId: before?.id };
    },
    onSettled: async (
      _user: SessionUser | undefined,
      _error: unknown,
      _prefs: Partial<PlaybackPreferences>,
      context: { userId?: string } | undefined,
    ) => {
      if (sessionUser()?.id !== context?.userId) return;
      // This save is still counted: another one is pending when the count is above 1.
      if (queryClient.isMutating({ mutationKey: PLAYBACK_PREFERENCES_MUTATION_KEY }) > 1) return;
      await queryClient.invalidateQueries({ queryKey: queryKeys.session });
    },
  };
}

/** Saves one playback switch (see [`playbackPreferencesMutationOptions`]). */
export function useUpdatePlaybackPreferences() {
  const queryClient = useQueryClient();
  return useMutation(playbackPreferencesMutationOptions(queryClient));
}

export function useUsers(enabled: boolean) {
  return useQuery({
    // The server is often on the LAN: don't wait for the browser to report "online".
    networkMode: 'always',
    queryKey: queryKeys.users,
    queryFn: () => caramelApi.listUsers(),
    enabled,
  });
}

export function useCreateUser() {
  const queryClient = useQueryClient();
  return useMutation({
    networkMode: 'always',
    mutationFn: (payload: CreateUserPayload) => caramelApi.createUser(payload),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.users });
    },
  });
}

export function useDeleteUser() {
  const queryClient = useQueryClient();
  return useMutation({
    networkMode: 'always',
    mutationFn: (id: string) => caramelApi.deleteUser(id),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.users });
    },
  });
}

export function useResetUserPassword() {
  return useMutation({
    networkMode: 'always',
    mutationFn: ({ id, password }: { id: string; password: string }) =>
      caramelApi.resetUserPassword(id, password),
  });
}

export function useFindQuickConnectDevice() {
  return useMutation({
    networkMode: 'always',
    mutationFn: (code: string) => caramelApi.findQuickConnectDevice(code),
  });
}

export function useApproveQuickConnect() {
  return useMutation({
    networkMode: 'always',
    mutationFn: ({ code, userId }: { code: string; userId?: string }) =>
      caramelApi.approveQuickConnect(code, userId),
  });
}

export function useUpdatePassword() {
  return useMutation({
    networkMode: 'always',
    mutationFn: ({ current, next }: { current: string; next: string }) =>
      caramelApi.updatePassword(current, next),
  });
}

/** Settings › Active Streams: refreshed every 2 s while shown, every 15 s for the tab's count. */
export function useActiveStreams(enabled: boolean, live: boolean) {
  return useQuery({
    networkMode: 'always',
    queryKey: queryKeys.streams,
    queryFn: () => caramelApi.listStreams(),
    enabled,
    refetchInterval: live ? 2000 : 15_000,
    placeholderData: keepPreviousData,
  });
}

export function useStreamLogs(id: string | null) {
  return useQuery({
    networkMode: 'always',
    queryKey: queryKeys.streamLogs(id ?? ''),
    queryFn: () => caramelApi.streamLogs(id ?? ''),
    enabled: id !== null,
    refetchInterval: 2000,
    placeholderData: keepPreviousData,
  });
}

export function useStreamGraph(id: string | null) {
  return useQuery({
    networkMode: 'always',
    queryKey: queryKeys.streamGraph(id ?? ''),
    queryFn: () => caramelApi.streamGraph(id ?? ''),
    enabled: id !== null,
    refetchInterval: 5000,
    placeholderData: keepPreviousData,
  });
}

export function useStopStream() {
  const queryClient = useQueryClient();
  return useMutation({
    networkMode: 'always',
    mutationFn: ({ id, message }: { id: string; message: string }) =>
      caramelApi.stopStream(id, message),
    onSettled: () => queryClient.invalidateQueries({ queryKey: queryKeys.streams }),
  });
}

export function useSetStreamsPerAccount() {
  const queryClient = useQueryClient();
  return useMutation({
    networkMode: 'always',
    mutationFn: (count: number) => caramelApi.setStreamsPerAccount(count),
    onSettled: () => queryClient.invalidateQueries({ queryKey: queryKeys.streams }),
  });
}
