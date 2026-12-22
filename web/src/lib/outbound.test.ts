import { describe, expect, it } from 'vitest';
import { describeOutbound, outboundServices } from './outbound';

const noSubtitles = { openSubtitles: false, subDl: false };

describe('outboundServices', () => {
  it('is unknown when the settings could not be read (not an admin)', () => {
    expect(outboundServices({})).toBeNull();
  });

  it('is unknown while the update settings are not read (CAR-373)', () => {
    expect(
      outboundServices({ tmdbEnabled: false, tmdbKeySource: 'none', onlineSkipTimes: false }),
    ).toBeNull();
  });

  it('names every service the settings allow', () => {
    expect(
      outboundServices({
        tmdbEnabled: true,
        tmdbKeySource: 'builtIn',
        onlineSkipTimes: true,
        appUpdates: true,
        openSubtitles: false,
        subDl: false,
      }),
    ).toEqual(['TMDB', 'TheIntroDB', 'caramel.video', 'GitHub']);
  });

  it('leaves TMDB out when it is off or has no key', () => {
    expect(outboundServices({ tmdbEnabled: false, tmdbKeySource: 'builtIn', ...noSubtitles, appUpdates: false })).toEqual([]);
    expect(outboundServices({ tmdbEnabled: true, tmdbKeySource: 'none', ...noSubtitles, appUpdates: false })).toEqual([]);
    expect(outboundServices({ tmdbEnabled: true, tmdbKeySource: 'disabled', ...noSubtitles, appUpdates: false })).toEqual([]);
  });

  it('is an empty list when nothing is allowed', () => {
    expect(
      outboundServices({
        tmdbEnabled: false,
        tmdbKeySource: 'own',
        onlineSkipTimes: false,
        appUpdates: false,
        openSubtitles: false,
        subDl: false,
      }),
    ).toEqual([]);
  });
});

describe('describeOutbound', () => {
  it('names the subtitle services this server has a key for (CAR-169)', () => {
    const settings = { tmdbEnabled: false, tmdbKeySource: 'none', appUpdates: false };
    expect(outboundServices({ ...settings, openSubtitles: true, subDl: true })).toEqual([
      'OpenSubtitles',
      'SubDL',
    ]);
    expect(outboundServices({ ...settings, ...noSubtitles })).toEqual([]);
    expect(outboundServices(settings)).toBeNull();
    expect(describeOutbound(['OpenSubtitles'])).toBe(
      'Contacts only OpenSubtitles (subtitle search).',
    );
  });
  it('says nothing when unknown', () => {
    expect(describeOutbound(null)).toBeNull();
  });
  it('says when nothing is contacted', () => {
    expect(describeOutbound([])).toBe('Contacts no outside service.');
  });
  it('names each service with what it is for', () => {
    expect(describeOutbound(['TMDB', 'caramel.video', 'GitHub'])).toBe(
      'Contacts only TMDB (posters, details), caramel.video (update check), GitHub (app updates).',
    );
  });
});
