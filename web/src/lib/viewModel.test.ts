import { afterEach, describe, expect, it, vi } from 'vitest';
import type { MediaItem } from '@/api/types';
import {
  browserNeedsOpusAudio,
  compareByReleaseDateDesc,
  decodeFailureMessage,
  getMediaStreamSource,
  getOrderedCast,
  getPlaybackItem,
  getPlaybackSource,
  pictureIsMissing,
  positionToKeep,
  servedAudioTrackId,
  withOpusAudio,
  isTextSubtitle,
  subtitleTrackLabel,
  subtitleTrackLabels,
  unplayableVideoReason,
} from './viewModel';

const base = { cast: [] } as unknown as MediaItem;

describe('getOrderedCast', () => {
  it('reads the server credits shape (person_name, character_name) without crashing', () => {
    const item = {
      ...base,
      credits: [
        { id: 'a', person_name: 'Tom Hanks', role: 'actor', character_name: 'Forrest' },
        { id: 'b', person_name: 'Robert Zemeckis', role: 'director', character_name: null },
      ],
    } as unknown as MediaItem;
    const cast = getOrderedCast(item);
    expect(cast.map((c) => c.name)).toEqual(['Robert Zemeckis', 'Tom Hanks']);
    expect(cast[1]).toMatchObject({ initials: 'TH', character: 'Forrest', role: 'Actor' });
    expect(cast[0].role).toBe('Director');
    expect(cast[0].character).toBeUndefined();
  });

  it('prefers the server cast over raw credits', () => {
    const item = {
      ...base,
      cast: [{ id: 'c', name: 'Jane Doe', role: 'Actor', initials: 'JD', tone: '#123' }],
      credits: [{ id: 'a', person_name: 'Tom Hanks', role: 'actor' }],
    } as unknown as MediaItem;
    expect(getOrderedCast(item).map((c) => c.name)).toEqual(['Jane Doe']);
  });

  it('skips credits without a name and falls back to cast', () => {
    const item = {
      ...base,
      cast: [{ id: 'c', name: 'Jane Doe', role: 'actor', initials: 'JD', tone: '#000' }],
      credits: [{ id: 'x', role: 'actor' }],
    } as unknown as MediaItem;
    expect(getOrderedCast(item).map((c) => c.name)).toEqual(['Jane Doe']);
  });
});

function stubMediaSource(supported: string[]) {
  vi.stubGlobal('MediaSource', {
    isTypeSupported: (type: string) => supported.some((codec) => type.includes(`"${codec}"`)),
  });
}

afterEach(() => {
  vi.unstubAllGlobals();
});

describe('browserNeedsOpusAudio', () => {
  it('asks for Opus in a Chrome-like browser without Dolby audio', () => {
    stubMediaSource(['opus', 'mp4a.40.2']);
    expect(browserNeedsOpusAudio()).toBe(true);
  });

  it('keeps Dolby audio when the browser decodes AC-3 and E-AC-3 (Safari, Edge)', () => {
    stubMediaSource(['opus', 'ac-3', 'ec-3']);
    expect(browserNeedsOpusAudio()).toBe(false);
  });

  it('does nothing without Media Source Extensions or Opus', () => {
    vi.stubGlobal('MediaSource', undefined);
    expect(browserNeedsOpusAudio()).toBe(false);
    stubMediaSource(['mp4a.40.2']);
    expect(browserNeedsOpusAudio()).toBe(false);
  });
});

describe('getMediaStreamSource', () => {
  const item = { hlsUrl: '/api/v1/hls/abc/master.m3u8' } as unknown as MediaItem;

  it('adds audio=opus to the HLS URL when needed', () => {
    expect(getMediaStreamSource(item, true)).toEqual({
      url: '/api/v1/hls/abc/master.m3u8?audio=opus',
      isHls: true,
    });
    expect(getMediaStreamSource(item, false).url).toBe('/api/v1/hls/abc/master.m3u8');
  });

  it('plays an MP4 directly unless its Dolby sound needs converting', () => {
    const mp4 = {
      hlsUrl: '/api/v1/hls/abc/master.m3u8',
      streamUrl: '/api/v1/stream/abc',
      specs: { container: 'MP4' },
    } as unknown as MediaItem;
    expect(getMediaStreamSource(mp4, false)).toEqual({ url: '/api/v1/stream/abc', isHls: false });
    expect(getMediaStreamSource(mp4, true)).toEqual({
      url: '/api/v1/hls/abc/master.m3u8?audio=opus',
      isHls: true,
    });
  });

  it('keeps an existing query string', () => {
    expect(withOpusAudio('/m.m3u8?t=1')).toBe('/m.m3u8?t=1&audio=opus');
  });
});

describe('compareByReleaseDateDesc', () => {
  const item = (title: string, year: number, releaseDate?: string) =>
    ({ ...base, title, year, releaseDate }) as unknown as MediaItem;

  it('orders same-year titles by their real release date, newest first', () => {
    const items = [
      item('Avatar', 2009, '2009-12-15'),
      item('Up', 2009, '2009-05-28'),
      item('District 9', 2009, '2009-08-13'),
      item('Dune: Part Two', 2024, '2024-02-27'),
    ];
    expect(items.sort(compareByReleaseDateDesc).map((i) => i.title)).toEqual([
      'Dune: Part Two',
      'Avatar',
      'District 9',
      'Up',
    ]);
  });

  it('keeps year-only titles with their year and puts undated titles last', () => {
    const items = [
      item('No Date', 0),
      item('Old Scan', 2009),
      item('Avatar', 2009, '2009-12-15'),
      item('Heat', 1995, '1995-12-15'),
    ];
    expect(items.sort(compareByReleaseDateDesc).map((i) => i.title)).toEqual([
      'Avatar',
      'Old Scan',
      'Heat',
      'No Date',
    ]);
  });

  it('groups by the year shown on the card even if the date disagrees', () => {
    const items = [item('Early 2010', 2010, '2010-01-05'), item('Late Dated', 2010, '2009-12-18')];
    items.push(item('Mid 2009', 2009, '2009-06-01'));
    expect(items.sort(compareByReleaseDateDesc).map((i) => i.title)).toEqual([
      'Early 2010',
      'Late Dated',
      'Mid 2009',
    ]);
  });
});

describe('subtitleTrackLabel', () => {
  it('names the language instead of the codec', () => {
    expect(subtitleTrackLabel({ languageCode: 'fre', title: 'mov_text' })).toBe('Français');
    expect(subtitleTrackLabel({ languageCode: 'eng', title: 'mov_text' })).toBe('English');
  });

  it('keeps a real title and flags forced tracks', () => {
    expect(subtitleTrackLabel({ languageCode: 'eng', title: 'SDH' })).toBe('English · SDH');
    expect(subtitleTrackLabel({ languageCode: 'fra', title: 'mov_text', isForced: true })).toBe(
      'Français · Forced',
    );
  });

  it('falls back when the language is unknown', () => {
    expect(subtitleTrackLabel({ languageCode: 'und', title: 'mov_text' })).toBe('Unknown language');
    expect(subtitleTrackLabel({ languageCode: 'fra', title: 'dvb_teletext' })).toBe('Français');
    expect(subtitleTrackLabel({ languageCode: 'und', title: 'Commentary' })).toBe('Commentary');
  });
});

describe('subtitleTrackLabels', () => {
  it('tells tracks with the same label apart', () => {
    const eng = { languageCode: 'eng', title: 'pgs' };
    expect(
      subtitleTrackLabels([
        eng,
        { languageCode: 'fra', title: 'pgs' },
        eng,
        { languageCode: 'eng', title: 'SDH' },
        { languageCode: 'eng', title: 'srt' },
        { languageCode: 'eng', title: 'SDH' },
      ]),
    ).toEqual([
      'English',
      'Français',
      'English (2)',
      'English · SDH',
      'English (3)',
      'English (2) · SDH',
    ]);
    // A title that already looks numbered.
    const titled = ['A', 'A', 'A (2)'].map((title) => ({ title }));
    expect(new Set(subtitleTrackLabels(titled)).size).toBe(3);
    expect(subtitleTrackLabels([])).toEqual([]);
  });
});

describe('isTextSubtitle', () => {
  it('accepts text formats and rejects image ones', () => {
    for (const f of ['MOV_TEXT', 'SRT', 'ASS', 'WEBVTT', 'srt', 'DVB_TELETEXT'])
      expect(isTextSubtitle(f)).toBe(true);
    for (const f of ['PGS', 'VOBSUB', 'DVD_SUBTITLE', '', undefined])
      expect(isTextSubtitle(f)).toBe(false);
  });
});

describe('getPlaybackItem', () => {
  const series = { ...base, id: 'series' } as MediaItem;
  const episode = { ...base, id: 'episode' } as MediaItem;

  it('plays a film itself', () => {
    expect(getPlaybackItem(series, undefined, undefined, false)).toBe(series);
  });

  it("plays the chosen episode's own record, not the series", () => {
    expect(getPlaybackItem(series, 'episode', episode, true)).toBe(episode);
  });

  it('plays nothing while the episode record loads', () => {
    expect(getPlaybackItem(series, 'episode', undefined, false)).toBeUndefined();
  });

  it('falls back to the series when the episode record is missing (offline preview)', () => {
    expect(getPlaybackItem(series, 'episode', null, true)).toBe(series);
  });

  it('plays nothing without a media item', () => {
    expect(getPlaybackItem(undefined, undefined, undefined, true)).toBeUndefined();
  });
});

describe('unplayableVideoReason', () => {
  const withCodec = (videoCodec: string, container = 'MKV') =>
    ({ specs: { videoCodec, container } }) as unknown as MediaItem;
  const plays = (ok: string[]) => (mime: string) => ok.some((c) => mime.includes(c));

  it('lets H.264 and HEVC through without asking the browser', () => {
    expect(unplayableVideoReason(withCodec('H.264'), plays([]))).toBeUndefined();
    expect(unplayableVideoReason(withCodec('HEVC'), plays([]))).toBeUndefined();
  });

  it('plays AV1 and VP9 only where the browser decodes them', () => {
    expect(unplayableVideoReason(withCodec('AV1'), plays(['av01']))).toBeUndefined();
    expect(unplayableVideoReason(withCodec('VP9'), plays(['vp09']))).toBeUndefined();
    expect(unplayableVideoReason(withCodec('AV1'), plays(['vp09']))).toContain('cannot play AV1');
    expect(unplayableVideoReason(withCodec('VP9'), plays([]))).toContain('cannot play VP9');
  });

  it('explains formats Caramel cannot stream yet', () => {
    expect(unplayableVideoReason(withCodec('MPEG-2'), plays(['av01']))).toContain('MPEG-2');
    expect(unplayableVideoReason(withCodec('VC1'), plays([]))).toContain('cannot stream yet');
  });

  it('leaves files the browser plays directly (VP8 WebM, MP4) to the browser', () => {
    expect(unplayableVideoReason(withCodec('VP8', 'WEBM'), plays([]))).toBeUndefined();
    expect(unplayableVideoReason(withCodec('MPEG4', 'MP4'), plays([]))).toBeUndefined();
  });

  it('treats a TS recording like Matroska: remuxed by the server, VC-1 not streamed', () => {
    expect(unplayableVideoReason(withCodec('H.264', 'TS'), plays(['avc1']))).toBeUndefined();
    expect(unplayableVideoReason(withCodec('HEVC', 'M2TS'), plays([]))).toBeUndefined();
    expect(unplayableVideoReason(withCodec('VC1', 'M2TS'), plays([]))).toContain('cannot stream yet');
  });

  it('says that an AVI does not play in a browser, whatever the browser decodes', () => {
    for (const codec of ['MPEG4', 'MS-MPEG-4', 'H.264']) {
      expect(unplayableVideoReason(withCodec(codec, 'AVI'), () => true)).toContain('AVI file');
    }
    const avi = { specs: { container: 'AVI', videoCodec: 'H.264' }, streamUrl: '/api/v1/stream/x' };
    const source = getPlaybackSource(avi as unknown as MediaItem, { needsOpusAudio: false });
    expect(source.url).toBeUndefined();
    expect(source.message).toContain('AVI file');
  });

  it('says nothing when the codec is unknown', () => {
    expect(unplayableVideoReason({} as MediaItem, plays([]))).toBeUndefined();
  });
});

describe('getPlaybackSource', () => {
  const plays = (ok: string[]) => (mime: string) => ok.some((c) => mime.includes(c));
  const item = (videoCodec: string, transcodeUrl?: string, container = 'MKV') =>
    ({
      specs: { videoCodec, container },
      hlsUrl: '/api/v1/hls/x/master.m3u8',
      streamUrl: '/api/v1/stream/x',
      transcodeUrl,
    }) as unknown as MediaItem;
  const convert = '/api/v1/hls/x/master.m3u8?video=h264';

  it('streams a video the browser decodes as it is', () => {
    const source = getPlaybackSource(item('H.264', convert), {
      needsOpusAudio: false,
      playsVideoType: plays([]),
    });
    expect(source).toMatchObject({ url: '/api/v1/hls/x/master.m3u8', transcoding: false });
  });

  it('converts a DVD (MPEG-2) or an AV1 film this browser cannot decode', () => {
    for (const codec of ['MPEG-2', 'AV1']) {
      const source = getPlaybackSource(item(codec, convert), {
        needsOpusAudio: false,
        playsVideoType: plays(['vp09']),
      });
      expect(source).toEqual({ url: convert, isHls: true, transcoding: true });
    }
  });

  it('keeps the Opus audio conversion on the converted stream', () => {
    const source = getPlaybackSource(item('MPEG-2', convert), {
      needsOpusAudio: true,
      playsVideoType: plays([]),
    });
    expect(source.url).toBe(`${convert}&audio=opus`);
  });

  it('switches to the conversion after a decode error (HEVC in Firefox)', () => {
    const source = getPlaybackSource(item('HEVC', convert), {
      forceTranscode: true,
      needsOpusAudio: false,
      playsVideoType: plays([]),
    });
    expect(source).toMatchObject({ url: convert, transcoding: true });
  });

  it('plays a TS recording through the remux, and converts its MPEG-2 video', () => {
    const remux = getPlaybackSource(item('H.264', convert, 'TS'), {
      needsOpusAudio: false,
      playsVideoType: plays(['avc1']),
    });
    expect(remux).toMatchObject({ url: '/api/v1/hls/x/master.m3u8', transcoding: false });
    const dvb = getPlaybackSource(item('MPEG-2', convert, 'TS'), {
      needsOpusAudio: false,
      playsVideoType: plays([]),
    });
    expect(dvb).toEqual({ url: convert, isHls: true, transcoding: true });
  });

  it('explains when the server cannot convert the video either', () => {
    const source = getPlaybackSource(item('VC1'), {
      needsOpusAudio: false,
      playsVideoType: plays([]),
    });
    expect(source.url).toBeUndefined();
    expect(source.message).toContain('cannot stream yet');
  });
});

describe('pictureIsMissing', () => {
  it('tells a picture the browser cannot decode from a file without any', () => {
    expect(pictureIsMissing({} as MediaItem, 0)).toBe(true);
    expect(pictureIsMissing({} as MediaItem, 1920)).toBe(false);
    expect(pictureIsMissing({ soundOnly: true } as unknown as MediaItem, 0)).toBe(false);
  });
});

describe('decodeFailureMessage', () => {
  const video = (videoCodec: string, resolution: string, transcodeRefusal?: string) =>
    ({ specs: { videoCodec, resolution }, transcodeRefusal }) as unknown as MediaItem;

  it("quotes the server's reason for not converting the video", () => {
    const refusal = 'this video is too big to convert on this machine (1080p at most)';
    expect(decodeFailureMessage(video('HEVC', '4K', refusal), false)).toBe(
      `This device cannot decode HEVC 4K video, and the server cannot convert it: ${refusal}. Try another device.`,
    );
  });

  it('names the format when the server gives no reason', () => {
    expect(decodeFailureMessage(video('HEVC', '1080p'), false)).toBe(
      'This device cannot decode HEVC 1080p video, and the server cannot convert it. Try another device.',
    );
  });

  it('says the converted stream failed too', () => {
    expect(decodeFailureMessage(video('HEVC', '1080p'), true)).toContain('even after conversion');
  });

  it('copes with a record without specs', () => {
    expect(decodeFailureMessage({} as MediaItem, false)).toContain('cannot decode this video');
  });
});

describe('audio track choice (CAR-196)', () => {
  const plays = () => true;
  const track = (id: string, streamIndex: number, extra: Record<string, unknown> = {}) => ({
    id,
    streamIndex,
    language: 'EN',
    languageCode: 'en',
    codec: 'AAC',
    channels: '2.0',
    title: id,
    directPlay: true,
    ...extra,
  });
  const film = (audioTracks: unknown[], container = 'MKV', hlsUrl?: string) =>
    ({
      specs: { videoCodec: 'H.264', container },
      hlsUrl: hlsUrl ?? (container === 'MKV' ? '/api/v1/hls/x/master.m3u8' : undefined),
      streamUrl: '/api/v1/stream/x',
      transcodeUrl: '/api/v1/hls/x/master.m3u8?video=h264',
      audioTracks,
    }) as unknown as MediaItem;
  const english = track('en', 1, { isDefault: true });
  const french = track('fr', 2, { languageCode: 'fr' });

  it('names the track the server plays when the address names none', () => {
    expect(servedAudioTrackId(film([english, french]))).toBe('en');
    // A default DTS track (the server marks it directPlay too) loses to a track the remuxer
    // copies: the server plays the AC-3 one.
    const dts = track('dts', 1, { isDefault: true, codec: 'DTS-HD MA 5.1' });
    const ac3 = track('ac3', 2, { codec: 'AC3 5.1' });
    expect(servedAudioTrackId(film([dts, ac3]))).toBe('ac3');
    // Only converted tracks (DTS, TrueHD): the default one is converted to Opus.
    const truehd = track('thd', 2, { codec: 'TrueHD 7.1 Atmos' });
    expect(servedAudioTrackId(film([{ ...dts, isDefault: false }, truehd]))).toBe('dts');
    const defaultTruehd = { ...truehd, isDefault: true };
    expect(servedAudioTrackId(film([{ ...dts, isDefault: false }, defaultTruehd]))).toBe('thd');
    expect(
      servedAudioTrackId(film([track('night', 1001, { nightMode: true, isDefault: true }), french])),
    ).toBe('fr');
  });

  it('names the converted sound of a TS recording when nothing in it is copied', () => {
    const mp2 = track('mp2', 1, { isDefault: true, codec: 'MP2 2.0' });
    const lpcm = track('lpcm', 2, { codec: 'LPCM 5.1' });
    const ac3 = track('ac3', 3, { codec: 'AC3 5.1' });
    expect(servedAudioTrackId(film([mp2, lpcm], 'TS'))).toBe('mp2');
    expect(servedAudioTrackId(film([lpcm], 'M2TS'))).toBe('lpcm');
    expect(servedAudioTrackId(film([mp2, lpcm, ac3], 'M2TS'))).toBe('ac3');
  });

  it('names the converted sound of a Matroska file when nothing in it is copied', () => {
    for (const codec of ['FLAC 2.0', 'Opus 5.1', 'MP3 2.0', 'VORBIS', 'PCM']) {
      const only = track('only', 1, { codec });
      expect(servedAudioTrackId(film([only]))).toBe('only');
      expect(servedAudioTrackId(film([{ ...only, isDefault: true }, french]))).toBe('fr');
    }
    expect(servedAudioTrackId(film([track('wma', 1, { codec: 'WMA' })]))).toBeUndefined();
  });

  it('plays a WebM directly, and another of its audio tracks through HLS', () => {
    const opus = (id: string, index: number) => track(id, index, { codec: 'Opus 2.0' });
    const webm = film([opus('en', 1), opus('fr', 2)], 'WEBM', '/api/v1/hls/x/master.m3u8');
    const source = (audioTrackId?: string) =>
      getPlaybackSource(webm, { audioTrackId, needsOpusAudio: true, playsVideoType: plays });
    expect(source()).toMatchObject({ url: '/api/v1/stream/x', isHls: false });
    expect(source('en')).toMatchObject({ url: '/api/v1/stream/x', isHls: false });
    expect(source('fr')).toMatchObject({
      url: '/api/v1/hls/x/master.m3u8?audio=opus&audio_track=2',
      isHls: true,
    });
  });

  it('keeps the stream address for the track the server already plays', () => {
    const source = getPlaybackSource(film([english, french]), {
      audioTrackId: 'en',
      needsOpusAudio: false,
      playsVideoType: plays,
    });
    expect(source.url).toBe('/api/v1/hls/x/master.m3u8');
  });

  it('asks the server for another track by its stream index', () => {
    const source = getPlaybackSource(film([english, french]), {
      audioTrackId: 'fr',
      needsOpusAudio: true,
      playsVideoType: plays,
    });
    expect(source.url).toBe('/api/v1/hls/x/master.m3u8?audio=opus&audio_track=2');
  });

  it('asks for Night Mode on the real track behind a Night Mode entry', () => {
    const night = track('en:night', 1001, { nightMode: true, directPlay: false });
    const source = getPlaybackSource(film([english, french, night]), {
      audioTrackId: 'en:night',
      needsOpusAudio: false,
      playsVideoType: plays,
    });
    expect(source.url).toBe('/api/v1/hls/x/master.m3u8?audio_track=1&night=1');
  });

  it('keeps the chosen track on the converted (H.264) stream', () => {
    const source = getPlaybackSource(film([english, french]), {
      audioTrackId: 'fr',
      forceTranscode: true,
      needsOpusAudio: false,
      playsVideoType: plays,
    });
    expect(source.url).toBe('/api/v1/hls/x/master.m3u8?video=h264&audio_track=2');
  });

  it('plays an MP4 through HLS when another track is chosen and the server offers HLS', () => {
    const mp4 = film([english, french], 'MP4', '/api/v1/hls/x/master.m3u8');
    expect(
      getPlaybackSource(mp4, { audioTrackId: 'en', needsOpusAudio: false, playsVideoType: plays })
        .url,
    ).toBe('/api/v1/stream/x');
    expect(
      getPlaybackSource(mp4, { audioTrackId: 'fr', needsOpusAudio: false, playsVideoType: plays }),
    ).toMatchObject({ url: '/api/v1/hls/x/master.m3u8?audio_track=2', isHls: true });
  });

  it('takes the first track of an MP4 as the one it plays, whatever the default flag says', () => {
    // English AC-3 first (not default), French AC-3 second (default): the browser plays the
    // file's first track, and the MP4 remuxer copies its first copiable track.
    const en = track('en', 1, { codec: 'AC3 5.1' });
    const fr = track('fr', 2, { codec: 'AC3 5.1', isDefault: true, languageCode: 'fr' });
    const mp4 = film([en, fr], 'MP4', '/api/v1/hls/x/master.m3u8');
    expect(servedAudioTrackId(mp4)).toBe('en');
    // Where Dolby sound needs converting, the HLS stream names the chosen track, either one.
    const opus = { needsOpusAudio: true, playsVideoType: plays };
    expect(getPlaybackSource(mp4, { ...opus, audioTrackId: 'fr' }).url).toBe(
      '/api/v1/hls/x/master.m3u8?audio=opus&audio_track=2',
    );
    expect(getPlaybackSource(mp4, { ...opus, audioTrackId: 'en' }).url).toBe(
      '/api/v1/hls/x/master.m3u8?audio=opus&audio_track=1',
    );
    // Where the browser plays it, the first track stays a direct play.
    expect(
      getPlaybackSource(mp4, { audioTrackId: 'en', needsOpusAudio: false, playsVideoType: plays })
        .url,
    ).toBe('/api/v1/stream/x');
  });

  it('lets the viewer pick another AAC track of an MP4 through HLS', () => {
    // An MP4 with two AAC tracks: the server offers HLS for the choice of track only.
    const en = track('en', 1, { isDefault: true });
    const fr = track('fr', 2, { languageCode: 'fr' });
    const mp4 = film([en, fr], 'MP4', '/api/v1/hls/x/master.m3u8');
    // AAC plays everywhere: no server work for the first track, even in Chrome.
    for (const needsOpusAudio of [true, false]) {
      expect(
        getPlaybackSource(mp4, { audioTrackId: 'en', needsOpusAudio, playsVideoType: plays }),
      ).toMatchObject({ url: '/api/v1/stream/x', isHls: false });
      expect(getMediaStreamSource(mp4, needsOpusAudio).url).toBe('/api/v1/stream/x');
    }
    expect(
      getPlaybackSource(mp4, { audioTrackId: 'fr', needsOpusAudio: false, playsVideoType: plays }),
    ).toMatchObject({ url: '/api/v1/hls/x/master.m3u8?audio_track=2', isHls: true });
  });

  it('asks for a default DTS track the server would skip for an AC-3 one', () => {
    const dts = track('dts', 1, { isDefault: true, codec: 'DTS-HD MA 5.1' });
    const ac3 = track('ac3', 2, { codec: 'AC3 5.1' });
    const source = getPlaybackSource(film([dts, ac3]), {
      audioTrackId: 'dts',
      needsOpusAudio: true,
      playsVideoType: plays,
    });
    expect(source.url).toBe('/api/v1/hls/x/master.m3u8?audio=opus&audio_track=1');
  });

  it('ignores a track id the item does not have', () => {
    const source = getPlaybackSource(film([english, french]), {
      audioTrackId: 'gone',
      needsOpusAudio: false,
      playsVideoType: plays,
    });
    expect(source.url).toBe('/api/v1/hls/x/master.m3u8');
  });
});

describe('sounds and videos a browser half plays (CAR-388)', () => {
  const HLS = '/api/v1/hls/x/master.m3u8';
  const track = (id: string, streamIndex: number, codec: string, needsConversion?: boolean) => ({
    id,
    streamIndex,
    codec,
    language: 'EN',
    languageCode: 'en',
    channels: '2.0',
    title: id,
    directPlay: true,
    needsConversion,
  });
  const file = (
    videoCodec: string,
    container: string,
    audioTracks: unknown[],
    urls: Record<string, string | undefined>,
  ) =>
    ({
      specs: { videoCodec, container },
      streamUrl: '/api/v1/stream/x',
      audioTracks,
      ...urls,
    }) as unknown as MediaItem;
  const options = { needsOpusAudio: false, playsVideoType: () => true, playsAlac: () => false };

  it('converts ALAC, which Chrome plays silent from an MP4, but not where it plays', () => {
    const film = file('H.264', 'M4V', [track('a', 1, 'ALAC 2.0', true)], { hlsUrl: HLS });
    expect(getPlaybackSource(film, options)).toMatchObject({ url: HLS, isHls: true });
    expect(getPlaybackSource(film, { ...options, needsOpusAudio: true }).url).toBe(
      `${HLS}?audio=opus`,
    );
    expect(getPlaybackSource(film, { ...options, audioTrackId: 'a' }).url).toBe(
      `${HLS}?audio_track=1`,
    );
    expect(getPlaybackSource(film, { ...options, playsAlac: () => true })).toMatchObject({
      url: '/api/v1/stream/x',
      isHls: false,
    });
  });

  it('converts the PCM kinds the server names, and plays the others from the file', () => {
    const film = (needsConversion?: boolean) =>
      file('H.264', 'MOV', [track('a', 1, 'PCM 2.0', needsConversion)], { hlsUrl: HLS });
    expect(getPlaybackSource(film(true), { ...options, playsAlac: () => true }).url).toBe(HLS);
    expect(getPlaybackSource(film(), options).url).toBe('/api/v1/stream/x');
  });

  it('converts a VP8 video only when another audio track is picked', () => {
    const transcodeUrl = `${HLS}?video=h264`;
    const clip = file('VP8', 'WEBM', [track('a', 1, 'Opus 2.0'), track('b', 2, 'VORBIS')], {
      transcodeUrl,
    });
    for (const audioTrackId of [undefined, 'a']) {
      expect(getPlaybackSource(clip, { ...options, audioTrackId })).toMatchObject({
        url: '/api/v1/stream/x',
        transcoding: false,
      });
    }
    expect(getPlaybackSource(clip, { ...options, audioTrackId: 'b' })).toEqual({
      url: `${transcodeUrl}&audio_track=2`,
      isHls: true,
      transcoding: true,
    });
  });
});

describe('positionToKeep', () => {
  it('keeps the place of a stream still loading when another track is picked', () => {
    // A track picked at 600 s, then another before the new stream reached 600 s.
    expect(positionToKeep(0, 600)).toBe(600);
    expect(positionToKeep(0.4, 600)).toBe(600);
  });

  it('takes the live position once playback has started', () => {
    expect(positionToKeep(612, 600)).toBe(612);
    expect(positionToKeep(42, null)).toBe(42);
    expect(positionToKeep(0, null)).toBe(0);
  });
});
