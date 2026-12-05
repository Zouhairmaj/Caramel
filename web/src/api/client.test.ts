import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ApiHttpError, caramelApi, setUnauthorizedHandler } from './client';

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
    username: 'zouhair',
    display_name: 'zouhair',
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

  beforeEach(() => {
    vi.stubGlobal('window', globalThis);
    onUnauthorized = vi.fn<() => void>();
    unregister = setUnauthorizedHandler(onUnauthorized);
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

    await expect(caramelApi.login('zouhair', 'nope')).rejects.toMatchObject({ status: 401 });
    expect(await caramelApi.getSessionUser()).toBeNull();
    expect(onUnauthorized).not.toHaveBeenCalled();
    expect(fetchMock).toHaveBeenCalledTimes(2);
  });

  it('returns the signed-in user from login and /auth/me', async () => {
    mockServer({
      'POST /api/v1/auth/login': (init) => {
        expect(JSON.parse(String(init?.body))).toEqual({ username: 'zouhair', password: 'pw' });
        return json(200, { token: 't', ...ME });
      },
      'GET /api/v1/auth/me': () => json(200, ME),
    });

    expect((await caramelApi.login('zouhair', 'pw')).username).toBe('zouhair');
    expect((await caramelApi.getSessionUser())?.username).toBe('zouhair');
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
});
