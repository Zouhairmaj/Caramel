import { describe, expect, it } from 'vitest';
import { ApiHttpError } from '@/api/client';
import {
  accountView,
  defaultSubtitleLanguage,
  downloadFailure,
  downloadsLabel,
  languageName,
  languagesLabel,
  remainingLabel,
  toggleLanguage,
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

  it('says what an OpenSubtitles account gives, and when it stopped working', () => {
    const account = { available: true, username: null, refused: false, allowedDownloads: null };
    expect(accountView(account)).toEqual({
      state: 'none',
      help: 'Optional. A free account raises the limit from 5 to 10 downloads a day.',
    });
    expect(accountView({ ...account, username: 'moviefan', allowedDownloads: 10 })).toEqual({
      state: 'connected',
      help: 'moviefan · 10 downloads a day',
    });
    // Just after a restart, the service has not said yet.
    expect(accountView({ ...account, username: 'moviefan' }).help).toBe('moviefan');
    expect(accountView({ ...account, username: 'moviefan', refused: true })).toEqual({
      state: 'refused',
      help: 'Downloads continue without the account, 5 a day.',
      problem: 'OpenSubtitles no longer accepts the password of moviefan.',
    });
  });

  it('keeps one to five languages for the automatic downloads', () => {
    expect(toggleLanguage(['en'], 'fr')).toEqual(['en', 'fr']);
    expect(toggleLanguage(['en', 'fr'], 'en')).toEqual(['fr']);
    expect(toggleLanguage(['fr'], 'fr')).toEqual(['fr']);
    const five = ['en', 'fr', 'es', 'de', 'it'];
    expect(toggleLanguage(five, 'pt')).toEqual(five);
  });

  it('names the first languages, then counts the others', () => {
    expect(languagesLabel(['en', 'fr'])).toBe('English, French');
    expect(languagesLabel(['en', 'fr', 'es', 'de'])).toBe('English, French +2');
  });
});
