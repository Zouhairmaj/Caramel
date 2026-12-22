import {
  AlertCircle,
  Check,
  Database,
  Eye,
  EyeOff,
  Folder,
  Activity,
  Info,
  KeyRound,
  Library,
  Paintbrush,
  PlayCircle,
  Plus,
  RefreshCw,
  Subtitles,
  Trash2,
  User,
  Users,
  X,
} from 'lucide-react';
import { useEffect, useState } from 'react';
import { useRouterState, useSearch } from '@tanstack/react-router';
import {
  playbackPreferences,
  useAddLibrary,
  useMissingSubtitles,
  useLibraries,
  useMediaList,
  useMetadataSettings,
  useRemoveLibrary,
  useScanLibrary,
  useServerStatus,
  useSession,
  useSetMetadataLanguage,
  useSetOnlineSkipTimes,
  useSetReceiveBetaUpdates,
  useSetTmdbEnabled,
  useUpdateMetadataSettings,
  useUpdatePlaybackPreferences,
  useUpdateSettings,
} from '@/api/queries';
import type { MediaType } from '@/api/types';
import { ChangePasswordCard, UsersPanel } from '@/components/UsersPanel';
import { QuickConnectCard } from '@/components/QuickConnectCard';
import { describeOutbound, outboundServices } from '@/lib/outbound';
import { readAutoSkipIntro, writeAutoSkipIntro } from '@/lib/skipSegments';
import { AlertCard } from '@/components/AlertCard';
import { CaramelIcon } from '@/components/BrandMarks';
import { FolderPicker, useBrowseFolder } from '@/components/FolderPicker';
import { ActiveStreamsPanel, useStreamCount } from '@/components/ActiveStreamsPanel';
import { HardwareCard } from '@/components/HardwareCard';
import { ListCacheCard } from '@/components/ListCacheCard';
import { OnlineSubtitlesCard } from '@/components/OnlineSubtitlesCard';
import { ToggleSwitch } from '@/components/ToggleSwitch';
import { formatRam, orDash } from '@/lib/playbackStats';
import { NetworkAddressesCard } from '@/components/NetworkAddressesCard';

type SettingsTab =
  | 'library'
  | 'metadata'
  | 'playback'
  | 'subtitles'
  | 'appearance'
  | 'streams'
  | 'users'
  | 'account'
  | 'about';

/** Languages offered for titles and descriptions (TMDB language codes). */
const METADATA_LANGUAGES: { code: string; label: string }[] = [
  { code: 'en-US', label: 'English' },
  { code: 'fr-FR', label: 'French' },
  { code: 'es-ES', label: 'Spanish' },
  { code: 'de-DE', label: 'German' },
  { code: 'it-IT', label: 'Italian' },
  { code: 'pt-BR', label: 'Portuguese (Brazil)' },
  { code: 'pt-PT', label: 'Portuguese (Portugal)' },
  { code: 'nl-NL', label: 'Dutch' },
  { code: 'ja-JP', label: 'Japanese' },
  { code: 'ar-SA', label: 'Arabic' },
];

export function SettingsPage() {
  const { data: libraries = [] } = useLibraries();
  const { data: media = [] } = useMediaList();
  const { data: status } = useServerStatus();
  const { data: session, isPending: sessionPending } = useSession();
  // Members only see their own settings: libraries, metadata and profiles are admin work
  // (the server refuses it anyway). Nothing admin-only shows until the session is known.
  // The offline preview signs in as admin.
  const isAdmin = !sessionPending && session?.role === 'admin';
  const { data: metadataSettings } = useMetadataSettings(isAdmin);

  const addLibrary = useAddLibrary();
  const scanLibrary = useScanLibrary();
  const removeLibrary = useRemoveLibrary();
  const updateMetadataSettings = useUpdateMetadataSettings();
  const setOnlineSkipTimes = useSetOnlineSkipTimes();
  const setTmdbEnabled = useSetTmdbEnabled();
  const setMetadataLanguage = useSetMetadataLanguage();
  // « Receive Beta Updates » (CAR-209): only the Mac/Windows app updates itself.
  const { data: updateSettings } = useUpdateSettings(isAdmin);
  const { data: onlineSubtitles } = useMissingSubtitles(isAdmin);
  const setReceiveBetaUpdates = useSetReceiveBetaUpdates();

  const search = useSearch({ strict: false }) as { tab?: 'account'; code?: string };
  const [selectedTab, setSelectedTab] = useState<SettingsTab | null>(
    search.tab === 'account' ? 'account' : null,
  );
  // The account menu's « Quick Connect » and a `?code=` link open the Account pane, even
  // from another pane (a new code is a new link, and each menu click carries a new
  // `quickConnectAt`, so it runs again on the same URL).
  const linkedCode = search.code;
  const quickConnectAt = useRouterState({
    select: (s) => s.location.state.quickConnectAt,
  });
  useEffect(() => {
    if (search.tab === 'account') setSelectedTab('account');
  }, [search.tab, linkedCode, quickConnectAt]);
  const adminOnlyTabs: SettingsTab[] = ['library', 'metadata', 'streams', 'users'];
  // `null` while the session loads: show no pane rather than one the user may not be allowed.
  const activeTab: SettingsTab | null = sessionPending
    ? null
    : selectedTab && (isAdmin || !adminOnlyTabs.includes(selectedTab))
      ? selectedTab
      : isAdmin
        ? 'library'
        : 'account';
  const setActiveTab = setSelectedTab;
  const [scanningId, setScanningId] = useState<string | null>(null);

  // Add folder modal state
  const [addFolderOpen, setAddFolderOpen] = useState(false);
  const [folderName, setFolderName] = useState('');
  const [folderType, setFolderType] = useState<MediaType>('movie');
  const [folderPath, setFolderPath] = useState('/Volumes/Media/4K Movies');
  const folderBrowse = useBrowseFolder(setFolderPath);

  // Library toggles
  const [watchFolders, setWatchFolders] = useState(true);
  const [separateSeasons, setSeparateSeasons] = useState(false);

  // Metadata / TMDB state
  const [tmdbKey, setTmdbKey] = useState('');
  const [showTmdbKey, setShowTmdbKey] = useState(false);
  const [tmdbSaved, setTmdbSaved] = useState(false);
  const [tmdbError, setTmdbError] = useState<string | null>(null);
  const [ageRating, setAgeRating] = useState('United States');
  const [showOriginalTitles, setShowOriginalTitles] = useState(false);
  const [useLocalArtwork, setUseLocalArtwork] = useState(true);
  const [downloadCastPhotos, setDownloadCastPhotos] = useState(true);
  const [artworkQuality, setArtworkQuality] = useState<'Standard' | 'High' | 'Original'>('High');

  // Playback / Subtitles / Appearance toggles
  // Kept per account on the server (CAR-313), read by the web player.
  const { preferDirectPlay, preferOriginalAudio, autoSubtitles } = playbackPreferences(session);
  const updatePlaybackPreferences = useUpdatePlaybackPreferences();
  const setPreferDirectPlay = (enabled: boolean) =>
    updatePlaybackPreferences.mutate({ preferDirectPlay: enabled });
  const setPreferOriginalAudio = (enabled: boolean) =>
    updatePlaybackPreferences.mutate({ preferOriginalAudio: enabled });
  const setAutoSubtitles = (enabled: boolean) =>
    updatePlaybackPreferences.mutate({ autoSubtitles: enabled });
  const [skipIntroAuto, setSkipIntroAutoState] = useState(readAutoSkipIntro);
  const setSkipIntroAuto = (enabled: boolean) => {
    writeAutoSkipIntro(enabled);
    setSkipIntroAutoState(enabled);
  };
  const onlineSkipTimes = metadataSettings?.onlineSkipTimes ?? false;

  const tmdbConfigured = metadataSettings?.tmdbConfigured ?? false;
  // Older servers don't say where the key comes from: a configured key was always the user's own.
  const tmdbKeySource =
    metadataSettings?.tmdbKeySource ?? (tmdbConfigured ? 'own' : 'none');
  const tmdbBadge =
    tmdbKeySource === 'own'
      ? 'Your Key'
      : tmdbKeySource === 'builtIn'
        ? 'Built-in Key'
        : tmdbKeySource === 'environment'
          ? 'Key Configured'
          : tmdbKeySource === 'disabled'
            ? 'Turned Off'
            : 'Needs Key';
  // Older servers cannot turn TMDB off: it is always on there.
  const tmdbEnabled = metadataSettings?.tmdbEnabled ?? true;
  const tmdbLockedOff = metadataSettings?.tmdbDisabledByEnvironment ?? false;
  const canToggleTmdb = metadataSettings?.tmdbEnabled !== undefined && !tmdbLockedOff;
  // What the server really contacts (CAR-371): no telemetry, but not zero requests.
  const outboundLine = describeOutbound(
    outboundServices({
      tmdbEnabled,
      tmdbKeySource: metadataSettings ? tmdbKeySource : undefined,
      onlineSkipTimes,
      // Unknown until read: never « Contacts no outside service » by default (CAR-373).
      appUpdates: updateSettings?.available,
      openSubtitles: onlineSubtitles?.providers.openSubtitles,
      subDl: onlineSubtitles?.providers.subDl,
    }),
  );
  // Older servers always fetch English: the menu is then shown but cannot change.
  const metaLang = metadataSettings?.metadataLanguage ?? 'en-US';
  const canChooseLanguage = metadataSettings?.metadataLanguage !== undefined && tmdbEnabled;
  const languageChoices = METADATA_LANGUAGES.some((l) => l.code === metaLang)
    ? METADATA_LANGUAGES
    : [...METADATA_LANGUAGES, { code: metaLang, label: metaLang }];

  const handleClearTmdb = async () => {
    setTmdbError(null);
    setTmdbSaved(false);
    try {
      await updateMetadataSettings.mutateAsync('');
      setTmdbKey('');
      setTmdbSaved(true);
      window.setTimeout(() => setTmdbSaved(false), 2400);
    } catch (err) {
      setTmdbError(err instanceof Error ? err.message : 'Failed to remove TMDB API key');
    }
  };

  const handleSaveTmdb = async (e: React.FormEvent) => {
    e.preventDefault();
    // Removing the key has its own button: a blank save must not delete it by surprise.
    if (!tmdbKey.trim()) return;
    setTmdbError(null);
    setTmdbSaved(false);
    try {
      await updateMetadataSettings.mutateAsync(tmdbKey);
      setTmdbKey('');
      setTmdbSaved(true);
      window.setTimeout(() => setTmdbSaved(false), 2400);
    } catch (err) {
      setTmdbError(err instanceof Error ? err.message : 'Failed to save TMDB API key');
    }
  };

  const handleAddFolder = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!folderPath.trim()) return;
    await addLibrary.mutateAsync({
      name: folderName.trim() || (folderType === 'movie' ? 'Movies' : 'Series'),
      type: folderType,
      path: folderPath.trim(),
    });
    setFolderName('');
    setFolderPath('');
    setAddFolderOpen(false);
  };

  const handleScan = async (id: string) => {
    setScanningId(id);
    try {
      await scanLibrary.mutateAsync(id);
    } finally {
      setScanningId(null);
    }
  };

  const accountName = session?.display_name || session?.username || status?.account.username || '';

  const streamCount = useStreamCount(isAdmin, activeTab === 'streams');

  const movieCount = media.filter((m) => m.type === 'movie').length;
  const showCount = media.filter((m) => m.type === 'show').length;

  const primaryTabs = (
    [
      { id: 'library', label: 'Library', icon: Library },
      { id: 'metadata', label: 'Metadata', icon: Database },
      { id: 'playback', label: 'Playback', icon: PlayCircle },
      { id: 'subtitles', label: 'Subtitles & Audio', icon: Subtitles },
      { id: 'appearance', label: 'Appearance', icon: Paintbrush },
      { id: 'streams', label: 'Active Streams', icon: Activity },
    ] as { id: SettingsTab; label: string; icon: typeof Library }[]
  ).filter((tab) => isAdmin || !adminOnlyTabs.includes(tab.id));

  const secondaryTabs = (
    [
      { id: 'users', label: 'Users & Family', icon: Users },
      { id: 'account', label: 'Account', icon: User },
      { id: 'about', label: 'About Caramel', icon: Info },
    ] as { id: SettingsTab; label: string; icon: typeof User }[]
  ).filter((tab) => isAdmin || !adminOnlyTabs.includes(tab.id));

  return (
    <div className="min-h-screen bg-[#141110] pt-[96px] md:pt-[104px] pb-24">
      <div className="mx-auto w-full max-w-[1440px] px-4 md:px-12">
        <h1 className="text-[32px] leading-tight font-bold tracking-[-0.8px] text-white">
          Settings
        </h1>

        <div className="mt-7 grid grid-cols-1 items-start gap-10 lg:grid-cols-[232px_minmax(0,1fr)]">
          {/* Left Navigation Sidebar — exact Kite 5.1 / 5.2 */}
          <aside className="flex flex-col gap-1">
            {primaryTabs.map((tab) => {
              const Icon = tab.icon;
              const active = activeTab === tab.id;
              return (
                <button
                  key={tab.id}
                  type="button"
                  onClick={() => setActiveTab(tab.id)}
                  className={`flex h-10 items-center gap-3 rounded-[10px] px-3.5 text-[14px] transition ${
                    active
                      ? 'bg-white/[0.1] font-semibold text-white'
                      : 'font-medium text-white/62 hover:bg-white/[0.05] hover:text-white'
                  }`}
                >
                  <Icon
                    className={`h-[17px] w-[17px] ${active ? 'text-[#F0854C]' : 'text-white/55'}`}
                    strokeWidth={1.9}
                  />
                  <span>{tab.label}</span>
                  {tab.id === 'streams' && streamCount > 0 && (
                    <span
                      aria-label={`${streamCount} playing`}
                      className="ml-auto flex h-[18px] min-w-[18px] items-center justify-center rounded-full bg-[#E25B13] px-1.5 text-[11px] font-semibold tabular-nums text-white"
                    >
                      {streamCount > 99 ? '99+' : streamCount}
                    </span>
                  )}
                </button>
              );
            })}

            <div className="my-3 h-px bg-white/[0.08]" />

            {secondaryTabs.map((tab) => {
              const Icon = tab.icon;
              const active = activeTab === tab.id;
              return (
                <button
                  key={tab.id}
                  type="button"
                  onClick={() => setActiveTab(tab.id)}
                  className={`flex h-10 items-center gap-3 rounded-[10px] px-3.5 text-[14px] transition ${
                    active
                      ? 'bg-white/[0.1] font-semibold text-white'
                      : 'font-medium text-white/62 hover:bg-white/[0.05] hover:text-white'
                  }`}
                >
                  <Icon
                    className={`h-[17px] w-[17px] ${active ? 'text-[#F0854C]' : 'text-white/55'}`}
                    strokeWidth={1.9}
                  />
                  <span>{tab.label}</span>
                </button>
              );
            })}
          </aside>

          {/* Right Content Pane */}
          <div className="min-w-0">
            {/* 5.1 LIBRARY */}
            {activeTab === 'library' && (
              <div className="space-y-5">
                <div className="flex flex-wrap items-center justify-between gap-4">
                  <div>
                    <h2 className="text-[22px] font-semibold tracking-[-0.3px] text-white">
                      Library
                    </h2>
                    <p className="mt-1 text-[13px] text-white/50">
                      Choose the folders where Caramel finds your movies and series.
                    </p>
                  </div>

                  <div className="flex items-center gap-3.5">
                    <span className="text-[12px] text-white/42">Last scan 12 min ago</span>
                    <button
                      type="button"
                      onClick={() => {
                        if (libraries[0]) void handleScan(libraries[0].id);
                      }}
                      className="flex h-[36px] items-center gap-2 rounded-[18px] border border-white/14 bg-white/[0.04] px-4 text-[13px] font-medium text-white transition hover:bg-white/[0.09]"
                    >
                      <RefreshCw
                        className={`h-3.5 w-3.5 ${scanningId ? 'animate-spin text-[#F0854C]' : 'text-white/70'}`}
                      />
                      <span>Scan Library</span>
                    </button>
                  </div>
                </div>

                {/* Media Folders Card */}
                <div className="kite-settings-card overflow-hidden">
                  <div className="flex flex-wrap items-center justify-between gap-4 border-b border-white/[0.07] px-5 py-4">
                    <div className="flex items-center gap-3.5">
                      <span className="flex h-10 w-10 items-center justify-center rounded-[10px] bg-[#E25B13]/[0.12] text-[#F0854C]">
                        <Folder className="h-[18px] w-[18px]" />
                      </span>
                      <div>
                        <p className="text-[16px] font-semibold text-white">Media Folders</p>
                        <p className="text-[12.5px] text-white/48">
                          Caramel sorts movies and series automatically · {movieCount} movies ·{' '}
                          {showCount} series
                        </p>
                      </div>
                    </div>

                    <button
                      type="button"
                      onClick={() => setAddFolderOpen(true)}
                      className="flex h-9 items-center gap-1.5 rounded-[18px] bg-white px-4 text-[13px] font-semibold text-[#141110] transition hover:bg-white/90"
                    >
                      <Plus className="h-4 w-4" strokeWidth={2.4} />
                      <span>Add Folder</span>
                    </button>
                  </div>

                  <div className="divide-y divide-white/[0.07]">
                    {libraries.map((lib) => {
                      const isScanning = scanningId === lib.id || lib.isScanning;
                      return (
                        <div
                          key={lib.id}
                          className="flex flex-wrap items-center justify-between gap-4 px-5 py-4"
                        >
                          <div className="flex min-w-0 items-center gap-3.5">
                            <Folder className="h-[18px] w-[18px] shrink-0 text-white/48" />
                            <div className="min-w-0">
                              <p className="truncate font-mono text-[14px] font-medium text-white">
                                {lib.path}
                              </p>
                              <p className="mt-0.5 text-[12px] text-white/45">
                                {lib.itemCount} {lib.type === 'show' ? 'series' : 'movies'} ·{' '}
                                {lib.lastScannedAt}
                              </p>
                            </div>
                          </div>

                          <div className="flex items-center gap-3">
                            {isScanning ? (
                              <div className="flex flex-col items-end gap-1">
                                <span className="text-[12px] font-medium text-[#F0854C]">
                                  Scanning…
                                </span>
                                <div className="h-[3px] w-[110px] overflow-hidden rounded-[2px] bg-white/15">
                                  <div className="h-full w-2/3 rounded-[2px] bg-[#E25B13]" />
                                </div>
                              </div>
                            ) : (
                              <span className="inline-flex items-center gap-1.5 text-[12px] text-white/65">
                                <span className="h-2 w-2 rounded-full bg-[#5BC883]" />
                                Up to date
                              </span>
                            )}

                            <button
                              type="button"
                              onClick={() => void handleScan(lib.id)}
                              aria-label={`Scan ${lib.name}`}
                              className="flex h-8 w-8 items-center justify-center rounded-full text-white/50 transition hover:bg-white/10 hover:text-white"
                            >
                              <RefreshCw className="h-3.5 w-3.5" />
                            </button>

                            <button
                              type="button"
                              onClick={() => removeLibrary.mutate(lib.id)}
                              aria-label={`Remove ${lib.name}`}
                              className="flex h-8 w-8 items-center justify-center rounded-full text-white/45 transition hover:bg-[#FF6B5E]/15 hover:text-[#FF6B5E]"
                            >
                              <Trash2 className="h-3.5 w-3.5" />
                            </button>
                          </div>
                        </div>
                      );
                    })}
                  </div>
                </div>

                {/* Watch Options Card */}
                <div className="kite-settings-card divide-y divide-white/[0.07]">
                  <div className="flex items-center justify-between gap-4 px-5 py-4">
                    <div>
                      <p className="text-[14px] font-medium text-white">
                        Watch folders for changes
                      </p>
                      <p className="mt-0.5 text-[12.5px] text-white/45">
                        New files show up automatically.
                      </p>
                    </div>
                    <ToggleSwitch
                      checked={watchFolders}
                      onChange={setWatchFolders}
                      label="Watch folders for changes"
                    />
                  </div>

                  <div className="flex items-center justify-between gap-4 px-5 py-4">
                    <div>
                      <p className="text-[14px] font-medium text-white">
                        Separate seasons into folders
                      </p>
                      <p className="mt-0.5 text-[12.5px] text-white/45">
                        Match episodes using &ldquo;Season 01&rdquo; folders instead of file names.
                      </p>
                    </div>
                    <ToggleSwitch
                      checked={separateSeasons}
                      onChange={setSeparateSeasons}
                      label="Separate seasons into folders"
                    />
                  </div>
                </div>
              </div>
            )}

            {/* 5.2 METADATA (including TMDB API Key section) */}
            {activeTab === 'metadata' && (
              <div className="space-y-6">
                <div className="flex flex-wrap items-center justify-between gap-4">
                  <div>
                    <h2 className="text-[22px] font-semibold tracking-[-0.3px] text-white">
                      Metadata
                    </h2>
                    <p className="mt-1 text-[13px] text-white/50">
                      Where Caramel gets posters, descriptions and cast for your titles.
                    </p>
                  </div>

                  <button
                    type="button"
                    className="flex h-[36px] items-center gap-2 rounded-[18px] border border-white/14 bg-white/[0.04] px-4 text-[13px] font-medium text-white transition hover:bg-white/[0.09]"
                  >
                    <RefreshCw className="h-3.5 w-3.5 text-white/70" />
                    <span>Refresh All Metadata</span>
                  </button>
                </div>

                {/* Unmatched Files Banner (exact Kite 5.2) */}
                <div className="flex flex-wrap items-center justify-between gap-4 rounded-[16px] border border-[#E25B13]/25 bg-[#E25B13]/[0.06] px-5 py-4">
                  <div className="flex items-center gap-3.5">
                    <span className="flex h-10 w-10 items-center justify-center rounded-[10px] bg-[#E25B13]/15 text-[#F0854C]">
                      <AlertCircle className="h-5 w-5" />
                    </span>
                    <div>
                      <p className="text-[15px] font-semibold text-white">
                        TMDB Metadata Enrichment
                      </p>
                      <p className="text-[12.5px] text-white/55">
                        {tmdbKeySource === 'disabled'
                          ? 'TMDB is turned off. Caramel does not contact TMDB and only uses the .nfo files and pictures next to your films.'
                          : tmdbKeySource === 'none'
                          ? 'Add a TMDB API key to fetch posters, backdrops and cast photos automatically.'
                          : tmdbKeySource === 'builtIn'
                            ? "Posters, backdrops and cast photos come from TMDB with Caramel's built-in key. Nothing to set up."
                            : tmdbKeySource === 'environment'
                              ? "Posters, backdrops and cast photos come from TMDB with the key set in the server's environment."
                              : 'Posters, backdrops and cast photos come from TMDB with your own key.'}
                      </p>
                    </div>
                  </div>
                  <span
                    className={`rounded-full px-3 py-1 text-[12px] font-semibold ${
                      tmdbConfigured
                        ? 'bg-[#5BC883]/15 text-[#5BC883]'
                        : tmdbKeySource === 'disabled'
                          ? 'bg-white/[0.08] text-white/70'
                          : 'bg-[#E25B13] text-white'
                    }`}
                  >
                    {tmdbBadge}
                  </span>
                </div>

                {/* TMDB API Key Configuration */}
                <div>
                  <p className="mb-2.5 text-[12px] font-medium text-white/45">Provider</p>
                  <div className="kite-settings-card divide-y divide-white/[0.07]">
                    <form onSubmit={handleSaveTmdb} className="px-5 py-4">
                      <div className="flex flex-wrap items-center justify-between gap-4">
                        <div className="flex items-center gap-2.5">
                          <KeyRound className="h-4 w-4 text-[#F0854C]" />
                          <div>
                            <p className="text-[14px] font-medium text-white">
                              Use your own TMDB key
                            </p>
                            <p className="text-[12px] text-white/45">
                              {tmdbKeySource === 'none'
                                ? 'Used locally by your Caramel server to query themoviedb.org.'
                                : "Optional. Your key takes priority over Caramel's built-in key."}
                            </p>
                          </div>
                        </div>
                        {tmdbSaved && (
                          <span className="inline-flex items-center gap-1 text-[12px] font-medium text-[#5BC883]">
                            <Check className="h-3.5 w-3.5" /> Saved
                          </span>
                        )}
                      </div>

                      <div className="mt-3 flex flex-wrap items-center gap-2.5">
                        <div className="relative flex h-10 min-w-[260px] flex-1 items-center rounded-[10px] border border-white/10 bg-white/[0.05] px-3.5 focus-within:border-[#E25B13]/60">
                          <input
                            type={showTmdbKey ? 'text' : 'password'}
                            value={tmdbKey}
                            onChange={(e) => setTmdbKey(e.target.value)}
                            placeholder={
                              tmdbKeySource === 'own'
                                ? 'Your key is in use. Enter a new key to replace it'
                                : 'TMDB API key (v3), optional'
                            }
                            className="w-full bg-transparent pr-8 font-mono text-[12.5px] text-white placeholder:text-white/28"
                          />
                          <button
                            type="button"
                            onClick={() => setShowTmdbKey((v) => !v)}
                            aria-label="Toggle TMDB key visibility"
                            className="absolute right-3 text-white/40 hover:text-white/80"
                          >
                            {showTmdbKey ? (
                              <Eye className="h-4 w-4" />
                            ) : (
                              <EyeOff className="h-4 w-4" />
                            )}
                          </button>
                        </div>
                        <button
                          type="submit"
                          disabled={updateMetadataSettings.isPending || !tmdbKey.trim()}
                          className="h-10 rounded-[20px] bg-white px-5 text-[13px] font-semibold text-[#141110] transition hover:bg-white/90 disabled:opacity-60"
                        >
                          {updateMetadataSettings.isPending ? 'Saving…' : 'Save Key'}
                        </button>
                        {tmdbKeySource === 'own' && (
                          <button
                            type="button"
                            onClick={handleClearTmdb}
                            disabled={updateMetadataSettings.isPending}
                            className="h-10 rounded-[20px] border border-white/14 bg-white/[0.04] px-4 text-[13px] font-medium text-white transition hover:bg-white/[0.09] disabled:opacity-60"
                          >
                            Remove my key
                          </button>
                        )}
                      </div>
                      {tmdbError && (
                        <AlertCard icon={KeyRound} title="TMDB key not saved" className="mt-3">
                          {tmdbError}
                        </AlertCard>
                      )}
                    </form>

                    <div className="flex items-center justify-between gap-4 px-5 py-4">
                      <div>
                        <p className="text-[14px] font-medium text-white">
                          Get posters and details from TMDB
                        </p>
                        <p className="mt-0.5 text-[12.5px] text-white/45">
                          {tmdbLockedOff
                            ? 'Turned off on the server (CARAMEL_TMDB_DISABLED). Only the .nfo files and pictures next to your films are used.'
                            : 'Posters, descriptions, cast and ratings. Turn off and Caramel never contacts TMDB: only the .nfo files and pictures next to your films are used. Skip-intro lookups have their own switch below.'}
                        </p>
                        {setTmdbEnabled.isError && (
                          <AlertCard icon={AlertCircle} title="Setting not changed" className="mt-2">
                            The server didn’t answer. Try again.
                          </AlertCard>
                        )}
                      </div>
                      {canToggleTmdb ? (
                        <ToggleSwitch
                          checked={tmdbEnabled}
                          onChange={(enabled) => setTmdbEnabled.mutate(enabled)}
                          label="Get posters and details from TMDB"
                        />
                      ) : (
                        <span className="rounded-[9px] border border-white/12 bg-white/[0.06] px-3.5 py-1.5 text-[13px] font-medium text-white">
                          {tmdbLockedOff ? 'Off' : 'TMDB'}
                        </span>
                      )}
                    </div>

                    <div className="flex items-center justify-between gap-4 px-5 py-4">
                      <div>
                        <p className="text-[14px] font-medium text-white">Language</p>
                        <p className="mt-0.5 text-[12.5px] text-white/45">
                          Titles and descriptions are shown in this language when available.
                          Changing it updates your library in the background.
                        </p>
                        {setMetadataLanguage.isError && (
                          <AlertCard icon={AlertCircle} title="Language not changed" className="mt-2">
                            The server didn’t answer. Try again.
                          </AlertCard>
                        )}
                      </div>
                      <select
                        value={metaLang}
                        onChange={(e) => setMetadataLanguage.mutate(e.target.value)}
                        disabled={!canChooseLanguage || setMetadataLanguage.isPending}
                        aria-label="Language of titles and descriptions"
                        className="rounded-[9px] border border-white/12 bg-white/[0.06] px-3.5 py-1.5 text-[13px] font-medium text-white disabled:opacity-60"
                      >
                        {languageChoices.map((l) => (
                          <option key={l.code} value={l.code} className="bg-[#1E1916]">
                            {l.label}
                          </option>
                        ))}
                      </select>
                    </div>

                    <div className="flex items-center justify-between gap-4 px-5 py-4">
                      <div>
                        <p className="text-[14px] font-medium text-white">Age ratings</p>
                        <p className="mt-0.5 text-[12.5px] text-white/45">
                          Which country&rsquo;s ratings to show, like PG-13 or 12.
                        </p>
                      </div>
                      <select
                        value={ageRating}
                        onChange={(e) => setAgeRating(e.target.value)}
                        className="rounded-[9px] border border-white/12 bg-white/[0.06] px-3.5 py-1.5 text-[13px] font-medium text-white"
                      >
                        <option value="United States" className="bg-[#1E1916]">
                          United States
                        </option>
                        <option value="France" className="bg-[#1E1916]">
                          France
                        </option>
                        <option value="United Kingdom" className="bg-[#1E1916]">
                          United Kingdom
                        </option>
                      </select>
                    </div>

                    <div className="flex items-center justify-between gap-4 px-5 py-4">
                      <div>
                        <p className="text-[14px] font-medium text-white">Show original titles</p>
                        <p className="mt-0.5 text-[12.5px] text-white/45">
                          &ldquo;Sen to Chihiro&rdquo; instead of &ldquo;Spirited Away&rdquo;.
                        </p>
                      </div>
                      <ToggleSwitch
                        checked={showOriginalTitles}
                        onChange={setShowOriginalTitles}
                        label="Show original titles"
                      />
                    </div>
                  </div>
                </div>

                {/* Artwork Card */}
                <div>
                  <p className="mb-2.5 text-[12px] font-medium text-white/45">Artwork</p>
                  <div className="kite-settings-card divide-y divide-white/[0.07]">
                    <div className="flex items-center justify-between gap-4 px-5 py-4">
                      <div>
                        <p className="text-[14px] font-medium text-white">
                          Use artwork from my folders
                        </p>
                        <p className="mt-0.5 text-[12.5px] text-white/45">
                          poster.jpg and fanart.jpg next to a file replace downloaded artwork.
                        </p>
                      </div>
                      <ToggleSwitch
                        checked={useLocalArtwork}
                        onChange={setUseLocalArtwork}
                        label="Use artwork from my folders"
                      />
                    </div>

                    <div className="flex items-center justify-between gap-4 px-5 py-4">
                      <div>
                        <p className="text-[14px] font-medium text-white">Download cast photos</p>
                        <p className="mt-0.5 text-[12.5px] text-white/45">
                          Shown on movie and series pages.
                        </p>
                      </div>
                      <ToggleSwitch
                        checked={downloadCastPhotos}
                        onChange={setDownloadCastPhotos}
                        label="Download cast photos"
                      />
                    </div>

                    <div className="flex flex-wrap items-center justify-between gap-4 px-5 py-4">
                      <div>
                        <p className="text-[14px] font-medium text-white">Artwork quality</p>
                        <p className="mt-0.5 text-[12.5px] text-white/45">
                          Higher quality uses more disk space.
                        </p>
                      </div>
                      <div className="flex rounded-[10px] border border-white/10 bg-white/[0.04] p-0.5">
                        {(['Standard', 'High', 'Original'] as const).map((q) => (
                          <button
                            key={q}
                            type="button"
                            onClick={() => setArtworkQuality(q)}
                            className={`rounded-[8px] px-3 py-1 text-[12.5px] font-medium transition ${
                              artworkQuality === q
                                ? 'bg-white/[0.14] text-white'
                                : 'text-white/55 hover:text-white'
                            }`}
                          >
                            {q}
                          </button>
                        ))}
                      </div>
                    </div>
                  </div>
                </div>
              </div>
            )}

            {/* 5.3 PLAYBACK */}
            {activeTab === 'playback' && (
              <div className="space-y-5">
                <div>
                  <h2 className="text-[22px] font-semibold tracking-[-0.3px] text-white">
                    Playback
                  </h2>
                  <p className="mt-1 text-[13px] text-white/50">
                    Direct Play priority, HLS streaming, and chapter skipping.
                  </p>
                </div>

                {isAdmin && <HardwareCard />}
                {isAdmin && <ListCacheCard />}

                <div className="kite-settings-card divide-y divide-white/[0.07]">
                  <div className="flex items-center justify-between gap-4 px-5 py-4">
                    <div>
                      <p className="text-[14px] font-medium text-white">
                        Prefer Direct Play whenever supported
                      </p>
                      <p className="mt-0.5 text-[12.5px] text-white/45">
                        Play the file as it is when the browser can. Off, the web player asks
                        the server to convert the video to H.264.
                      </p>
                    </div>
                    <ToggleSwitch
                      checked={preferDirectPlay}
                      onChange={setPreferDirectPlay}
                      label="Prefer Direct Play"
                    />
                  </div>
                  <div className="flex items-center justify-between gap-4 px-5 py-4">
                    <div>
                      <p className="text-[14px] font-medium text-white">
                        Automatically skip intros
                      </p>
                      <p className="mt-0.5 text-[12.5px] text-white/45">
                        Jump past detected opening credits without clicking Skip Intro.
                      </p>
                    </div>
                    <ToggleSwitch
                      checked={skipIntroAuto}
                      onChange={setSkipIntroAuto}
                      label="Auto skip intros"
                    />
                  </div>
                  {isAdmin && (
                    <div className="flex items-center justify-between gap-4 px-5 py-4">
                      <div>
                        <p className="text-[14px] font-medium text-white">
                          Look up intro &amp; credits times online
                        </p>
                        <p className="mt-0.5 text-[12.5px] text-white/45">
                          When a file has no chapters for them, ask TheIntroDB (sends the TMDB id
                          of what is played, nothing else).
                        </p>
                      </div>
                      <ToggleSwitch
                        checked={onlineSkipTimes}
                        onChange={(enabled) => setOnlineSkipTimes.mutate(enabled)}
                        label="Look up skip times online"
                      />
                    </div>
                  )}
                </div>
              </div>
            )}

            {/* 5.4 SUBTITLES & AUDIO */}
            {activeTab === 'subtitles' && (
              <div className="space-y-5">
                <div>
                  <h2 className="text-[22px] font-semibold tracking-[-0.3px] text-white">
                    Subtitles &amp; Audio
                  </h2>
                  <p className="mt-1 text-[13px] text-white/50">
                    Default language preferences for audio tracks and subtitles.
                  </p>
                </div>

                <div>
                  <p className="mb-2.5 pl-1 text-[13px] font-semibold text-white/55">
                    When a video starts
                  </p>
                  <div className="kite-settings-card divide-y divide-white/[0.07]">
                    <div className="flex items-center justify-between gap-4 px-5 py-4">
                      <div>
                        <p className="text-[14px] font-medium text-white">
                          Prefer original audio language
                        </p>
                        <p className="mt-0.5 text-[12.5px] text-white/45">
                          Start in the film&apos;s original language when the file has it. Off, start
                          in your browser&apos;s language.
                        </p>
                      </div>
                      <ToggleSwitch
                        checked={preferOriginalAudio}
                        onChange={setPreferOriginalAudio}
                        label="Prefer original audio"
                      />
                    </div>
                    <div className="flex items-center justify-between gap-4 px-5 py-4">
                      <div>
                        <p className="text-[14px] font-medium text-white">
                          Enable subtitles automatically
                        </p>
                        <p className="mt-0.5 text-[12.5px] text-white/45">
                          Show subtitles in your browser&apos;s language when the sound is in
                          another one. Off, only forced subtitles show.
                        </p>
                      </div>
                      <ToggleSwitch
                        checked={autoSubtitles}
                        onChange={setAutoSubtitles}
                        label="Enable subtitles automatically"
                      />
                    </div>
                  </div>
                </div>
                {isAdmin && <OnlineSubtitlesCard />}
              </div>
            )}

            {/* 5.5 APPEARANCE */}
            {activeTab === 'appearance' && (
              <div className="space-y-5">
                <div>
                  <h2 className="text-[22px] font-semibold tracking-[-0.3px] text-white">
                    Appearance
                  </h2>
                  <p className="mt-1 text-[13px] text-white/50">
                    Night canvas (#141110) with caramel orange accent (#E25B13).
                  </p>
                </div>
                <div className="kite-settings-card p-5">
                  <div className="flex items-center justify-between">
                    <div>
                      <p className="text-[14px] font-medium text-white">Theme</p>
                      <p className="mt-0.5 text-[12.5px] text-white/45">
                        Designed for dark-room cinema viewing.
                      </p>
                    </div>
                    <span className="rounded-full border border-white/12 bg-white/[0.08] px-3.5 py-1 text-[12.5px] font-medium text-white">
                      Caramel Night
                    </span>
                  </div>
                </div>
              </div>
            )}

            {/* 8.1 USERS & FAMILY (admin) */}
            {activeTab === 'streams' && <ActiveStreamsPanel />}

            {activeTab === 'users' && <UsersPanel currentUserId={session?.id} />}

            {/* 5.6 ACCOUNT */}
            {activeTab === 'account' && (
              <div className="space-y-5">
                <div>
                  <h2 className="text-[22px] font-semibold tracking-[-0.3px] text-white">Account</h2>
                  <p className="mt-1 text-[13px] text-white/50">
                    Your account, stored only on this server.
                  </p>
                </div>

                {session && session.id !== 'preview' && (
                  <QuickConnectCard
                    initialCode={search.code ?? ''}
                    currentUser={session}
                    isAdmin={isAdmin}
                  />
                )}

                <div className="kite-settings-card flex flex-wrap items-center justify-between gap-4 p-5">
                  <div className="flex items-center gap-4">
                    <div className="flex h-12 w-12 items-center justify-center rounded-full border border-[#E25B13]/60 bg-[#E25B13]/12 text-[17px] font-semibold text-white">
                      {(accountName.charAt(0) || '?').toUpperCase()}
                    </div>
                    <div>
                      <p className="text-[16px] font-semibold text-white">{accountName}</p>
                      <p className="text-[13px] text-white/50">
                        {session?.username ?? status?.account.username} · Local account · Since{' '}
                        {(session?.created_at ?? status?.account.createdAt ?? '').slice(0, 10)}
                      </p>
                    </div>
                  </div>

                  <span className="rounded-full border border-white/14 bg-white/[0.04] px-4 py-1.5 text-[13px] font-medium text-white/85">
                    {isAdmin ? 'Local Admin' : 'Member'}
                  </span>
                </div>

                {session && session.id !== 'preview' && <ChangePasswordCard />}
              </div>
            )}

            {/* 5.7 ABOUT CARAMEL / SERVER */}
            {activeTab === 'about' && (
              <div className="space-y-5">
                <div>
                  <h2 className="text-[22px] font-semibold tracking-[-0.3px] text-white">
                    About Caramel
                  </h2>
                  <p className="mt-1 text-[13px] text-white/50">
                    Single-binary Rust media server. Zero telemetry, zero cloud lock-in.
                  </p>
                </div>

                <div className="kite-settings-card divide-y divide-white/[0.07]">
                  <div className="flex items-center gap-4 p-5">
                    <CaramelIcon className="h-12 w-12 shrink-0" />
                    <div>
                      <p className="text-[16px] font-semibold text-white">Caramel Media Server</p>
                      <p className="text-[13px] text-white/50">
                        Version {orDash(status?.version)} · Uptime {orDash(status?.uptime)}
                      </p>
                    </div>
                  </div>

                  <div className="grid grid-cols-1 gap-4 p-5 sm:grid-cols-2">
                    <div className="rounded-[12px] border border-white/[0.06] bg-white/[0.02] p-4">
                      <p className="text-[11px] font-semibold tracking-wider text-white/45 uppercase">
                        Memory Footprint
                      </p>
                      <p className="mt-1.5 font-mono text-[15px] font-semibold text-[#5BC883]">
                        {formatRam(status?.ramUsageMb)}
                      </p>
                    </div>
                    <div className="rounded-[12px] border border-white/[0.06] bg-white/[0.02] p-4">
                      <p className="text-[11px] font-semibold tracking-wider text-white/45 uppercase">
                        Telemetry
                      </p>
                      <p className="mt-1.5 font-mono text-[15px] font-semibold text-white">
                        None
                      </p>
                      {outboundLine && (
                        <p className="mt-1 text-[12px] leading-snug text-white/45">{outboundLine}</p>
                      )}
                    </div>
                    <div className="rounded-[12px] border border-white/[0.06] bg-white/[0.02] p-4">
                      <p className="text-[11px] font-semibold tracking-wider text-white/45 uppercase">
                        Probe Engine
                      </p>
                      <p className="mt-1.5 font-mono text-[14px] text-white/90">
                        {status?.probeEngine ?? 'caramel-probe (native Rust)'}
                      </p>
                    </div>
                    <div className="rounded-[12px] border border-white/[0.06] bg-white/[0.02] p-4">
                      <p className="text-[11px] font-semibold tracking-wider text-white/45 uppercase">
                        Connection Mode
                      </p>
                      <p className="mt-1.5 font-mono text-[14px] text-white/90">
                        {status?.apiConnected ? 'Connected to /api/v1' : 'Local Preview (Mock Data)'}
                      </p>
                    </div>
                  </div>
                </div>

                {isAdmin && <NetworkAddressesCard />}

                {updateSettings?.available && (
                  <div>
                    <p className="mb-2.5 text-[12px] font-medium text-white/45">App Updates</p>
                    <div className="kite-settings-card">
                      <div className="flex items-center justify-between gap-4 px-5 py-4">
                        <div>
                          <p className="text-[14px] font-medium text-white">
                            Receive Beta Updates
                          </p>
                          <p className="mt-0.5 text-[12.5px] text-white/45">
                            {updateSettings.receiveBetaUpdates
                              ? 'Get new features first. Betas may have rough edges.'
                              : updateSettings.installedIsBeta
                                ? 'This beta stays installed until the next stable version.'
                                : 'Only stable versions are offered.'}
                          </p>
                          {setReceiveBetaUpdates.isError && (
                            <p role="alert" className="mt-1 text-[12.5px] text-red-400">
                              Could not change this setting. Try again.
                            </p>
                          )}
                        </div>
                        <ToggleSwitch
                          checked={updateSettings.receiveBetaUpdates}
                          onChange={(next) => setReceiveBetaUpdates.mutate(next)}
                          label="Receive Beta Updates"
                        />
                      </div>
                    </div>
                  </div>
                )}
              </div>
            )}
          </div>
        </div>
      </div>

      {/* Add Folder Modal */}
      {addFolderOpen && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center bg-[#141110]/75 px-4 backdrop-blur-md"
          onClick={() => setAddFolderOpen(false)}
        >
          <div
            className="kite-glass-modal w-full max-w-[440px] rounded-[22px] p-6"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="flex items-center justify-between">
              <h2 className="text-[18px] font-semibold text-white">Add Media Folder</h2>
              <button
                type="button"
                onClick={() => setAddFolderOpen(false)}
                className="flex h-8 w-8 items-center justify-center rounded-full text-white/55 hover:bg-white/10 hover:text-white"
              >
                <X className="h-4 w-4" />
              </button>
            </div>

            <form onSubmit={handleAddFolder} className="mt-5 space-y-4">
              <div>
                <label className="block text-[12px] font-medium text-white/52">Label</label>
                <input
                  type="text"
                  value={folderName}
                  onChange={(e) => setFolderName(e.target.value)}
                  placeholder="4K Movies"
                  className="mt-1.5 h-[44px] w-full rounded-[12px] border border-white/10 bg-white/[0.06] px-4 text-[14px] text-white placeholder:text-white/30"
                />
              </div>

              <div>
                <label className="block text-[12px] font-medium text-white/52">Type</label>
                <div className="mt-1.5 grid grid-cols-2 gap-2">
                  {(['movie', 'show'] as const).map((t) => (
                    <button
                      key={t}
                      type="button"
                      onClick={() => setFolderType(t)}
                      className={`h-10 rounded-[10px] border text-[13px] font-medium transition ${
                        folderType === t
                          ? 'border-[#E25B13] bg-[#E25B13]/15 text-white'
                          : 'border-white/10 bg-white/[0.04] text-white/65'
                      }`}
                    >
                      {t === 'movie' ? 'Movies' : 'Series'}
                    </button>
                  ))}
                </div>
              </div>

              <div>
                <label className="block text-[12px] font-medium text-white/52">Folder Path</label>
                <div className="mt-1.5 flex gap-2">
                  <input
                    type="text"
                    required
                    value={folderPath}
                    onChange={(e) => setFolderPath(e.target.value)}
                    placeholder="/Volumes/Media/Movies"
                    className="h-[44px] min-w-0 flex-1 rounded-[12px] border border-white/10 bg-white/[0.06] px-4 font-mono text-[13px] text-white placeholder:text-white/30"
                  />
                  <button
                    type="button"
                    onClick={() => void folderBrowse.browse()}
                    disabled={folderBrowse.waitingForNative}
                    className="flex h-[44px] shrink-0 items-center gap-1.5 rounded-[12px] border border-white/10 bg-white/[0.06] px-3.5 text-[13px] font-medium text-white/85 transition hover:bg-white/10 hover:text-white disabled:opacity-60"
                  >
                    <Folder className="h-4 w-4 text-[#F0854C]" />
                    {folderBrowse.waitingForNative ? 'Choosing…' : 'Browse…'}
                  </button>
                </div>
              </div>

              <div className="flex justify-end gap-2.5 pt-2">
                <button
                  type="button"
                  onClick={() => setAddFolderOpen(false)}
                  className="h-10 rounded-full border border-white/12 px-4 text-[13px] font-medium text-white/80 hover:bg-white/10"
                >
                  Cancel
                </button>
                <button
                  type="submit"
                  className="h-10 rounded-full bg-white px-5 text-[13px] font-semibold text-[#141110] hover:bg-white/90"
                >
                  Add Folder
                </button>
              </div>
            </form>
          </div>
        </div>
      )}

      {folderBrowse.pickerOpen && (
        <FolderPicker
          initialPath={folderPath}
          onClose={folderBrowse.closePicker}
          onSelect={(picked) => {
            setFolderPath(picked);
            folderBrowse.closePicker();
          }}
        />
      )}
    </div>
  );
}
