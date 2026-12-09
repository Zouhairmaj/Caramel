import { describe, expect, it } from 'vitest';
import { isUserScopedQuery } from './queryClient';

describe('isUserScopedQuery', () => {
  it('keeps the session and the first-run poster wall, drops library data', () => {
    expect(isUserScopedQuery({ queryKey: ['auth', 'session'] })).toBe(false);
    expect(isUserScopedQuery({ queryKey: ['onboarding', 'posters'] })).toBe(false);
    expect(isUserScopedQuery({ queryKey: ['media', 'list', 'all'] })).toBe(true);
  });
});
