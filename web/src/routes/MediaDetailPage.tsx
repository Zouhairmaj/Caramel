import { Link, useParams } from '@tanstack/react-router';
import {
  BookmarkPlus,
  Check,
  CheckCheck,
  Clapperboard,
  EyeOff,
  FileText,
  FolderPlus,
  ListPlus,
  MoreHorizontal,
  Pencil,
  Play,
  RefreshCw,
  RotateCcw,
  Share2,
  Shuffle,
  Trash2,
  Unlink,
  X,
} from 'lucide-react';
import { useEffect, useLayoutEffect, useMemo, useState } from 'react';
import { createPortal } from 'react-dom';
import { useMediaItem, useRelatedMedia, useSetWatched, type WatchedTarget } from '@/api/queries';
import { formatRemaining, formatRuntime, type Episode } from '@/api/types';
import {
  DolbyAtmosLogo,
  DolbyVisionLogo,
  FormatStrip,
} from '@/components/FormatLogos';
import { CastRail } from '@/components/CastRail';
import { HeroTitle } from '@/components/HeroTitle';
import { MediaArtwork } from '@/components/MediaArtwork';
import { MediaCard } from '@/components/MediaCard';
import { MediaRail } from '@/components/MediaRail';
import { TmdbRating } from '@/components/TmdbRating';
import { WatchedBadge } from '@/components/WatchedBadge';
import {
  getDirectorOrCreator,
  getMediaBackdropUrl,
  getMediaLogoUrl,
  getOrderedCast,
  getProgressRatio,
  isEpisodeWatched,
} from '@/lib/viewModel';

/** True while a line-clamped element hides part of its text; re-checked when it resizes. */
function useIsClamped(el: HTMLElement | null, text: string): boolean {
  const [clamped, setClamped] = useState(false);
  useLayoutEffect(() => {
    if (!el) return;
    const check = () => setClamped(el.scrollHeight > el.clientHeight + 1);
    check();
    if (typeof ResizeObserver === 'undefined') return;
    const observer = new ResizeObserver(check);
    observer.observe(el);
    return () => observer.disconnect();
  }, [el, text]);
  return clamped;
}

export function MediaDetailPage() {
  const { id } = useParams({ strict: false }) as { id: string };
  const { data: media, isLoading } = useMediaItem(id);
  // Asked to the server: this page no longer needs the whole catalog to fill one row.
  const { data: related = [] } = useRelatedMedia(id, Boolean(media));

  const [selectedSeason, setSelectedSeason] = useState(1);
  const [actionsMenuOpen, setActionsMenuOpen] = useState(false);
  const [synopsisOpen, setSynopsisOpen] = useState(false);
  const [synopsisEl, setSynopsisEl] = useState<HTMLParagraphElement | null>(null);
  const synopsisClamped = useIsClamped(synopsisEl, media?.synopsis ?? '');
  const [episodeMenu, setEpisodeMenu] = useState<{
    episode: Episode;
    top: number;
    left: number;
  } | null>(null);
  const [fileInfoOpen, setFileInfoOpen] = useState(false);
  const [watchedNotice, setWatchedNotice] = useState<string | null>(null);
  const setWatched = useSetWatched();

  useEffect(() => {
    if (!episodeMenu) return;
    const close = () => setEpisodeMenu(null);
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') close();
    };
    window.addEventListener('scroll', close, true);
    window.addEventListener('resize', close);
    window.addEventListener('keydown', onKeyDown);
    window.addEventListener('click', close);
    return () => {
      window.removeEventListener('scroll', close, true);
      window.removeEventListener('resize', close);
      window.removeEventListener('keydown', onKeyDown);
      window.removeEventListener('click', close);
    };
  }, [episodeMenu]);

  const markWatched = (watched: boolean, targets: WatchedTarget[], notice: string) => {
    if (!media || targets.length === 0 || setWatched.isPending) return;
    setWatchedNotice(null);
    setWatched.mutate(
      { mediaId: media.id, watched, targets },
      {
        onSuccess: () => setWatchedNotice(notice),
        onError: () => setWatchedNotice('Could not update watched status'),
      },
    );
  };

  /** The whole title: every episode of a series, or the movie itself. */
  const titleTargets = (watched: boolean): WatchedTarget[] => {
    if (!media) return [];
    const self: WatchedTarget = { durationSeconds: media.durationSeconds };
    if (media.type !== 'show' || !media.episodes?.length) return [self];
    const episodes = media.episodes.map((ep) => ({
      episodeId: ep.id,
      durationSeconds: ep.durationSeconds,
    }));
    // Unwatched also clears any progress saved on the series itself.
    return watched ? episodes : [...episodes, self];
  };

  const seasons = useMemo(() => {
    if (!media?.episodes) return [];
    const unique = new Set(media.episodes.map((ep) => ep.seasonNumber));
    return [...unique].sort((a, b) => a - b);
  }, [media]);

  const effectiveSeason = seasons.includes(selectedSeason) ? selectedSeason : (seasons[0] ?? 1);

  const seasonEpisodes = useMemo(() => {
    if (!media?.episodes) return [];
    return media.episodes.filter((ep) => ep.seasonNumber === effectiveSeason);
  }, [media, effectiveSeason]);

  const orderedCast = useMemo(() => (media ? getOrderedCast(media) : []), [media]);

  if (isLoading && !media) {
    return (
      <div className="min-h-screen bg-[#141110]">
        <div className="h-[760px] animate-pulse bg-[#1E1916]" />
      </div>
    );
  }

  if (!media) {
    return (
      <div className="flex min-h-screen flex-col items-center justify-center bg-[#141110] px-6 text-center">
        <h1 className="text-[28px] font-bold tracking-[-0.6px] text-white">Title not found</h1>
        <p className="mt-2 text-[14px] text-white/50">
          This item is no longer available in your Caramel library.
        </p>
        <Link
          to="/"
          className="mt-6 flex h-11 items-center rounded-full bg-white px-6 text-[14px] font-semibold text-[#141110]"
        >
          Go Home
        </Link>
      </div>
    );
  }

  const director = getDirectorOrCreator(media);
  const ratio = getProgressRatio(media);
  const hasProgress = ratio > 0.02 && ratio < 0.94;
  const activeEpisode: Episode | undefined =
    media.episodes?.find(
      (ep) => ep.progressSeconds && ep.progressSeconds < ep.durationSeconds * 0.92,
    ) ?? media.episodes?.[0];

  const actors = orderedCast.filter((c) => !c.isDirectorOrCreator);

  const metaLine =
    media.type === 'show'
      ? `${media.year} · ${media.seasonCount ?? 1} ${(media.seasonCount ?? 1) === 1 ? 'season' : 'seasons'} · ${media.episodeCount ?? media.episodes?.length ?? 0} episodes · ${media.genres.slice(0, 2).join(' · ')}`
      : `${media.year} · ${formatRuntime(media.runtimeMinutes)} · ${media.genres.slice(0, 2).join(' · ')}${director ? ` · ${director.name}` : ''}`;

  const primaryLabel =
    media.type === 'show' && activeEpisode
      ? `${activeEpisode.progressSeconds ? 'Resume' : 'Play'} S${activeEpisode.seasonNumber} · E${activeEpisode.episodeNumber}`
      : hasProgress && media.progressSeconds
        ? `Resume · ${formatRemaining(media.durationSeconds, media.progressSeconds).replace(' left', '')}`
        : 'Play';

  const seasonTotalMinutes = Math.round(
    seasonEpisodes.reduce((acc, ep) => acc + ep.durationSeconds, 0) / 60,
  );
  const seasonWatchedCount = seasonEpisodes.filter(isEpisodeWatched).length;

  return (
    <div
      className="min-h-screen bg-[#141110] pb-24"
      onClick={() => {
        if (actionsMenuOpen) setActionsMenuOpen(false);
        if (episodeMenu) setEpisodeMenu(null);
      }}
    >
      {/* Full-bleed Backdrop Hero (exact Kite 3.1 Movie / 3.2 Series) */}
      {/* No z-index here: the content below (cast heading) must paint over the faded
          backdrop, while the actions row keeps its own z-30 so its menu stays on top. */}
      <section className="relative flex min-h-[780px] w-full">
        <div className="pointer-events-none absolute inset-0 overflow-hidden">
          <MediaArtwork
            src={getMediaBackdropUrl(media)}
            alt={media.title}
            art={media.art}
            variant="backdrop"
            objectPosition="center 20%"
          />
          <div className="kite-veil-left absolute inset-0" />
          <div className="kite-veil-bottom absolute inset-0" />
        </div>

        <div className="relative flex w-full px-4 md:px-12">
          {/* Title block centred vertically between the navbar and the cast overlap; the hero
              grows instead of clipping when the content is taller (small screens). */}
          <div className="flex w-full max-w-[640px] flex-col items-start justify-center pt-[72px] md:pt-[96px] pb-[72px]">
            <HeroTitle title={media.title} logoUrl={getMediaLogoUrl(media)} size="detail" />

            <p className="mt-3.5 text-[14px] text-white/65">{metaLine}</p>

            <div className="mt-6">
              <FormatStrip
                resolution={media.specs.resolution}
                resolutionLabel={media.specs.resolutionRange}
                hdr={media.specs.hdr}
                audio={media.specs.audioFormat}
                extraText={
                  media.audioTracks[0]?.language
                    ? `${media.audioTracks[0].language} · CC`
                    : 'English · CC'
                }
              />
            </div>

            {/* Phones show four lines; "More" appears only when text is actually hidden. Desktop shows it all. */}
            <p
              ref={setSynopsisEl}
              className={`mt-6 max-w-[540px] text-[15px] leading-[1.55] text-white/78 md:line-clamp-none ${
                synopsisOpen ? '' : 'line-clamp-4'
              }`}
            >
              {media.synopsis}
            </p>
            {(synopsisOpen || synopsisClamped) && (
              <button
                type="button"
                aria-expanded={synopsisOpen}
                onClick={() => setSynopsisOpen((open) => !open)}
                className="mt-1 text-[13px] font-semibold text-white/72 hover:text-white md:hidden"
              >
                {synopsisOpen ? 'Less' : 'More'}
              </button>
            )}

            <p className="mt-3 text-[13px] text-white/48">
              {media.type === 'show' && director ? `Created by ${director.name} · ` : ''}
              Starring {actors.slice(0, 4).map((a) => a.name).join(', ')}
            </p>

            {media.score > 0 && (
              <div className="mt-6">
                <TmdbRating score={media.score} votes={media.scoreVotes} />
              </div>
            )}

            {/* Primary Actions Row. Phones (Kite M3/M4): Play alone on a full-width first line,
                the glass buttons on the second. */}
            <div className="relative z-30 mt-6 flex w-full flex-wrap items-center gap-2.5 md:w-auto md:gap-3">
              <Link
                to="/play/$id"
                params={{ id: media.id }}
                search={activeEpisode ? { episode: activeEpisode.id } : {}}
                className="flex h-[46px] w-full items-center justify-center gap-2.5 rounded-[23px] bg-white px-6 text-[14px] font-semibold text-[#141110] transition hover:bg-white/92 md:w-auto"
              >
                <Play className="h-[16px] w-[16px] fill-current" />
                <span>{primaryLabel}</span>
              </Link>

              {media.type === 'show' ? (
                <Link
                  to="/play/$id"
                  params={{ id: media.id }}
                  search={
                    seasonEpisodes.length > 0
                      ? {
                          episode:
                            seasonEpisodes[Math.floor(seasonEpisodes.length / 2)]?.id ??
                            seasonEpisodes[0].id,
                        }
                      : {}
                  }
                  className="kite-glass-btn flex h-[46px] flex-1 items-center justify-center gap-2 rounded-[23px] px-5 text-[14px] font-semibold text-white transition md:flex-none"
                >
                  <Shuffle className="h-[15px] w-[15px]" />
                  <span>Shuffle</span>
                </Link>
              ) : (
                <Link
                  to="/play/$id"
                  params={{ id: media.id }}
                  className="kite-glass-btn flex h-[46px] flex-1 items-center justify-center gap-2 rounded-[23px] px-5 text-[14px] font-semibold text-white transition md:flex-none"
                >
                  <RotateCcw className="h-[15px] w-[15px]" />
                  <span>Start Over</span>
                </Link>
              )}

              <button
                type="button"
                aria-label="Play trailer"
                title="Trailer"
                className="kite-glass-btn flex h-[46px] w-[46px] items-center justify-center rounded-full text-white"
              >
                <Clapperboard className="h-[17px] w-[17px]" />
              </button>

              {/* More Actions (•••) Popover — exact Kite 3.1 / 3.2 Actions menu */}
              <div className="relative" onClick={(e) => e.stopPropagation()}>
                <button
                  type="button"
                  aria-label="More actions"
                  aria-expanded={actionsMenuOpen}
                  onClick={() => setActionsMenuOpen((v) => !v)}
                  className={`kite-glass-btn flex h-[46px] w-[46px] items-center justify-center rounded-full text-white ${
                    actionsMenuOpen ? 'bg-white/22' : ''
                  }`}
                >
                  <MoreHorizontal className="h-[18px] w-[18px]" />
                </button>

                {actionsMenuOpen && (
                  <div className="kite-glass-menu absolute top-[54px] right-0 z-40 w-[min(300px,calc(100vw-32px))] rounded-[18px] p-1.5 text-[13px] text-white/90 md:right-auto md:left-0">
                    <button
                      type="button"
                      disabled={setWatched.isPending}
                      onClick={() => {
                        markWatched(true, titleTargets(true), 'Marked as watched');
                        setActionsMenuOpen(false);
                      }}
                      className="flex h-9 w-full items-center gap-3 rounded-[10px] px-3 text-left transition hover:bg-white/10"
                    >
                      <CheckCheck className="h-4 w-4 text-white/70" />
                      <span>
                        {media.type === 'show' ? 'Mark Series as Watched' : 'Mark as Watched'}
                      </span>
                    </button>
                    <button
                      type="button"
                      disabled={setWatched.isPending}
                      onClick={() => {
                        markWatched(false, titleTargets(false), 'Marked as unwatched');
                        setActionsMenuOpen(false);
                      }}
                      className="flex h-9 w-full items-center gap-3 rounded-[10px] px-3 text-left transition hover:bg-white/10"
                    >
                      <EyeOff className="h-4 w-4 text-white/70" />
                      <span>Mark as Unwatched</span>
                    </button>

                    <div className="my-1.5 h-px bg-white/[0.08]" />

                    <button
                      type="button"
                      onClick={() => setActionsMenuOpen(false)}
                      className="flex h-9 w-full items-center gap-3 rounded-[10px] px-3 text-left transition hover:bg-white/10"
                    >
                      <BookmarkPlus className="h-4 w-4 text-white/70" />
                      <span>Add to My List</span>
                    </button>
                    <button
                      type="button"
                      onClick={() => setActionsMenuOpen(false)}
                      className="flex h-9 w-full items-center gap-3 rounded-[10px] px-3 text-left transition hover:bg-white/10"
                    >
                      <FolderPlus className="h-4 w-4 text-white/70" />
                      <span>Add to Collection</span>
                    </button>
                    <button
                      type="button"
                      onClick={() => setActionsMenuOpen(false)}
                      className="flex h-9 w-full items-center gap-3 rounded-[10px] px-3 text-left transition hover:bg-white/10"
                    >
                      <ListPlus className="h-4 w-4 text-white/70" />
                      <span>Add to Playlist</span>
                    </button>

                    <div className="my-1.5 h-px bg-white/[0.08]" />

                    <button
                      type="button"
                      onClick={() => setActionsMenuOpen(false)}
                      className="flex h-9 w-full items-center gap-3 rounded-[10px] px-3 text-left transition hover:bg-white/10"
                    >
                      <Pencil className="h-4 w-4 text-white/70" />
                      <span>Edit Info</span>
                    </button>
                    <button
                      type="button"
                      onClick={() => setActionsMenuOpen(false)}
                      className="flex h-9 w-full items-center gap-3 rounded-[10px] px-3 text-left transition hover:bg-white/10"
                    >
                      <Unlink className="h-4 w-4 text-white/70" />
                      <span>Fix Match</span>
                    </button>
                    <button
                      type="button"
                      onClick={() => setActionsMenuOpen(false)}
                      className="flex h-9 w-full items-center gap-3 rounded-[10px] px-3 text-left transition hover:bg-white/10"
                    >
                      <RefreshCw className="h-4 w-4 text-white/70" />
                      <span>Refresh Metadata</span>
                    </button>
                    <button
                      type="button"
                      onClick={() => {
                        setFileInfoOpen(true);
                        setActionsMenuOpen(false);
                      }}
                      className="flex h-9 w-full items-center gap-3 rounded-[10px] px-3 text-left transition hover:bg-white/10"
                    >
                      <FileText className="h-4 w-4 text-white/70" />
                      <span>File Info</span>
                    </button>

                    <div className="my-1.5 h-px bg-white/[0.08]" />

                    <button
                      type="button"
                      onClick={() => setActionsMenuOpen(false)}
                      className="flex h-9 w-full items-center gap-3 rounded-[10px] px-3 text-left transition hover:bg-white/10"
                    >
                      <Share2 className="h-4 w-4 text-white/70" />
                      <span>Share</span>
                    </button>
                    <button
                      type="button"
                      onClick={() => setActionsMenuOpen(false)}
                      className="flex h-9 w-full items-center gap-3 rounded-[10px] px-3 text-left text-[#FF6B5E] transition hover:bg-[#FF6B5E]/10"
                    >
                      <Trash2 className="h-4 w-4" />
                      <span>Delete from Server…</span>
                    </button>
                  </div>
                )}
              </div>

              {watchedNotice !== null && (
                <span className="ml-2 text-[12px] text-[#F0854C]">{watchedNotice}</span>
              )}
            </div>
          </div>
        </div>
      </section>

      {/* Main Content Sections */}
      <div className="relative z-10 -mt-[48px] w-full space-y-14 px-4 md:px-12">
        {/* Episodes Section (Series only — exact Kite 3.2 & 3.3 Episode Menu) */}
        {media.type === 'show' && seasonEpisodes.length > 0 && (
          <section>
            <div className="mb-4 flex flex-wrap items-center justify-between gap-4">
              <div className="flex flex-wrap items-center gap-3">
                <div className="flex items-center gap-2">
                  {seasons.map((seasonNum) => (
                    <button
                      key={seasonNum}
                      type="button"
                      onClick={() => setSelectedSeason(seasonNum)}
                      className={`h-[34px] rounded-[17px] px-4 text-[13px] transition ${
                        effectiveSeason === seasonNum
                          ? 'bg-white font-semibold text-[#141110]'
                          : 'border border-white/10 bg-white/[0.05] font-medium text-white/70 hover:bg-white/10 hover:text-white'
                      }`}
                    >
                      Season {seasonNum}
                    </button>
                  ))}
                </div>
                <span className="text-[13px] text-white/48">
                  {seasonEpisodes.length} episodes · {formatRuntime(seasonTotalMinutes)} ·{' '}
                  {seasonWatchedCount} watched
                </span>
              </div>

              <button
                type="button"
                disabled={setWatched.isPending}
                onClick={() =>
                  markWatched(
                    true,
                    seasonEpisodes.map((ep) => ({
                      episodeId: ep.id,
                      durationSeconds: ep.durationSeconds,
                    })),
                    `Season ${effectiveSeason} marked as watched`,
                  )
                }
                className="flex items-center gap-1.5 text-[13px] font-medium text-white/60 transition hover:text-white"
              >
                <CheckCheck className="h-4 w-4" />
                <span>Mark All as Watched</span>
              </button>
            </div>

            <div className="no-scrollbar -mx-4 flex gap-4 overflow-x-auto px-4 pb-2 md:-mx-12 md:px-12">
              {seasonEpisodes.map((ep) => {
                const epRatio = ep.progressSeconds
                  ? Math.min(1, ep.progressSeconds / ep.durationSeconds)
                  : 0;
                const epWatched = isEpisodeWatched(ep);
                const epInProgress = epRatio > 0.02 && !epWatched;
                const menuOpen = episodeMenu?.episode.id === ep.id;

                return (
                  <div key={ep.id} className="group relative w-[300px] shrink-0 md:w-[320px]">
                    <div
                      className={`relative h-[169px] w-[300px] overflow-hidden rounded-[10px] md:h-[180px] md:w-[320px] bg-[#1E1916] ${
                        epInProgress ? 'ring-1 ring-[#E25B13]/75' : ''
                      }`}
                    >
                      <Link
                        to="/play/$id"
                        params={{ id: media.id }}
                        search={{ episode: ep.id }}
                        className="block h-full w-full"
                      >
                        <MediaArtwork
                          src={ep.stillUrl ?? getMediaBackdropUrl(media)}
                          alt={ep.title}
                          art={media.art}
                          variant="landscape"
                        />
                        <div className="pointer-events-none absolute inset-0 bg-black/20 opacity-0 transition group-hover:opacity-100" />
                        <span className="pointer-events-none absolute top-1/2 left-1/2 flex h-12 w-12 -translate-x-1/2 -translate-y-1/2 items-center justify-center rounded-full bg-white/90 text-[#141110] opacity-0 shadow-xl transition group-hover:opacity-100">
                          <Play className="ml-0.5 h-5 w-5 fill-current" />
                        </span>
                      </Link>

                      {epWatched && (
                        <WatchedBadge className="top-2.5 right-2.5 group-hover:opacity-0" />
                      )}

                      {/* Episode ••• Menu trigger (exact Kite 3.3 Episode Menu) */}
                      <button
                        type="button"
                        aria-label={`Episode ${ep.episodeNumber} actions`}
                        onClick={(e) => {
                          e.stopPropagation();
                          if (menuOpen) {
                            setEpisodeMenu(null);
                            return;
                          }
                          const rect = e.currentTarget.getBoundingClientRect();
                          const menuWidth = 264;
                          const menuHeight = 260;
                          const margin = 12;
                          const left = Math.max(
                            margin,
                            Math.min(rect.right - menuWidth, window.innerWidth - menuWidth - margin),
                          );
                          const fitsBelow = rect.bottom + 8 + menuHeight <= window.innerHeight - margin;
                          const fitsAbove = rect.top - 8 - menuHeight >= margin;
                          const top =
                            !fitsBelow && fitsAbove ? rect.top - menuHeight - 8 : rect.bottom + 8;
                          setEpisodeMenu({ episode: ep, top, left });
                        }}
                        className={`absolute top-2.5 right-2.5 flex h-7 w-7 items-center justify-center rounded-full bg-black/65 text-white backdrop-blur-md transition ${
                          menuOpen
                            ? 'opacity-100 ring-1 ring-white/25'
                            : 'opacity-0 group-hover:opacity-100'
                        }`}
                      >
                        <MoreHorizontal className="h-4 w-4" />
                      </button>

                      {epInProgress && (
                        <div className="absolute inset-x-0 bottom-0 h-[3px] bg-white/22">
                          <div
                            className="h-full bg-[#E25B13]"
                            style={{ width: `${Math.round(epRatio * 100)}%` }}
                          />
                        </div>
                      )}
                    </div>

                    <div className="mt-2.5 flex items-baseline justify-between gap-2">
                      <p className="truncate text-[14px] font-semibold text-white">
                        {ep.episodeNumber}. {ep.title}
                      </p>
                      <span
                        className={`shrink-0 text-[12px] ${
                          epInProgress ? 'font-medium text-[#F0854C]' : 'text-white/48'
                        }`}
                      >
                        {ep.resolution ? `${ep.resolution} · ` : ''}
                        {epInProgress && ep.progressSeconds
                          ? formatRemaining(ep.durationSeconds, ep.progressSeconds)
                          : `${Math.round(ep.durationSeconds / 60)} min`}
                      </span>
                    </div>
                    <p className="mt-1 line-clamp-2 text-[13px] leading-[1.45] text-white/50">
                      {ep.synopsis}
                    </p>
                  </div>
                );
              })}
            </div>
          </section>
        )}

        {/* Episode Actions Popover (3.3 Episode Menu) — portaled to body so horizontal rail overflow never clips it */}
        {episodeMenu &&
          typeof document !== 'undefined' &&
          createPortal(
            <div
              onClick={(e) => e.stopPropagation()}
              style={{ top: episodeMenu.top, left: episodeMenu.left }}
              className="kite-glass-menu fixed z-50 w-[264px] rounded-[16px] p-1.5 text-[13px] text-white/90"
            >
              <Link
                to="/play/$id"
                params={{ id: media.id }}
                search={{ episode: episodeMenu.episode.id }}
                onClick={() => setEpisodeMenu(null)}
                className="flex h-9 w-full items-center gap-2.5 rounded-[9px] px-3 transition hover:bg-white/10"
              >
                <Play className="h-3.5 w-3.5 text-white/70" />
                <span>Play from Beginning</span>
              </Link>
              <button
                type="button"
                disabled={setWatched.isPending}
                onClick={() => {
                  const ep = episodeMenu.episode;
                  markWatched(
                    true,
                    [{ episodeId: ep.id, durationSeconds: ep.durationSeconds }],
                    `S${ep.seasonNumber} · E${ep.episodeNumber} marked as watched`,
                  );
                  setEpisodeMenu(null);
                }}
                className="flex h-9 w-full items-center gap-2.5 rounded-[9px] px-3 text-left transition hover:bg-white/10"
              >
                <Check className="h-3.5 w-3.5 text-white/70" />
                <span>Mark as Watched</span>
              </button>
              <div className="my-1 h-px bg-white/[0.08]" />
              <button
                type="button"
                onClick={() => setEpisodeMenu(null)}
                className="flex h-9 w-full items-center gap-2.5 rounded-[9px] px-3 text-left transition hover:bg-white/10"
              >
                <ListPlus className="h-3.5 w-3.5 text-white/70" />
                <span>Add to Playlist</span>
              </button>
              <button
                type="button"
                onClick={() => {
                  setFileInfoOpen(true);
                  setEpisodeMenu(null);
                }}
                className="flex h-9 w-full items-center gap-2.5 rounded-[9px] px-3 text-left transition hover:bg-white/10"
              >
                <FileText className="h-3.5 w-3.5 text-white/70" />
                <span>File Info</span>
              </button>
              <button
                type="button"
                onClick={() => setEpisodeMenu(null)}
                className="flex h-9 w-full items-center gap-2.5 rounded-[9px] px-3 text-left transition hover:bg-white/10"
              >
                <RefreshCw className="h-3.5 w-3.5 text-white/70" />
                <span>Refresh Metadata</span>
              </button>
              <div className="my-1 h-px bg-white/[0.08]" />
              <button
                type="button"
                onClick={() => setEpisodeMenu(null)}
                className="flex h-9 w-full items-center gap-2.5 rounded-[9px] px-3 text-left text-[#FF6B5E] transition hover:bg-[#FF6B5E]/10"
              >
                <Trash2 className="h-3.5 w-3.5" />
                <span>Delete Episode…</span>
              </button>
            </div>,
            document.body,
          )}

        {/* Cast Section — Round 120px Avatars, Director/Creator ALWAYS FIRST */}
        <section>
          <div className="mb-5 flex items-baseline justify-between">
            <h2 className="text-[19px] font-semibold tracking-[-0.02em] text-white">Cast</h2>
            <span className="text-[13px] text-white/45">{orderedCast.length} people</span>
          </div>

          <CastRail>
            {orderedCast.map((member) => {
              const isLeadCrew =
                member.isDirectorOrCreator ||
                member.role.toLowerCase().includes('director') ||
                member.role.toLowerCase().includes('creator');

              return (
                <div
                  key={member.id}
                  className="flex w-[120px] shrink-0 snap-start flex-col items-center"
                >
                  <div
                    className="relative flex h-[120px] w-[120px] items-center justify-center overflow-hidden rounded-full border border-white/[0.08] text-[24px] font-semibold tracking-tight text-white/85"
                    style={{
                      background: `linear-gradient(155deg, ${member.tone} 0%, #1E1916 100%)`,
                    }}
                  >
                    <span>{member.initials}</span>
                    {member.photoUrl && (
                      <img
                        src={member.photoUrl}
                        alt=""
                        loading="lazy"
                        draggable={false}
                        // No photo on the server (404) → hide it and keep the initials underneath.
                        onError={(e) => {
                          e.currentTarget.style.display = 'none';
                        }}
                        className="absolute inset-0 h-full w-full object-cover"
                      />
                    )}
                  </div>

                  <p className="mt-3 w-full truncate text-center text-[13px] font-semibold text-white">
                    {member.name}
                  </p>
                  <p
                    className={`mt-0.5 w-full truncate text-center text-[12px] ${
                      isLeadCrew ? 'font-medium text-[#F0854C]' : 'text-white/48'
                    }`}
                  >
                    {isLeadCrew ? member.role : (member.character ?? member.role)}
                  </p>
                </div>
              );
            })}
          </CastRail>
        </section>

        {/* You Might Also Like */}
        {related.length > 0 && (
          <MediaRail title="You Might Also Like">
            {related.map((item) => (
              <MediaCard key={item.id} item={item} variant="poster" showTypeBadge />
            ))}
          </MediaRail>
        )}

        {/* Details 5-Column Technical Strip — exact Kite 3.1 / 3.2 */}
        <section className="border-t border-white/[0.08] pt-8">
          <h2 className="mb-6 text-[18px] font-semibold tracking-[-0.02em] text-white">Details</h2>

          <div className="grid grid-cols-2 gap-8 md:grid-cols-5">
            {/* Column 1: Director / Created By */}
            <div className="space-y-4">
              <div>
                <p className="text-[11px] font-semibold tracking-[0.08em] text-white/40 uppercase">
                  {media.type === 'show' ? 'Created By' : 'Director'}
                </p>
                <p className="mt-1.5 text-[13px] text-white/90">{director?.name ?? 'Unknown'}</p>
              </div>
              <div>
                <p className="text-[11px] font-semibold tracking-[0.08em] text-white/40 uppercase">
                  {media.type === 'show' ? 'Aired' : 'Released'}
                </p>
                <p className="mt-1.5 text-[13px] text-white/90">{media.year}</p>
              </div>
            </div>

            {/* Column 2: Video */}
            <div>
              <p className="text-[11px] font-semibold tracking-[0.08em] text-white/40 uppercase">
                Video
              </p>
              <div className="mt-2 space-y-1.5">
                {media.specs.hdr === 'Dolby Vision' ? (
                  <DolbyVisionLogo className="h-[14px] w-[96px]" />
                ) : (
                  <p className="text-[13px] font-semibold text-white">{media.specs.hdr}</p>
                )}
                <p className="text-[13px] text-white/85">
                  {media.specs.height}p · {media.specs.videoCodec} 10-bit
                </p>
                <p className="text-[12px] text-white/45">
                  {media.specs.directPlay ? 'Direct Play ready' : 'Limited browser playback'}
                </p>
              </div>
            </div>

            {/* Column 3: Audio */}
            <div>
              <p className="text-[11px] font-semibold tracking-[0.08em] text-white/40 uppercase">
                Audio
              </p>
              <div className="mt-2 space-y-1.5">
                {media.specs.audioFormat === 'Dolby Atmos' ? (
                  <DolbyAtmosLogo className="h-[14px] w-[100px]" />
                ) : (
                  <p className="text-[13px] font-semibold text-white">{media.specs.audioFormat}</p>
                )}
                {media.audioTracks.slice(0, 2).map((t) => (
                  <p key={t.id} className="text-[13px] text-white/80">
                    {t.language} · {t.codec}
                    {t.codec.includes(t.channels) ? '' : ` ${t.channels}`}
                  </p>
                ))}
              </div>
            </div>

            {/* Column 4: Subtitles */}
            <div>
              <p className="text-[11px] font-semibold tracking-[0.08em] text-white/40 uppercase">
                Subtitles
              </p>
              <p className="mt-2 text-[13px] leading-relaxed text-white/85">
                {media.subtitleTracks
                  .filter((s) => s.id !== 'off')
                  .map((s) => s.title)
                  .join(', ') || 'None'}
              </p>
            </div>

            {/* Column 5: File */}
            <div>
              <p className="text-[11px] font-semibold tracking-[0.08em] text-white/40 uppercase">
                {media.type === 'show' ? 'Files' : 'File'}
              </p>
              <div className="mt-2 space-y-1 text-[13px]">
                <p className="text-white/90">
                  {media.type === 'show'
                    ? `${media.specs.container} · ${media.episodeCount ?? media.episodes?.length ?? 0} episodes · ${media.specs.fileSizeGb.toFixed(1)} GB`
                    : `${media.specs.container} · ${media.specs.fileSizeGb.toFixed(1)} GB · ${media.specs.bitrateMbps.toFixed(1)} Mb/s`}
                </p>
                <p className="text-[12px] text-white/48">
                  Library &ldquo;{media.type === 'show' ? 'Series' : '4K Movies'}&rdquo;
                </p>
                <p className="text-[12px] text-white/42">Added {media.addedAt.slice(0, 10)}</p>
              </div>
            </div>
          </div>
        </section>
      </div>

      {/* File Info Modal (Kite 3.7 File Info) */}
      {fileInfoOpen && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center bg-[#141110]/75 px-4 backdrop-blur-md"
          onClick={() => setFileInfoOpen(false)}
        >
          <div
            className="kite-glass-modal w-full max-w-[540px] rounded-[22px] p-6"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="flex items-center justify-between">
              <h2 className="text-[18px] font-semibold text-white">File Info</h2>
              <button
                type="button"
                onClick={() => setFileInfoOpen(false)}
                className="flex h-8 w-8 items-center justify-center rounded-full text-white/55 hover:bg-white/10 hover:text-white"
              >
                <X className="h-4 w-4" />
              </button>
            </div>

            <div className="mt-5 space-y-3 text-[13px]">
              {media.specs.filePath && (
                <div className="rounded-[12px] border border-white/[0.08] bg-white/[0.04] p-3.5">
                  <p className="text-[11px] font-semibold tracking-wider text-white/45 uppercase">
                    Path
                  </p>
                  <p className="mt-1 font-mono text-[12px] break-all text-white/85">
                    {media.specs.filePath}
                  </p>
                </div>
              )}
              <div className="grid grid-cols-2 gap-3">
                <div className="rounded-[12px] border border-white/[0.08] bg-white/[0.04] p-3.5">
                  <p className="text-[11px] text-white/45 uppercase">Video</p>
                  <p className="mt-1 font-mono text-[12px] text-white">
                    {media.specs.width}×{media.specs.height} · {media.specs.videoCodec}
                  </p>
                </div>
                <div className="rounded-[12px] border border-white/[0.08] bg-white/[0.04] p-3.5">
                  <p className="text-[11px] text-white/45 uppercase">Container</p>
                  <p className="mt-1 font-mono text-[12px] text-white">
                    {media.type === 'show'
                      ? `${media.specs.container} · ${media.specs.fileSizeGb} GB total`
                      : `${media.specs.container} · ${media.specs.fileSizeGb} GB · ${media.specs.bitrateMbps} Mb/s`}
                  </p>
                </div>
              </div>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
