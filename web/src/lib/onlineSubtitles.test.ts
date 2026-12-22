import { describe, expect, it } from 'vitest';
import { ApiHttpError } from '@/api/client';
import {
  defaultSubtitleLanguage,
  downloadFailure,
  downloadsLabel,
  languageName,
  remainingLabel,
} from './onlineSubtitles';

describe('online subtitles', () => {
  it('searches the browser language first, else English', () => {
    expect(defaultSubtitleLanguage(['fr-FR', 'en'])).toBe('fr');
    expect(defaultSubtitleLanguage(['pt-BR'])).toBe('pt');
    expect(defaultSubtitleLanguage(['zz-invalid-123', 'de'])).toBe('zz');
    expect(defaultSubtitleLanguage([])).toBe('en');
    expect(defaultSubtitleLanguage(['*'])).toBe('en');
  });

  it('names languages in English', () => {
    expect(languageName('fr')).toBe('French');
    expect(languageName('ko')).toBe('Korean');
  });

  it('tells a spent daily quota from other failures', () => {
    const limit = new ApiHttpError(
      429,
      'API 429: {"code":"download_limit","error":"OpenSubtitles answered HTTP 406"}',
    );
    expect(downloadFailure(limit, 'opensubtitles')).toEqual({
      kind: 'limit',
      provider: 'opensubtitles',
    });
    const other = new ApiHttpError(424, 'API 424: {"code":"provider_failed","error":"SubDL is down"}');
    expect(downloadFailure(other, 'subdl')).toEqual({ kind: 'other', message: 'SubDL is down' });
    expect(downloadFailure(new Error('x'), 'subdl').kind).toBe('other');
    // A proxy's own 429 page is not the service's quota.
    expect(downloadFailure(new ApiHttpError(429, 'API 429: null'), 'subdl').kind).toBe('other');
  });

  it('counts downloads with a separator and the right plural', () => {
    expect(downloadsLabel(12480)).toBe('12,480 downloads');
    expect(downloadsLabel(1)).toBe('1 download');
    expect(downloadsLabel(null)).toBeUndefined();
    expect(remainingLabel(4)).toBe('4 downloads left today');
    expect(remainingLabel(1)).toBe('1 download left today');
    expect(remainingLabel(null)).toBeUndefined();
  });
});
