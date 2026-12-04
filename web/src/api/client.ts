import {
  MOCK_COLLECTIONS,
  MOCK_LIBRARIES,
  MOCK_MEDIA,
  MOCK_SERVER_STATUS,
} from './mockData';
import type {
  Collection,
  CreateLibraryPayload,
  LibraryFolder,
  MediaItem,
  MediaType,
  OnboardingPayload,
  ServerStatus,
} from './types';

const API_BASE = '/api/v1';
const STORAGE_KEY_LIBRARIES = 'caramel.preview.libraries.v1';
const STORAGE_KEY_STATUS = 'caramel.preview.status.v1';
const STORAGE_KEY_PROGRESS = 'caramel.preview.progress.v1';

async function fetchJson<T>(path: string, init?: RequestInit): Promise<T> {
  const controller = new AbortController();
  const timeout = window.setTimeout(() => controller.abort(), 1800);

  try {
    const response = await fetch(`${API_BASE}${path}`, {
      ...init,
      headers: {
        'Content-Type': 'application/json',
        ...(init?.headers ?? {}),
      },
      signal: controller.signal,
    });

    if (!response.ok) {
      throw new Error(`API ${response.status}: ${response.statusText}`);
    }

    const contentType = response.headers.get('content-type') ?? '';
    if (!contentType.includes('application/json')) {
      throw new Error('Non-JSON response from API');
    }

    return (await response.json()) as T;
  } finally {
    window.clearTimeout(timeout);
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

function getPreviewProgressMap(): Record<string, number> {
  return readStored<Record<string, number>>(STORAGE_KEY_PROGRESS, {});
}

function applyPreviewProgress(items: MediaItem[]): MediaItem[] {
  const progressMap = getPreviewProgressMap();
  return items.map((item) => {
    const saved = progressMap[item.id];
    if (typeof saved === 'number') {
      return { ...item, progressSeconds: saved };
    }
    return item;
  });
}

export const caramelApi = {
  async getServerStatus(): Promise<ServerStatus> {
    try {
      const data = await fetchJson<ServerStatus>('/system/status');
      return { ...data, apiConnected: true };
    } catch {
      return readStored<ServerStatus>(STORAGE_KEY_STATUS, MOCK_SERVER_STATUS);
    }
  },

  async getMediaList(type?: MediaType): Promise<MediaItem[]> {
    try {
      const query = type ? `?type=${encodeURIComponent(type)}` : '';
      return await fetchJson<MediaItem[]>(`/media${query}`);
    } catch {
      const items = applyPreviewProgress(MOCK_MEDIA);
      return type ? items.filter((item) => item.type === type) : items;
    }
  },

  async getMediaById(id: string): Promise<MediaItem | null> {
    try {
      return await fetchJson<MediaItem>(`/media/${encodeURIComponent(id)}`);
    } catch {
      const items = applyPreviewProgress(MOCK_MEDIA);
      return items.find((item) => item.id === id) ?? null;
    }
  },

  async getCollections(): Promise<Collection[]> {
    try {
      return await fetchJson<Collection[]>('/collections');
    } catch {
      return MOCK_COLLECTIONS;
    }
  },

  async getLibraries(): Promise<LibraryFolder[]> {
    try {
      return await fetchJson<LibraryFolder[]>('/libraries');
    } catch {
      return readStored<LibraryFolder[]>(STORAGE_KEY_LIBRARIES, MOCK_LIBRARIES);
    }
  },

  async addLibrary(payload: CreateLibraryPayload): Promise<LibraryFolder> {
    try {
      return await fetchJson<LibraryFolder>('/libraries', {
        method: 'POST',
        body: JSON.stringify(payload),
      });
    } catch {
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
      return await fetchJson<LibraryFolder>(`/libraries/${encodeURIComponent(id)}/scan`, {
        method: 'POST',
      });
    } catch {
      await new Promise((resolve) => window.setTimeout(resolve, 750));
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
    } catch {
      const libraries = readStored<LibraryFolder[]>(STORAGE_KEY_LIBRARIES, MOCK_LIBRARIES);
      writeStored(
        STORAGE_KEY_LIBRARIES,
        libraries.filter((lib) => lib.id !== id),
      );
    }
  },

  async completeOnboarding(payload: OnboardingPayload): Promise<ServerStatus> {
    try {
      return await fetchJson<ServerStatus>('/onboarding/complete', {
        method: 'POST',
        body: JSON.stringify(payload),
      });
    } catch {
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
          name: payload.libraryName.trim() || (payload.libraryType === 'movie' ? 'Movies' : 'TV Shows'),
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

  async updatePlaybackProgress(mediaId: string, progressSeconds: number): Promise<void> {
    try {
      await fetchJson<void>(`/media/${encodeURIComponent(mediaId)}/progress`, {
        method: 'PUT',
        body: JSON.stringify({ progressSeconds }),
      });
    } catch {
      const progressMap = getPreviewProgressMap();
      progressMap[mediaId] = Math.max(0, Math.floor(progressSeconds));
      writeStored(STORAGE_KEY_PROGRESS, progressMap);
    }
  },
};
