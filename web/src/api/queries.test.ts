import { describe, expect, it } from 'vitest';
import { ApiHttpError } from './client';
import { retryUnlessMissingRoute } from './queries';

describe('retryUnlessMissingRoute', () => {
  it('never retries a route the server does not have', () => {
    expect(retryUnlessMissingRoute(0, new ApiHttpError(404, 'Not Found'))).toBe(false);
  });

  it('retries a passing failure twice (CAR-373)', () => {
    const error = new ApiHttpError(500, 'Internal Server Error');
    expect(retryUnlessMissingRoute(0, error)).toBe(true);
    expect(retryUnlessMissingRoute(1, new Error('network'))).toBe(true);
    expect(retryUnlessMissingRoute(2, error)).toBe(false);
  });
});
