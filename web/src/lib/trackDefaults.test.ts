import { describe, expect, it } from 'vitest';
import type { AudioTrack, SubtitleTrack } from '@/api/types';
import {
  baseLanguage,
  defaultAudioTrackId,
  defaultSubtitleTrackId,
  tracksAfterRemembered,
  viewerLanguage,
} from './trackDefaults';

const audio = (id: string, languageCode: string, extra: Partial<AudioTrack> = {}): AudioTrack => ({
  id,
  language: languageCode.toUpperCase(),
  languageCode,
  codec: 'EAC3' as AudioTrack['codec'],
  channels: '5.1',
  title: id,
  directPlay: true,
  ...extra,
});
const sub = (id: string, languageCode: string, extra: Partial<SubtitleTrack> = {}): SubtitleTrack => ({
  id,
  language: languageCode.toUpperCase(),
  languageCode,
  format: 'SRT',
  title: id,
  ...extra,
});

describe('languages', () => {
  it('compares ISO 639-1, 639-2/B and 639-2/T codes', () => {
    expect(baseLanguage('fre')).toBe('fr');
    expect(baseLanguage('fra')).toBe('fr');
    expect(baseLanguage('fr-CA')).toBe('fr');
    expect(baseLanguage('ger')).toBe('de');
    expect(baseLanguage('und')).toBeUndefined();
    expect(baseLanguage('')).toBeUndefined();
    expect(baseLanguage('not a code')).toBeUndefined();
  });

  it('reads the viewer language from the browser', () => {
    expect(viewerLanguage(['fr-FR', 'en'])).toBe('fr');
    expect(viewerLanguage([])).toBeUndefined();
  });
});

describe('default audio track (CAR-313)', () => {
  const french = audio('fr', 'fre', { isDefault: true });
  const english = audio('en', 'eng');
  const night = audio('en:night', 'eng', { nightMode: true });
  const tracks = [french, english, night];

  it('starts in the original language when it is on', () => {
    expect(defaultAudioTrackId(tracks, { preferOriginalAudio: true, originalLanguage: 'en', viewer: 'fr' })).toBe('en');
  });

  it('starts in the viewer language when it is off', () => {
    expect(defaultAudioTrackId(tracks, { preferOriginalAudio: false, originalLanguage: 'en', viewer: 'fr' })).toBe('fr');
  });

  it('leaves the choice to the file when nothing matches', () => {
    // Original language unknown (not fetched from TMDB yet), or no track in it.
    expect(defaultAudioTrackId(tracks, { preferOriginalAudio: true, viewer: 'fr' })).toBeUndefined();
    expect(defaultAudioTrackId(tracks, { preferOriginalAudio: true, originalLanguage: 'ja', viewer: 'fr' })).toBeUndefined();
    expect(defaultAudioTrackId(tracks, { preferOriginalAudio: false, viewer: 'it' })).toBeUndefined();
  });

  it('prefers the default track, and never a Night Mode entry or a commentary', () => {
    const commentary = audio('c', 'eng', { title: "Director's commentary" });
    const main = audio('m', 'eng');
    expect(defaultAudioTrackId([commentary, night, main], { preferOriginalAudio: true, originalLanguage: 'en', viewer: 'fr' })).toBe('m');
    const flagged = audio('d', 'eng', { isDefault: true });
    expect(defaultAudioTrackId([main, flagged], { preferOriginalAudio: true, originalLanguage: 'en', viewer: 'fr' })).toBe('d');
  });
});

describe('default subtitle track (CAR-313)', () => {
  const frenchFull = sub('fr', 'fre');
  const frenchForced = sub('fr-forced', 'fre', { isForced: true });
  const englishFull = sub('en', 'eng', { isDefault: true });
  const englishForced = sub('en-forced', 'eng', { isForced: true });
  const tracks = [englishFull, englishForced, frenchForced, frenchFull];

  it('turns on subtitles in the viewer language when the sound is in another one', () => {
    expect(defaultSubtitleTrackId(tracks, { autoSubtitles: true, audioLanguage: 'eng', viewer: 'fr' })).toBe('fr');
  });

  it('shows only forced subtitles when the sound is in the viewer language', () => {
    expect(defaultSubtitleTrackId(tracks, { autoSubtitles: true, audioLanguage: 'fre', viewer: 'fr' })).toBe('fr-forced');
    expect(defaultSubtitleTrackId([frenchFull], { autoSubtitles: true, audioLanguage: 'fre', viewer: 'fr' })).toBe('off');
  });

  it('shows nothing but forced subtitles of the sound language when it is off', () => {
    expect(defaultSubtitleTrackId(tracks, { autoSubtitles: false, audioLanguage: 'eng', viewer: 'fr' })).toBe('en-forced');
    expect(defaultSubtitleTrackId([englishFull, frenchFull], { autoSubtitles: false, audioLanguage: 'eng', viewer: 'fr' })).toBe('off');
  });

  it('falls back to the track the file marks as default, else none', () => {
    // No track in the viewer language: the file's default one, as before.
    expect(defaultSubtitleTrackId([englishFull], { autoSubtitles: true, audioLanguage: 'jpn', viewer: 'fr' })).toBe('en');
    expect(defaultSubtitleTrackId([sub('x', 'ita')], { autoSubtitles: true, audioLanguage: 'jpn', viewer: 'fr' })).toBe('off');
    expect(defaultSubtitleTrackId([], { autoSubtitles: true, audioLanguage: 'jpn', viewer: 'fr' })).toBe('off');
  });

  it('keeps the file default when the sound language is unknown', () => {
    // A track tagged `und` may well be in the viewer language: no guessing.
    expect(defaultSubtitleTrackId(tracks, { autoSubtitles: true, audioLanguage: 'und', viewer: 'fr' })).toBe('en');
    expect(defaultSubtitleTrackId([frenchFull], { autoSubtitles: true, audioLanguage: 'und', viewer: 'fr' })).toBe('off');
  });
});

describe('tracks remembered for a series (CAR-111, CAR-353)', () => {
  const audios = [audio('a-en', 'en', { isDefault: true }), audio('a-fr', 'fr')];
  const subs = [sub('s-fr', 'fr'), sub('s-fr-forced', 'fr', { isForced: true })];
  const free = { audio: false, sub: false };
  const prefs = { autoSubtitles: true, viewer: 'fr' };
  const after = (
    remembered: { audioTrackId: string | null; subtitleTrackId: string | null },
    keep = free,
  ) => tracksAfterRemembered(audios, subs, remembered, keep, prefs);

  it('chooses the subtitles again for a remembered sound when none are remembered', () => {
    // Started in English with French subtitles; the series was last watched in French.
    expect(after({ audioTrackId: 'a-fr', subtitleTrackId: null })).toEqual({
      audioId: 'a-fr',
      subId: 's-fr-forced',
    });
  });

  it('keeps remembered subtitles, and tracks named in the address or picked by hand', () => {
    expect(after({ audioTrackId: 'a-fr', subtitleTrackId: 'off' })).toEqual({ audioId: 'a-fr', subId: 'off' });
    expect(after({ audioTrackId: 'a-fr', subtitleTrackId: null }, { audio: false, sub: true })).toEqual({
      audioId: 'a-fr',
      subId: undefined,
    });
    expect(after({ audioTrackId: 'a-fr', subtitleTrackId: null }, { audio: true, sub: false })).toEqual({
      audioId: undefined,
      subId: undefined,
    });
  });

  it('ignores remembered tracks the file does not have', () => {
    expect(after({ audioTrackId: 'gone', subtitleTrackId: 'gone' })).toEqual({ audioId: undefined, subId: undefined });
  });
});
