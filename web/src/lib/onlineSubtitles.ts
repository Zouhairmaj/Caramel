import { ApiHttpError, apiErrorMessage } from '@/api/client';
import type { OnlineSubtitleCandidate } from '@/api/types';

/** Languages offered by « + Add a language »: the most subtitled ones, as ISO 639-1 codes. */
export const SUBTITLE_LANGUAGE_CHOICES = [
  'en',
  'fr',
  'es',
  'de',
  'it',
  'pt',
  'nl',
  'sv',
  'da',
  'no',
  'fi',
  'pl',
  'cs',
  'hu',
  'ro',
  'el',
  'tr',
  'ru',
  'uk',
  'ar',
  'he',
  'fa',
  'hi',
  'zh',
  'ja',
  'ko',
  'th',
  'vi',
  'id',
] as const;

/** `fr` → `French`, in English like the rest of the app; the code itself when unknown. */
export function languageName(code: string): string {
  try {
    return new Intl.DisplayNames(['en'], { type: 'language' }).of(code) ?? code.toUpperCase();
  } catch {
    return code.toUpperCase();
  }
}

/**
 * The language searched first: the browser's own (`fr-FR` → `fr`), else English. The viewer
 * can add others from the dialog.
 */
export function defaultSubtitleLanguage(browserLanguages: readonly string[]): string {
  for (const tag of browserLanguages) {
    const code = tag.split('-')[0]?.toLowerCase();
    if (code && /^[a-z]{2}$/.test(code)) return code;
  }
  return 'en';
}

/** What the dialog shows after a failed download. */
export type DownloadFailure =
  | { kind: 'limit'; provider: OnlineSubtitleCandidate['provider'] }
  | { kind: 'other'; message: string };

/** Reads the server's answer: a spent daily quota (`download_limit`) or anything else. */
export function downloadFailure(
  err: unknown,
  provider: OnlineSubtitleCandidate['provider'],
): DownloadFailure {
  if (err instanceof ApiHttpError && err.status === 429) {
    const body = err.message.replace(/^API \d+: /, '');
    try {
      if ((JSON.parse(body) as { code?: unknown }).code === 'download_limit') {
        return { kind: 'limit', provider };
      }
    } catch {
      // Not JSON: a plain error below.
    }
  }
  return { kind: 'other', message: apiErrorMessage(err, 'The subtitle could not be downloaded.') };
}

export function providerName(provider: OnlineSubtitleCandidate['provider']): string {
  return provider === 'opensubtitles' ? 'OpenSubtitles' : 'SubDL';
}

/** `12480` → `12,480 downloads`; `1` → `1 download`; nothing when the service gives no count. */
export function downloadsLabel(downloads: number | null): string | undefined {
  if (downloads == null) return undefined;
  return `${downloads.toLocaleString('en-US')} ${downloads === 1 ? 'download' : 'downloads'}`;
}

/** The footer count after a download: `4 downloads left today`. */
export function remainingLabel(remaining: number | null | undefined): string | undefined {
  if (remaining == null || remaining < 0) return undefined;
  return `${remaining} ${remaining === 1 ? 'download' : 'downloads'} left today`;
}
