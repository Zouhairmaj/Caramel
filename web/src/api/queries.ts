import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { caramelApi } from './client';
import type { CreateLibraryPayload, MediaType, OnboardingPayload } from './types';

export const queryKeys = {
  status: ['system', 'status'] as const,
  mediaAll: ['media'] as const,
  mediaList: (type?: MediaType) => ['media', 'list', type ?? 'all'] as const,
  mediaItem: (id: string) => ['media', 'item', id] as const,
  collections: ['collections'] as const,
  libraries: ['libraries'] as const,
  metadataSettings: ['settings', 'metadata'] as const,
};

export function useServerStatus() {
  return useQuery({
    queryKey: queryKeys.status,
    queryFn: () => caramelApi.getServerStatus(),
    staleTime: 30_000,
  });
}

export function useMediaList(type?: MediaType) {
  return useQuery({
    queryKey: queryKeys.mediaList(type),
    queryFn: () => caramelApi.getMediaList(type),
    staleTime: 30_000,
  });
}

export function useMediaItem(id: string) {
  return useQuery({
    queryKey: queryKeys.mediaItem(id),
    queryFn: () => caramelApi.getMediaById(id),
    staleTime: 30_000,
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
      void queryClient.invalidateQueries({ queryKey: queryKeys.mediaAll });
      void queryClient.invalidateQueries({ queryKey: queryKeys.mediaItem(variables.mediaId) });
    },
  });
}

export function useMetadataSettings() {
  return useQuery({
    queryKey: queryKeys.metadataSettings,
    queryFn: () => caramelApi.getMetadataSettings(),
    staleTime: 30_000,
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
