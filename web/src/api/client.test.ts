import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type * as ClientModule from './client';

// The client remembers whether a real server answered: load a fresh copy per test.
let caramelApi: typeof ClientModule.caramelApi;
let ApiHttpError: typeof ClientModule.ApiHttpError;

type Route = (init?: RequestInit) => Response;

function json(status: number, body: unknown): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'content-type': 'application/json' },
  });
}

const UNAUTHORIZED = { code: 'unauthorized', error: 'authentication required' };
const ME = {
  user: {
    id: '6f1c',
    username: 'owner',
    display_name: 'owner',
    role: 'admin',
    created_at: '2026-12-01T00:00:00Z',
    updated_at: '2026-12-01T00:00:00Z',
  },
};

function mockServer(routes: Record<string, Route>) {
  const fetchMock = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = String(input);
    const key = `${(init?.method ?? 'GET').toUpperCase()} ${url}`;
    const route = routes[key];
    if (!route) throw new Error(`unexpected request ${key}`);
    return route(init);
  });
  vi.stubGlobal('fetch', fetchMock);
  return fetchMock;
}

describe('caramelApi auth', () => {
  let onUnauthorized: ReturnType<typeof vi.fn<() => void>>;
  let unregister: () => void;

  beforeEach(async () => {
    vi.stubGlobal('window', globalThis);
    vi.resetModules();
    const client = await import('./client');
    caramelApi = client.caramelApi;
    ApiHttpError = client.ApiHttpError;
    onUnauthorized = vi.fn<() => void>();
    unregister = client.setUnauthorizedHandler(onUnauthorized);
  });

  afterEach(() => {
    unregister();
    vi.unstubAllGlobals();
  });

  it('reports a lost session when a write gets 401 and /auth/me confirms it', async () => {
    mockServer({
      'PUT /api/v1/settings/metadata': () => json(401, UNAUTHORIZED),
      'GET /api/v1/auth/me': () => json(401, UNAUTHORIZED),
    });

    await expect(caramelApi.updateMetadataSettings('tmdb-key')).rejects.toMatchObject({
      status: 401,
    });
    expect(onUnauthorized).toHaveBeenCalledTimes(1);
  });

  it('reports a lost session when a read gets 401 (the library needs a session)', async () => {
    mockServer({
      'GET /api/v1/users': () => json(401, UNAUTHORIZED),
      'GET /api/v1/auth/me': () => json(401, UNAUTHORIZED),
    });

    await expect(caramelApi.listUsers()).rejects.toMatchObject({ status: 401 });
    expect(onUnauthorized).toHaveBeenCalledTimes(1);
  });

  it("surfaces the server's own error sentence", async () => {
    const client = await import('./client');
    mockServer({
      'POST /api/v1/users': () => json(409, { code: 'conflict', error: 'this username is already taken' }),
    });

    const err = await caramelApi
      .createUser({ username: 'nora', displayName: 'Nora', password: 'password-1', role: 'member' })
      .catch((e: unknown) => e);
    expect(client.apiErrorMessage(err, 'fallback')).toBe('this username is already taken');
    expect(client.apiErrorMessage(new Error('x'), 'fallback')).toBe('fallback');
  });

  it('keeps the user in place when the session is still valid (e.g. wrong current password)', async () => {
    mockServer({
      'POST /api/v1/account/password': () =>
        json(401, { code: 'unauthorized', error: 'current password is incorrect' }),
      'GET /api/v1/auth/me': () => json(200, ME),
    });

    await expect(caramelApi.updatePassword('wrong', 'next-password')).rejects.toBeInstanceOf(
      ApiHttpError,
    );
    expect(onUnauthorized).not.toHaveBeenCalled();
  });

  it('does not treat a failed sign-in or an anonymous read as a lost session', async () => {
    const fetchMock = mockServer({
      'POST /api/v1/auth/login': () =>
        json(401, { code: 'unauthorized', error: 'invalid username or password' }),
      'GET /api/v1/auth/me': () => json(401, UNAUTHORIZED),
    });

    await expect(caramelApi.login('owner', 'nope')).rejects.toMatchObject({ status: 401 });
    expect(await caramelApi.getSessionUser()).toBeNull();
    expect(onUnauthorized).not.toHaveBeenCalled();
    expect(fetchMock).toHaveBeenCalledTimes(2);
  });

  it('returns the signed-in user from login and /auth/me', async () => {
    mockServer({
      'POST /api/v1/auth/login': (init) => {
        expect(JSON.parse(String(init?.body))).toEqual({ username: 'owner', password: 'pw' });
        return json(200, { token: 't', ...ME });
      },
      'GET /api/v1/auth/me': () => json(200, ME),
    });

    expect((await caramelApi.login('owner', 'pw')).username).toBe('owner');
    expect((await caramelApi.getSessionUser())?.username).toBe('owner');
  });

  it('shares one /auth/me check across concurrent 401 writes', async () => {
    const fetchMock = mockServer({
      'PUT /api/v1/settings/metadata': () => json(401, UNAUTHORIZED),
      'DELETE /api/v1/libraries/lib-1': () => json(401, UNAUTHORIZED),
      'GET /api/v1/auth/me': () => json(401, UNAUTHORIZED),
    });

    await Promise.allSettled([
      caramelApi.updateMetadataSettings('k'),
      caramelApi.removeLibrary('lib-1'),
    ]);
    const meCalls = fetchMock.mock.calls.filter(([url]) => String(url).endsWith('/auth/me'));
    expect(meCalls).toHaveLength(1);
    expect(onUnauthorized).toHaveBeenCalledTimes(1);
  });

  it('never fakes a session when the real server is up but sign-in is unreachable', async () => {
    mockServer({
      'POST /api/v1/auth/login': () => json(502, { error: 'bad gateway' }),
      'GET /api/v1/auth/me': () => json(502, { error: 'bad gateway' }),
      'GET /api/v1/system/status': () => json(200, { version: '0.1.0', onboardingCompleted: true }),
    });

    await expect(caramelApi.login('owner', 'anything')).rejects.toThrow();
    await expect(caramelApi.getSessionUser()).rejects.toThrow();
  });

  it('signs in to the offline preview when no Caramel API is mounted', async () => {
    mockServer({
      'POST /api/v1/auth/login': () => new Response('<html></html>', { status: 404 }),
      'GET /api/v1/system/status': () => new Response('<html></html>', { status: 404 }),
    });

    expect((await caramelApi.login('owner', 'pw')).id).toBe('preview');
  });

  it('reports a failed sign-out instead of pretending the cookie was cleared', async () => {
    mockServer({
      'POST /api/v1/auth/logout': () => json(503, { error: 'unavailable' }),
      'GET /api/v1/system/status': () => json(200, { version: '0.1.0', onboardingCompleted: true }),
    });

    await expect(caramelApi.logout()).rejects.toThrow();
  });

  it('reports a failed sign-out when the server is down from the first request', async () => {
    const down = () => {
      throw new TypeError('Failed to fetch');
    };
    mockServer({ 'POST /api/v1/auth/logout': down });
    await expect(caramelApi.logout()).rejects.toThrow();
  });

  it('keeps treating a server that answered once as real when it goes down', async () => {
    mockServer({
      'GET /api/v1/system/status': () => json(200, { version: '0.1.0', onboardingCompleted: true }),
    });
    await caramelApi.getServerStatus();

    const down = () => {
      throw new TypeError('Failed to fetch');
    };
    mockServer({ 'POST /api/v1/auth/logout': down, 'GET /api/v1/system/status': down });
    await expect(caramelApi.logout()).rejects.toThrow();
  });

  it('counts a successful sign-in as a real server, even if status was never loaded', async () => {
    mockServer({ 'POST /api/v1/auth/login': () => json(200, { token: 't', ...ME }) });
    await caramelApi.login('owner', 'pw');

    const down = () => {
      throw new TypeError('Failed to fetch');
    };
    mockServer({ 'POST /api/v1/auth/logout': down, 'GET /api/v1/system/status': down });
    await expect(caramelApi.logout()).rejects.toThrow();
  });

  it('counts a 204 from a real write as a real server', async () => {
    mockServer({
      'POST /api/v1/account/password': () => new Response(null, { status: 204 }),
    });
    await caramelApi.updatePassword('current', 'next-password');

    const down = () => {
      throw new TypeError('Failed to fetch');
    };
    mockServer({ 'POST /api/v1/auth/logout': down, 'GET /api/v1/system/status': down });
    await expect(caramelApi.logout()).rejects.toThrow();
  });
});

describe('caramelApi collections', () => {
  const down = () => {
    throw new TypeError('Failed to fetch');
  };

  beforeEach(async () => {
    vi.stubGlobal('window', globalThis);
    vi.resetModules();
    caramelApi = (await import('./client')).caramelApi;
  });

  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it('returns the collections served by the Caramel server', async () => {
    const served = [
      {
        id: 'c1',
        title: 'Dune Collection',
        subtitle: '2 titles',
        description: '',
        itemIds: ['m1', 'm2'],
        art: { base: '#000', mid: '#111', highlight: '#222', horizon: '#333', motif: 'horizon' },
        updatedAt: '2026-12-06T10:00:00Z',
      },
    ];
    mockServer({ 'GET /api/v1/collections': () => json(200, served) });
    expect(await caramelApi.getCollections()).toEqual(served);
  });

  it('shows sample collections only in the offline preview', async () => {
    mockServer({ 'GET /api/v1/collections': down, 'GET /api/v1/system/status': down });
    expect((await caramelApi.getCollections()).length).toBeGreaterThan(0);
  });

  it('never shows sample collections when a real server is momentarily down', async () => {
    mockServer({ 'GET /api/v1/auth/me': () => json(200, ME) });
    await caramelApi.getSessionUser();

    mockServer({
      'GET /api/v1/collections': () => new Response('Bad Gateway', { status: 502 }),
    });
    await expect(caramelApi.getCollections()).rejects.toThrow();
  });

  it('never shows sample media when a real server is momentarily down', async () => {
    mockServer({ 'GET /api/v1/auth/me': () => json(200, ME) });
    await caramelApi.getSessionUser();

    mockServer({
      'GET /api/v1/media?limit=2000&fields=card': () => new Response('Bad Gateway', { status: 502 }),
    });
    await expect(caramelApi.getMediaList()).rejects.toThrow();
  });

  it('requests up to 2000 catalog cards by default and includes type filter when set', async () => {
    mockServer({
      'GET /api/v1/media?limit=2000&fields=card': () => json(200, []),
      'GET /api/v1/media?limit=2000&fields=card&type=movie': () => json(200, []),
    });

    expect(await caramelApi.getMediaList()).toEqual([]);
    expect(await caramelApi.getMediaList('movie')).toEqual([]);
  });

  it('asks the server for the titles related to one, eight by default', async () => {
    mockServer({
      'GET /api/v1/media/m1/related?limit=8': () => json(200, [{ id: 'm2', title: 'Arrival' }]),
      'GET /api/v1/media/m1/related?limit=3': () => json(200, []),
    });

    expect(await caramelApi.getRelatedMedia('m1')).toEqual([{ id: 'm2', title: 'Arrival' }]);
    expect(await caramelApi.getRelatedMedia('m1', 3)).toEqual([]);
  });

  it("asks the server for a title's trailer, null when it has none or cannot be reached", async () => {
    const trailer = { youtubeKey: 'zSWdZVtXT7E', name: 'Official Trailer', language: 'en' };
    mockServer({
      'GET /api/v1/media/m1/trailer': () => json(200, trailer),
      'GET /api/v1/media/m2/trailer': () => json(200, null),
    });

    expect(await caramelApi.getMediaTrailer('m1')).toEqual(trailer);
    expect(await caramelApi.getMediaTrailer('m2')).toBeNull();
    // No server (offline preview): no trailer, no error on the page.
    expect(await caramelApi.getMediaTrailer('m3')).toBeNull();
  });

  it('queries FTS5 /api/v1/search with encoded query and limit=50', async () => {
    const fetchMock = mockServer({
      'GET /api/v1/search?q=dune+part&limit=50': () => json(200, [{ id: 'm1', title: 'Dune' }]),
    });

    expect(await caramelApi.searchMedia('   ')).toEqual([]);
    expect(fetchMock).not.toHaveBeenCalled();

    const hits = await caramelApi.searchMedia(' dune part ');
    expect(hits).toEqual([{ id: 'm1', title: 'Dune' }]);
    expect(fetchMock).toHaveBeenCalledTimes(1);
  });

  it('falls back to client-side mock search in offline preview only', async () => {
    mockServer({
      'GET /api/v1/search?q=dune&limit=50': down,
      'GET /api/v1/system/status': down,
    });

    const hits = await caramelApi.searchMedia('dune');
    expect(hits.length).toBeGreaterThan(0);
    expect(hits.some((item) => item.title.toLowerCase().includes('dune'))).toBe(true);
  });
});

describe('caramelApi.setWatched', () => {
  beforeEach(async () => {
    vi.stubGlobal('window', globalThis);
    vi.resetModules();
    caramelApi = (await import('./client')).caramelApi;
  });

  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it('resets progress to zero when marking as unwatched', async () => {
    const bodies: unknown[] = [];
    mockServer({
      'PUT /api/v1/media/m1/progress': (init) => {
        bodies.push(JSON.parse(String(init?.body)));
        return json(200, {});
      },
    });

    await caramelApi.setWatched('m1', false, 6780);
    expect(bodies).toEqual([{ progressSeconds: 0, completed: false }]);
  });

  it('stores the full duration when marking an episode as watched', async () => {
    const bodies: unknown[] = [];
    mockServer({
      'PUT /api/v1/media/s1/progress': (init) => {
        bodies.push(JSON.parse(String(init?.body)));
        return json(200, {});
      },
    });

    await caramelApi.setWatched('s1', true, 2700.6, 'e1');
    expect(bodies).toEqual([{ progressSeconds: 2700, completed: true, episodeId: 'e1' }]);
  });

  it('reports a failure instead of faking success when the real server is down', async () => {
    mockServer({
      'PUT /api/v1/media/m1/progress': () => json(503, { error: 'unavailable' }),
      'GET /api/v1/system/status': () => json(200, {}),
    });

    await expect(caramelApi.setWatched('m1', false, 6780)).rejects.toBeDefined();
  });

  it('reads and saves the tracks remembered for a series (CAR-111)', async () => {
    const bodies: unknown[] = [];
    mockServer({
      'GET /api/v1/media/e2/track-prefs': () =>
        json(200, { audioTrackId: 'a2', subtitleTrackId: 'off' }),
      'PUT /api/v1/media/e1/track-prefs': (init) => {
        bodies.push(JSON.parse(String(init?.body)));
        return new Response(null, { status: 204 });
      },
    });

    await expect(caramelApi.getTrackPrefs('e2')).resolves.toEqual({
      audioTrackId: 'a2',
      subtitleTrackId: 'off',
    });
    await caramelApi.saveTrackPrefs('e1', { audioTrackId: 'a1:night' });
    expect(bodies).toEqual([{ audioTrackId: 'a1:night' }]);
  });

  it('keeps the file defaults when the server has no remembered tracks', async () => {
    mockServer({
      'GET /api/v1/media/e3/track-prefs': () => json(404, { error: 'not found' }),
    });

    await expect(caramelApi.getTrackPrefs('e3')).resolves.toEqual({
      audioTrackId: null,
      subtitleTrackId: null,
    });
  });
});

describe('caramelApi browser copies', () => {
  const PROGRESS_KEY = 'caramel.preview.progress.v1';
  const TMDB_KEY = 'caramel.settings.tmdb_key.v1';
  const down = () => {
    throw new TypeError('Failed to fetch');
  };
  let store: Map<string, string>;

  beforeEach(async () => {
    store = new Map();
    vi.stubGlobal('window', globalThis);
    vi.stubGlobal('localStorage', {
      getItem: (key: string) => store.get(key) ?? null,
      setItem: (key: string, value: string) => void store.set(key, value),
      removeItem: (key: string) => void store.delete(key),
    });
    vi.resetModules();
    caramelApi = (await import('./client')).caramelApi;
  });

  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it('never stores watch progress or the TMDB key when a real server is momentarily down', async () => {
    mockServer({
      'GET /api/v1/system/status': () => json(200, { version: '0.1.0', onboardingCompleted: true }),
    });
    await caramelApi.getServerStatus();
    mockServer({
      'PUT /api/v1/media/m1/progress': down,
      'PUT /api/v1/settings/metadata': down,
      'GET /api/v1/system/status': down,
    });

    await expect(caramelApi.updatePlaybackProgress('m1', 120)).rejects.toThrow();
    await expect(caramelApi.updateMetadataSettings('my-real-tmdb-key')).rejects.toThrow();
    expect(store.size).toBe(0);
  });

  it('keeps only a marker, never the key, in the offline preview', async () => {
    mockServer({ 'PUT /api/v1/settings/metadata': down, 'GET /api/v1/system/status': down });

    expect(await caramelApi.updateMetadataSettings('my-real-tmdb-key')).toEqual({
      tmdbConfigured: true,
    });
    expect(store.get(TMDB_KEY)).toBeDefined();
    expect([...store.values()].join()).not.toContain('my-real-tmdb-key');
  });

  it('removes copies left by older versions at sign-out and when a key is saved', async () => {
    store.set(TMDB_KEY, 'old-real-key');
    store.set(PROGRESS_KEY, JSON.stringify({ m1: 120 }));
    mockServer({
      'PUT /api/v1/settings/metadata': () => json(200, { tmdbConfigured: true }),
    });
    await caramelApi.updateMetadataSettings('new-key');
    expect(store.size).toBe(0);

    store.set(TMDB_KEY, 'old-real-key');
    store.set(PROGRESS_KEY, JSON.stringify({ m1: 120 }));
    mockServer({ 'POST /api/v1/auth/logout': () => json(200, { ok: true }) });
    await caramelApi.logout();
    expect(store.size).toBe(0);
  });
});
