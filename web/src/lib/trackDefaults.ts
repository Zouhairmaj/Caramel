import type { AudioTrack, SubtitleTrack } from '@/api/types';

/**
 * The tracks a film starts with, from the account's Settings › Subtitles & Audio switches
 * (CAR-313). A series episode then follows the tracks last picked in the series (CAR-111), and
 * an address that names tracks wins over both.
 */

/**
 * The two-letter language of an ISO 639 code (`fre`, `fra` and `fr-CA` are all `fr`), or
 * undefined when missing, undetermined or not a language code.
 */
export function baseLanguage(code: string | undefined): string | undefined {
  const trimmed = code?.trim();
  if (!trimmed) return undefined;
  try {
    const [canonical] = Intl.getCanonicalLocales(trimmed);
    const language = canonical?.split('-')[0]?.toLowerCase();
    return language && language !== 'und' ? language : undefined;
  } catch {
    return undefined;
  }
}

/** The viewer's language: the first one the browser asks for. */
export function viewerLanguage(languages: readonly string[]): string | undefined {
  return baseLanguage(languages[0]);
}

function sameLanguage(code: string | undefined, language: string | undefined): boolean {
  return language !== undefined && baseLanguage(code) === language;
}

const COMMENTARY = /commentar|kommentar|comentario/i;

/**
 * The audio track to start with: one in the film's original language when `preferOriginalAudio`,
 * else one in the viewer's language. `undefined` leaves the choice to the file (the original
 * language is unknown, or no track is in the wanted language). Never a Night Mode entry nor a
 * commentary; the file's default track first.
 */
export function defaultAudioTrackId(
  tracks: readonly AudioTrack[],
  prefs: { preferOriginalAudio: boolean; originalLanguage?: string; viewer?: string },
): string | undefined {
  const wanted = prefs.preferOriginalAudio ? baseLanguage(prefs.originalLanguage) : prefs.viewer;
  const candidates = tracks.filter(
    (t) => !t.nightMode && !COMMENTARY.test(t.title) && sameLanguage(t.languageCode, wanted),
  );
  return (candidates.find((t) => t.isDefault) ?? candidates[0])?.id;
}

/**
 * The subtitle track to start with, `'off'` for none.
 * - On (`autoSubtitles`): the sound is in another language than the viewer's → a full track in
 *   the viewer's language (else the file's default one); the sound is in the viewer's language →
 *   only forced subtitles in it (foreign lines).
 * - Off: only forced subtitles in the sound's language, which belong to the film.
 * The sound's language unknown: the file's default track, as before.
 */
export function defaultSubtitleTrackId(
  tracks: readonly SubtitleTrack[],
  prefs: { autoSubtitles: boolean; audioLanguage?: string; viewer?: string },
): string {
  const audio = baseLanguage(prefs.audioLanguage);
  const forcedIn = (language: string | undefined) =>
    tracks.find((t) => t.isForced && sameLanguage(t.languageCode, language))?.id;
  const fileDefault = () => tracks.find((t) => t.isDefault)?.id ?? 'off';
  if (!prefs.autoSubtitles) return forcedIn(audio) ?? 'off';
  if (audio === undefined) return fileDefault();
  if (audio === prefs.viewer) return forcedIn(audio) ?? 'off';
  const full = tracks.filter((t) => !t.isForced && sameLanguage(t.languageCode, prefs.viewer));
  return (full.find((t) => t.isDefault) ?? full[0])?.id ?? fileDefault();
}

/**
 * The tracks to switch to once the ones last picked in the series are known (CAR-111):
 * `undefined` keeps the current choice. A track named in the address or picked by hand stays
 * (`keep`), and so does a remembered one the file does not have. With a remembered sound but no
 * remembered subtitles, the subtitles are chosen again for that sound (CAR-353): they were
 * chosen for the sound the episode started with.
 */
export function tracksAfterRemembered(
  audioTracks: readonly AudioTrack[],
  subtitleTracks: readonly SubtitleTrack[],
  remembered: { audioTrackId: string | null; subtitleTrackId: string | null },
  keep: { audio: boolean; sub: boolean },
  prefs: { autoSubtitles: boolean; viewer?: string },
): { audioId?: string; subId?: string } {
  const audio = keep.audio ? undefined : audioTracks.find((a) => a.id === remembered.audioTrackId);
  if (keep.sub) return { audioId: audio?.id, subId: undefined };
  const sub = remembered.subtitleTrackId;
  if (sub && (sub === 'off' || subtitleTracks.some((t) => t.id === sub))) {
    return { audioId: audio?.id, subId: sub };
  }
  if (!audio) return { audioId: undefined, subId: undefined };
  return {
    audioId: audio.id,
    subId: defaultSubtitleTrackId(subtitleTracks, {
      autoSubtitles: prefs.autoSubtitles,
      audioLanguage: audio.languageCode,
      viewer: prefs.viewer,
    }),
  };
}
