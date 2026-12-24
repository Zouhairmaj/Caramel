import {
  orderCastWithDirectorFirst,
  type CastMember,
  type Episode,
  type MediaItem,
} from '@/api/types';

/**
 * Defensive view-model helpers so the UI can consume optional extended API fields
 * (hlsUrl, credits, posterUrl, backdropUrl, person photos, ratings) without
 * modifying api/types.ts or api/client.ts.
 */

export interface ExtendedCredit {
  id?: string;
  /** Older/extended payloads use `name`; the server's raw credits use `person_name`. */
  name?: string;
  person_name?: string;
  role?: string;
  job?: string;
  character?: string | null;
  character_name?: string | null;
  profileUrl?: string;
  photoUrl?: string;
  isDirectorOrCreator?: boolean;
}

type ExtendedMediaRecord = MediaItem & {
  hlsUrl?: string;
  transcodeUrl?: string;
  /** Why the server will not convert the video, when it says so. */
  transcodeRefusal?: string;
  /** The file has sound and no video. */
  soundOnly?: boolean;
  credits?: ExtendedCredit[];
  logoUrl?: string;
  watched?: boolean;
};

export function getMediaPosterUrl(item: MediaItem): string | undefined {
  const ext = item as ExtendedMediaRecord;
  return typeof ext.posterUrl === 'string' && ext.posterUrl.length > 0 ? ext.posterUrl : undefined;
}

export function getMediaBackdropUrl(item: MediaItem): string | undefined {
  const ext = item as ExtendedMediaRecord;
  return typeof ext.backdropUrl === 'string' && ext.backdropUrl.length > 0
    ? ext.backdropUrl
    : undefined;
}

export function getMediaLogoUrl(item: MediaItem): string | undefined {
  const ext = item as ExtendedMediaRecord;
  return typeof ext.logoUrl === 'string' && ext.logoUrl.length > 0 ? ext.logoUrl : undefined;
}

export function getMediaHlsUrl(item: MediaItem): string | undefined {
  const ext = item as ExtendedMediaRecord;
  return typeof ext.hlsUrl === 'string' && ext.hlsUrl.length > 0 ? ext.hlsUrl : undefined;
}

/**
 * The server's HLS stream with the video converted to H.264 (MPEG-2 DVDs, 10-bit H.264, HEVC in
 * Firefox, AV1/VP9 on older devices), when it can convert this item's video.
 */
export function getMediaTranscodeUrl(item: MediaItem): string | undefined {
  const ext = item as ExtendedMediaRecord;
  return typeof ext.transcodeUrl === 'string' && ext.transcodeUrl.length > 0
    ? ext.transcodeUrl
    : undefined;
}

/**
 * True when this browser can play Opus in fMP4 but not Dolby Digital (AC-3) or Dolby Digital
 * Plus (E-AC-3), as in Chrome and Firefox. The server then converts AC-3 / E-AC-3 audio to Opus
 * during the HLS remux (the video is untouched); other audio codecs are unaffected.
 */
export function browserNeedsOpusAudio(): boolean {
  const ms = (globalThis as { MediaSource?: { isTypeSupported?: (type: string) => boolean } })
    .MediaSource;
  if (typeof ms?.isTypeSupported !== 'function') return false;
  const plays = (codec: string) => ms.isTypeSupported?.(`audio/mp4; codecs="${codec}"`) === true;
  return plays('opus') && !(plays('ec-3') && plays('ac-3'));
}

/** Whether this browser plays ALAC (Apple Lossless) from the file: Safari does. */
export function browserPlaysAlac(): boolean {
  if (typeof document === 'undefined') return false;
  return document.createElement('video').canPlayType('audio/mp4; codecs="alac"') !== '';
}

/** Video codecs the server streams as they are (copied into HLS, never converted). */
const STREAMED_VIDEO_CODECS = new Set(['H.264', 'HEVC', 'AV1', 'VP9']);

/** A typical stream of each codec this browser may lack, to ask the browser about. */
const VIDEO_CODEC_PROBES: Record<string, string> = {
  AV1: 'video/mp4; codecs="av01.0.08M.08"',
  VP9: 'video/mp4; codecs="vp09.00.41.08"',
};

/** Whether this browser decodes `mime` (Media Source Extensions or native playback). */
export function browserPlaysVideoType(mime: string): boolean {
  const ms = (globalThis as { MediaSource?: { isTypeSupported?: (type: string) => boolean } })
    .MediaSource;
  if (typeof ms?.isTypeSupported === 'function' && ms.isTypeSupported(mime)) return true;
  if (typeof document === 'undefined') return false;
  return document.createElement('video').canPlayType(mime) !== '';
}

/** A `.ts` / `.m2ts` recording, whose container browsers do not read (CAR-104). */
function isTransportStream(item: MediaItem): boolean {
  const container = item.specs?.container;
  return container === 'TS' || container === 'M2TS';
}

/** Files that always go through the server's HLS remux: Matroska, and transport
 * streams. */
function isRemuxedContainer(item: MediaItem): boolean {
  return item.specs?.container === 'MKV' || isTransportStream(item);
}

/**
 * Why this item's video cannot play here as it is, or `undefined` when it can (or when we cannot
 * tell, e.g. HEVC, which browsers report unreliably: a decode error then switches to the
 * converted stream). A Matroska codec the server cannot stream as is (MPEG-2, VC-1, MPEG-4
 * Part 2…) or one this browser cannot decode (AV1, VP9 on older devices) would otherwise leave
 * a black player. The server converts most of them ([`getPlaybackSource`]).
 */
export function unplayableVideoReason(
  item: MediaItem,
  playsVideoType: (mime: string) => boolean = browserPlaysVideoType,
): string | undefined {
  // Browsers do not read AVI files, whatever is inside, and the server cannot repackage them (CAR-105).
  if (item.specs?.container === 'AVI') {
    return 'This is an AVI file, a format Caramel cannot play in the browser yet. An app that plays AVI files, on a TV, phone or computer, can still open it.';
  }
  const codec = item.specs?.videoCodec;
  if (!codec) return undefined;
  // Only Matroska and TS always go through the server's HLS remux; other files (MP4, WebM…)
  // play directly, where the browser itself may decode codecs such as VP8.
  if (isRemuxedContainer(item) && !STREAMED_VIDEO_CODECS.has(codec)) {
    return `This video is in ${codec}, a format Caramel cannot stream yet.`;
  }
  const probe = VIDEO_CODEC_PROBES[codec];
  if (probe && !playsVideoType(probe)) {
    return `This browser cannot play ${codec} video. Try a recent Chrome, Edge or Firefox, or a newer device.`;
  }
  return undefined;
}

/**
 * Whether the browser shows no picture for a file that has one: it cannot decode the video
 * (HEVC, ProRes) but plays the sound over a black screen, without any error.
 */
export function pictureIsMissing(item: MediaItem | undefined, videoWidth: number): boolean {
  return videoWidth === 0 && !(item as ExtendedMediaRecord | undefined)?.soundOnly;
}

/**
 * What the player says when this device cannot decode the video and the server cannot
 * convert it either: which part failed, so the viewer knows whether another device helps.
 * The server's own reason (`transcodeRefusal`: Dolby Vision Profile 5, above 1080p on a NAS)
 * is quoted when it sent one. `wasConverted` is true when the converted stream itself failed.
 */
export function decodeFailureMessage(item: MediaItem, wasConverted: boolean): string {
  if (wasConverted) {
    return 'This device cannot play this video, even after conversion by the server.';
  }
  const format = [item.specs?.videoCodec, item.specs?.resolution].filter(Boolean).join(' ');
  const what = format ? `${format} video` : 'this video';
  const refusal = (item as ExtendedMediaRecord).transcodeRefusal;
  const why = refusal
    ? `and the server cannot convert it: ${refusal}`
    : 'and the server cannot convert it';
  return `This device cannot decode ${what}, ${why}. Try another device.`;
}

/** Adds `audio=opus` to an HLS URL (keeping any existing query string). */
export function withOpusAudio(hlsUrl: string): string {
  return withQueryParam(hlsUrl, 'audio=opus');
}

/**
 * The item whose file the player plays. A series has no file of its own: its chosen episode's
 * record (fetched separately) carries the stream URLs, specs and tracks. While that record
 * loads, nothing is played; if it cannot be found (offline preview), the series item is used.
 */
export function getPlaybackItem(
  item: MediaItem | null | undefined,
  episodeId: string | undefined,
  episodeItem: MediaItem | null | undefined,
  episodeSettled: boolean,
): MediaItem | undefined {
  if (!item) return undefined;
  if (!episodeId) return item;
  if (episodeItem) return episodeItem;
  return episodeSettled ? item : undefined;
}

export function getMediaStreamSource(
  item: MediaItem,
  needsOpusAudio: boolean = browserNeedsOpusAudio(),
  playsAlac: () => boolean = browserPlaysAlac,
): { url?: string; isHls: boolean } {
  const hlsUrl = getMediaHlsUrl(item);
  // An MP4 offers HLS to convert its Dolby (AC-3 / E-AC-3), DTS, TrueHD or ALAC sound, or to play
  // another of its audio tracks: play it directly when this browser plays the sound the file
  // starts with, so the server does no work.
  if (
    hlsUrl &&
    !isRemuxedContainer(item) &&
    item.streamUrl &&
    !(needsOpusAudio && firstAudioNeedsConverting(item)) &&
    !firstAudioIsSilent(item, playsAlac)
  ) {
    return { url: item.streamUrl, isHls: item.streamUrl.toLowerCase().includes('.m3u8') };
  }
  if (hlsUrl) {
    return { url: needsOpusAudio ? withOpusAudio(hlsUrl) : hlsUrl, isHls: true };
  }
  if (item.streamUrl) {
    const lower = item.streamUrl.toLowerCase();
    return { url: item.streamUrl, isHls: lower.includes('.m3u8') };
  }
  return { url: undefined, isHls: false };
}

/** Sound a browser without Dolby decoding cannot play from the file: the server converts it. */
const SOUND_TO_CONVERT = /^(AC3|EAC3|E-AC3|TrueHD|DTS)/i;

/** The containers a browser plays as they are: the MP4 family and WebM. */
const DIRECT_CONTAINERS = new Set(['MP4', 'M4V', 'MOV', 'WEBM']);

function playsFromFile(item: MediaItem): boolean {
  return DIRECT_CONTAINERS.has(item.specs?.container ?? '');
}

/** The real audio tracks of `item`, in file order, without the Night Mode entries. */
function realAudioTracks(item: MediaItem) {
  return (item.audioTracks ?? []).filter((t) => !t.nightMode);
}

/**
 * Whether the first audio track (the one a browser plays from the file) needs the server's
 * conversion where Dolby sound does not play. Unknown tracks (an older server): it does.
 */
function firstAudioNeedsConverting(item: MediaItem): boolean {
  const first = realAudioTracks(item)[0];
  return first === undefined || SOUND_TO_CONVERT.test(first.codec);
}

/**
 * Whether the first audio track plays silent from the file here, with no error to tell: the
 * server says which sounds Chrome and Edge do not play; Safari plays ALAC.
 */
function firstAudioIsSilent(item: MediaItem, playsAlac: () => boolean): boolean {
  const first = realAudioTracks(item)[0];
  if (!first?.needsConversion) return false;
  return !(/^ALAC\b/i.test(first.codec) && playsAlac());
}

/** Night Mode entries carry `NIGHT_MODE_STREAM_INDEX_OFFSET` + the real track's stream index. */
const NIGHT_MODE_STREAM_INDEX_OFFSET = 1000;

/** Audio the HLS remuxer copies as it is (AAC, Dolby Digital, Dolby Digital Plus). */
const COPIED_AUDIO = /^(AAC|AC3|EAC3)\b/i;
/** Audio the HLS remuxer converts to Opus only when nothing else plays, or when asked. */
const CONVERTED_AUDIO = /^(TrueHD|DTS|(FLAC|ALAC|MP[123]|Opus|Vorbis|PCM)\b)/i;

/**
 * The audio track that plays when the viewer picks none. A Matroska file goes through the HLS
 * remuxer, which picks the default track it copies as it is, else the first one it copies, else
 * the default (or first) track it converts to Opus (DTS, TrueHD, FLAC…). In a TS recording it
 * converts every other sound the server lists (MP2, MP3, LPCM). `directPlay` cannot tell:
 * the server sets it for those too. An MP4 or WebM file plays its first track: the browser plays it
 * from the file, and through HLS the player names it (see `getPlaybackSource`). Night Mode
 * entries are never picked on their own.
 */
export function servedAudioTrackId(item: MediaItem): string | undefined {
  const tracks = realAudioTracks(item);
  if (playsFromFile(item)) return tracks[0]?.id;
  const copied = tracks.filter((t) => COPIED_AUDIO.test(t.codec));
  const converted = isTransportStream(item)
    ? tracks
    : tracks.filter((t) => CONVERTED_AUDIO.test(t.codec));
  return (
    copied.find((t) => t.isDefault) ??
    copied[0] ??
    converted.find((t) => t.isDefault) ??
    converted[0]
  )?.id;
}

/** Appends `param` to `url`, keeping any existing query string. */
function withQueryParam(url: string, param: string): string {
  return `${url}${url.includes('?') ? '&' : '?'}${param}`;
}

/**
 * The HLS query that makes the server play `audioTrackId`, or `undefined` when no track is
 * chosen or the item has no such track. For a Matroska file, also `undefined` when the server
 * plays that track on its own. An MP4 or WebM always names its track: the remuxer's own pick (the
 * first track it copies) is not always the first track of the file, which the browser plays.
 */
function audioTrackQuery(item: MediaItem, audioTrackId: string | undefined): string | undefined {
  if (!audioTrackId) return undefined;
  if (!playsFromFile(item) && audioTrackId === servedAudioTrackId(item)) return undefined;
  const track = item.audioTracks?.find((t) => t.id === audioTrackId);
  if (track?.streamIndex === undefined) return undefined;
  if (track.nightMode) {
    return `audio_track=${track.streamIndex - NIGHT_MODE_STREAM_INDEX_OFFSET}&night=1`;
  }
  return `audio_track=${track.streamIndex}`;
}

/**
 * The position a new stream (another audio track) starts at: where the viewer is, unless the
 * stream playing has not reached its own start yet (`pendingStart`, still loading at 0 s), in
 * which case that start. Two quick track changes then both keep the viewer's place.
 */
export function positionToKeep(live: number, pendingStart: number | null): number {
  return live < 1 && pendingStart !== null ? pendingStart : live;
}

/** What the player loads: a stream (maybe converted to H.264 by the server), or why it can't. */
export interface PlaybackSource {
  url?: string;
  isHls: boolean;
  /** The server decodes the video and encodes it again as H.264 for this browser. */
  transcoding: boolean;
  /** Shown instead of a black player when nothing here can play the video. */
  message?: string;
}

/**
 * Picks the stream for `item`: as it is when this browser can decode the video, else the
 * server's H.264 conversion (also after a decode error, `forceTranscode`), else a message.
 */
export function getPlaybackSource(
  item: MediaItem,
  options: {
    forceTranscode?: boolean;
    needsOpusAudio?: boolean;
    playsVideoType?: (mime: string) => boolean;
    playsAlac?: () => boolean;
    /** The audio track the viewer chose; the server plays it instead of its default (CAR-196). */
    audioTrackId?: string;
  } = {},
): PlaybackSource {
  const needsOpusAudio = options.needsOpusAudio ?? browserNeedsOpusAudio();
  const reason = unplayableVideoReason(item, options.playsVideoType ?? browserPlaysVideoType);
  const transcodeUrl = getMediaTranscodeUrl(item);
  const trackQuery = audioTrackQuery(item, options.audioTrackId);
  const withTrack = (url: string) => (trackQuery ? withQueryParam(url, trackQuery) : url);
  const hlsUrl = getMediaHlsUrl(item);
  // A file played directly (an MP4, a WebM) always sounds its first track: another track needs the
  // server's HLS stream, which only it can pick a track in.
  const direct = playsFromFile(item);
  const wantsAnotherTrack =
    trackQuery !== undefined && (!direct || options.audioTrackId !== servedAudioTrackId(item));
  // The server cannot copy some videos (VP8, ProRes) into the stream that plays another track:
  // it converts them along.
  const convertsForTrack =
    wantsAnotherTrack && !hlsUrl && !STREAMED_VIDEO_CODECS.has(item.specs?.videoCodec ?? 'H.264');
  if ((reason || options.forceTranscode || convertsForTrack) && transcodeUrl) {
    return {
      url: withTrack(needsOpusAudio ? withOpusAudio(transcodeUrl) : transcodeUrl),
      isHls: true,
      transcoding: true,
    };
  }
  if (reason) return { isHls: false, transcoding: false, message: reason };
  if (wantsAnotherTrack && hlsUrl) {
    return {
      url: withTrack(needsOpusAudio ? withOpusAudio(hlsUrl) : hlsUrl),
      isHls: true,
      transcoding: false,
    };
  }
  const source = getMediaStreamSource(item, needsOpusAudio, options.playsAlac);
  // An MP4 whose sound the server converts names its track there too.
  if (direct && source.isHls && hlsUrl && source.url?.startsWith(hlsUrl)) {
    return { url: withTrack(source.url), isHls: true, transcoding: false };
  }
  return { ...source, transcoding: false };
}

export interface CastViewModel extends CastMember {
  photoUrl?: string;
}

export function getOrderedCast(item: MediaItem): CastViewModel[] {
  const ext = item as ExtendedMediaRecord;
  const rawList: CastViewModel[] = [];

  // The server's `cast` is already shaped for display (capitalised role, tone, initials).
  // Raw `credits` are only a fallback for payloads that don't send `cast`.
  const serverCast = Array.isArray(item.cast) ? item.cast : [];
  if (serverCast.length === 0 && Array.isArray(ext.credits)) {
    for (let i = 0; i < ext.credits.length; i += 1) {
      const c = ext.credits[i];
      const rawName = c?.name ?? c?.person_name;
      const name = typeof rawName === 'string' ? rawName.trim() : '';
      // A credit without a usable name can't be shown; skip it instead of crashing the page.
      if (!name) continue;
      const rawRole = c.role ?? c.job ?? 'Actor';
      const role = rawRole.charAt(0).toUpperCase() + rawRole.slice(1);
      const roleLower = role.toLowerCase();
      const initials = name
        .split(/\s+/)
        .map((w) => w[0] ?? '')
        .join('')
        .slice(0, 2)
        .toUpperCase();
      rawList.push({
        id: c.id ?? `credit-${i}-${name}`,
        name,
        role,
        character: c.character ?? c.character_name ?? undefined,
        isDirectorOrCreator:
          c.isDirectorOrCreator || roleLower.includes('director') || roleLower.includes('creator'),
        initials: initials || '??',
        tone: '#28252B',
        photoUrl: c.photoUrl ?? c.profileUrl,
      });
    }
  }
  if (rawList.length === 0) {
    for (const member of serverCast) {
      const mExt = member as CastMember & { photoUrl?: string; profileUrl?: string };
      rawList.push({
        ...member,
        photoUrl: mExt.photoUrl ?? mExt.profileUrl,
      });
    }
  }

  return orderCastWithDirectorFirst(rawList) as CastViewModel[];
}

export function getDirectorOrCreator(item: MediaItem): CastViewModel | undefined {
  const cast = getOrderedCast(item);
  return cast.find((c) => {
    const r = c.role.toLowerCase();
    return c.isDirectorOrCreator || r.includes('director') || r.includes('creator');
  });
}

export function isItemWatched(item: MediaItem): boolean {
  const ext = item as ExtendedMediaRecord;
  if (typeof ext.watched === 'boolean') return ext.watched;
  if (item.progressSeconds && item.durationSeconds > 0) {
    return item.progressSeconds / item.durationSeconds >= 0.92;
  }
  return false;
}

/** An episode is watched when the server says so; otherwise (offline preview) from its progress. */
export function isEpisodeWatched(ep: Episode): boolean {
  if (typeof ep.watched === 'boolean') return ep.watched;
  if (ep.progressSeconds && ep.durationSeconds > 0) {
    return ep.progressSeconds / ep.durationSeconds >= 0.9;
  }
  return false;
}

export function getProgressRatio(item: MediaItem): number {
  if (!item.progressSeconds || item.durationSeconds <= 0) return 0;
  return Math.max(0, Math.min(1, item.progressSeconds / item.durationSeconds));
}

/**
 * "Release Date" order: newest first. Titles are grouped by the year shown on their card,
 * then ordered inside that year by their full release date, so titles from the same year
 * follow their real release order instead of falling back to A–Z. A same-year title with
 * no full date goes after the dated ones; titles with no year at all go last.
 */
export function compareByReleaseDateDesc(a: MediaItem, b: MediaItem): number {
  const ya = a.year > 0 ? a.year : -Infinity;
  const yb = b.year > 0 ? b.year : -Infinity;
  if (ya !== yb) return yb - ya > 0 ? 1 : -1;
  const da = a.releaseDate ?? '';
  const db = b.releaseDate ?? '';
  if (da !== db) return da < db ? 1 : -1;
  return a.title.localeCompare(b.title);
}

/**
 * A language's own name ("Français", "English") from the track's ISO 639 code ("fre", "fra",
 * "eng"…), or undefined when the code is missing or unknown.
 */
export function languageDisplayName(code: string | undefined): string | undefined {
  const lower = code?.trim().toLowerCase();
  if (!lower || lower === 'und' || lower === 'off') return undefined;
  try {
    const name = new Intl.DisplayNames([lower], { type: 'language' }).of(lower);
    if (!name || name.toLowerCase() === lower || name === 'root') return undefined;
    return name.charAt(0).toLocaleUpperCase(lower) + name.slice(1);
  } catch {
    return undefined;
  }
}

/** Codec ids that are not a useful title ("mov_text", "subrip"…). */
const CODEC_LIKE_TITLES =
  /^(mov_text|tx3g|subrip|srt|ass|ssa|webvtt|hdmv_pgs_subtitle|pgs|vobsub|dvd_subtitle|dvb_subtitle|dvb_teletext|text)$/i;

/**
 * Label for a subtitle track in the player: language name, then the track's own title when it adds
 * something, then Forced / SDH. Falls back to "Unknown language".
 */
export function subtitleTrackLabel(track: {
  languageCode?: string;
  title?: string;
  isForced?: boolean;
}): string {
  const language = languageDisplayName(track.languageCode);
  const rawTitle = track.title?.trim() ?? '';
  const title =
    rawTitle &&
    !CODEC_LIKE_TITLES.test(rawTitle) &&
    rawTitle.toLowerCase() !== language?.toLowerCase()
      ? rawTitle
      : '';
  const parts = [language ?? (title ? '' : 'Unknown language'), title].filter(Boolean);
  const lowerTitle = title.toLowerCase();
  if (track.isForced && !lowerTitle.includes('forced') && !lowerTitle.includes('forcé')) {
    parts.push('Forced');
  }
  return parts.join(' · ');
}

/**
 * The label of each subtitle track of a menu, all different: tracks that would read the same
 * ("English", "English") get a number from the second one on ("English (2)"). It goes before the
 * title, whose end a narrow menu cuts off.
 */
export function subtitleTrackLabels(tracks: Parameters<typeof subtitleTrackLabel>[0][]): string[] {
  const used = new Set<string>();
  return tracks.map((track) => {
    const plain = subtitleTrackLabel(track);
    const [first, ...rest] = plain.split(' · ');
    let label = plain;
    for (let count = 2; used.has(label); count += 1) {
      label = [`${first} (${count})`, ...rest].join(' · ');
    }
    used.add(label);
    return label;
  });
}

/** Subtitle formats the server can turn into text cues (image formats like PGS cannot). */
const TEXT_SUBTITLE_FORMATS = new Set([
  'MOV_TEXT',
  'TX3G',
  'SRT',
  'SUBRIP',
  'ASS',
  'SSA',
  'WEBVTT',
  'TEXT',
  'DVB_TELETEXT',
]);

/** True when the web player can show this subtitle track (text, not image). */
export function isTextSubtitle(format: string | undefined): boolean {
  return TEXT_SUBTITLE_FORMATS.has((format ?? '').toUpperCase());
}
