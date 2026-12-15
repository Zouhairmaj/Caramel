import { afterEach, describe, expect, it, vi } from 'vitest';
import { ApiHttpError } from './client';
import { retryUnlessMissingRoute } from './queries';

describe('retryUnlessMissingRoute', () => {
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it('never retries a route the server does not have', async () => {
    // Through the real client: an older server answers 404 for /settings/updates.
    vi.stubGlobal('window', globalThis);
    vi.stubGlobal(
      'fetch',
      vi.fn(async () => new Response('Not Found', { status: 404 })),
    );
    vi.resetModules();
    const { caramelApi } = await import('./client');
    const { retryUnlessMissingRoute: retry } = await import('./queries');
    const error = await caramelApi.getUpdateSettings().then(
      () => null,
      (err: unknown) => err,
    );
    expect(error).not.toBeNull();
    expect(retry(0, error)).toBe(false);
  });

  it('retries a passing failure twice (CAR-373)', () => {
    expect(retryUnlessMissingRoute(0, new ApiHttpError(404, 'Not Found'))).toBe(false);
    const error = new ApiHttpError(500, 'Internal Server Error');
    expect(retryUnlessMissingRoute(0, error)).toBe(true);
    expect(retryUnlessMissingRoute(1, new Error('network'))).toBe(true);
    expect(retryUnlessMissingRoute(2, error)).toBe(false);
  });
});
