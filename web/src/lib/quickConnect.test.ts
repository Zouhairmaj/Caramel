import { describe, expect, it } from 'vitest';
import { askedAgo, codeFromSearch, formatCode, normalizeCode } from './quickConnect';

describe('quick connect codes', () => {
  it('keeps six digits only', () => {
    expect(normalizeCode(' 482 913 ')).toBe('482913');
    expect(normalizeCode('48-29-13-77')).toBe('482913');
    expect(normalizeCode('abc')).toBe('');
  });

  it('reads a full code from the page link', () => {
    expect(codeFromSearch('482913')).toBe('482913');
    expect(codeFromSearch(482913)).toBe('482913');
    expect(codeFromSearch('4829')).toBe('');
    expect(codeFromSearch(undefined)).toBe('');
    expect(codeFromSearch({ code: '482913' })).toBe('');
  });

  it('formats a code like the TV', () => {
    expect(formatCode('482913')).toBe('482 913');
    expect(formatCode('48')).toBe('48');
  });

  it('says how long ago the device asked', () => {
    const now = Date.parse('2026-12-11T01:30:00Z');
    expect(askedAgo('2026-12-11T01:29:40Z', now)).toBe('Asked just now');
    expect(askedAgo('2026-12-11T01:28:30Z', now)).toBe('Asked 1 minute ago');
    expect(askedAgo('2026-12-11T01:24:00Z', now)).toBe('Asked 6 minutes ago');
    expect(askedAgo('2026-12-11T01:31:00Z', now)).toBe('Asked just now');
    expect(askedAgo('not a date', now)).toBe('');
  });
});
