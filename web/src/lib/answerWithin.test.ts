import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { answerWithin } from './answerWithin';

describe('answerWithin', () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  it('gives the answer when it comes in time', async () => {
    const request = new Promise<string>((resolve) => setTimeout(() => resolve('fr'), 50));
    const result = answerWithin(request, 2000);
    await vi.advanceTimersByTimeAsync(50);
    await expect(result).resolves.toBe('fr');
  });

  it('gives up after the delay, and a late answer changes nothing', async () => {
    const request = new Promise<string>((resolve) => setTimeout(() => resolve('fr'), 5000));
    const seen = vi.fn();
    void answerWithin(request, 2000).then(seen);
    await vi.advanceTimersByTimeAsync(1999);
    expect(seen).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(1);
    expect(seen).toHaveBeenCalledExactlyOnceWith(undefined);
    await vi.advanceTimersByTimeAsync(5000);
    expect(seen).toHaveBeenCalledTimes(1);
  });

  it('gives undefined at once when the request fails', async () => {
    const result = answerWithin(Promise.reject(new Error('offline')), 2000);
    await expect(result).resolves.toBeUndefined();
    expect(vi.getTimerCount()).toBe(0);
  });
});
