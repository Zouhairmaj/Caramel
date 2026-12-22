/**
 * Outside services the server may contact, from its settings (CAR-371). Caramel sends no
 * telemetry, but it is not silent: posters and details come from TMDB, skip times can come
 * from TheIntroDB, subtitles from OpenSubtitles and SubDL, and the Mac/Windows app asks caramel.video for new versions (GitHub if
 * the site is down) and downloads them from GitHub.
 */
export interface OutboundSettings {
  /** `metadataSettings.tmdbEnabled` (older servers: always on). */
  tmdbEnabled?: boolean;
  /** `metadataSettings.tmdbKeySource`: no key means no TMDB request. */
  tmdbKeySource?: string;
  /** `metadataSettings.onlineSkipTimes`. */
  onlineSkipTimes?: boolean;
  /**
   * `updateSettings.available`: only the Mac/Windows app checks for updates. Unknown while
   * the update settings load or when they could not be read.
   */
  appUpdates?: boolean;
  /** `useMissingSubtitles().providers`: the subtitle services this server has a key for. */
  openSubtitles?: boolean;
  subDl?: boolean;
}

const TMDB_KEYS = new Set(['own', 'builtIn', 'environment']);

/**
 * The services contacted with these settings, in a fixed order, or `null` when the settings
 * are not known yet or could not be read (only an admin can read them): a missing setting
 * must not read as a service that is never contacted.
 */
export function outboundServices(settings: OutboundSettings): string[] | null {
  if (
    settings.tmdbKeySource === undefined ||
    settings.appUpdates === undefined ||
    settings.openSubtitles === undefined ||
    settings.subDl === undefined
  ) {
    return null;
  }
  const services: string[] = [];
  if (settings.tmdbEnabled !== false && TMDB_KEYS.has(settings.tmdbKeySource)) {
    services.push('TMDB');
  }
  if (settings.onlineSkipTimes) services.push('TheIntroDB');
  if (settings.openSubtitles) services.push('OpenSubtitles');
  if (settings.subDl) services.push('SubDL');
  if (settings.appUpdates) services.push('caramel.video', 'GitHub');
  return services;
}

const PURPOSE: Record<string, string> = {
  TMDB: 'TMDB (posters, details)',
  TheIntroDB: 'TheIntroDB (skip times)',
  OpenSubtitles: 'OpenSubtitles (subtitle search)',
  SubDL: 'SubDL (subtitle search)',
  'caramel.video': 'caramel.video (update check)',
  GitHub: 'GitHub (app updates)',
};

/** One line for Settings › About, or `null` when the services are unknown. */
export function describeOutbound(services: string[] | null): string | null {
  if (services === null) return null;
  if (services.length === 0) return 'Contacts no outside service.';
  return `Contacts only ${services.map((s) => PURPOSE[s] ?? s).join(', ')}.`;
}
