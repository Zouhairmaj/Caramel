import { Link, useNavigate, useParams } from '@tanstack/react-router';
import {
  ArrowLeft,
  CheckCircle2,
  HardDrive,
  Play,
  Star,
  Subtitles,
  Volume2,
} from 'lucide-react';
import { useEffect, useMemo, useState } from 'react';
import { useMediaItem } from '@/api/queries';
import {
  formatRemaining,
  formatRuntime,
  orderCastWithDirectorFirst,
} from '@/api/types';
import { MediaArtwork } from '@/components/MediaArtwork';
import { TechBadge } from '@/components/TechBadge';

export function MediaDetailPage() {
  const { id } = useParams({ from: '/media/$id' });
  const navigate = useNavigate();
  const { data: item, isLoading } = useMediaItem(id);

  const [selectedAudioId, setSelectedAudioId] = useState<string>('');
  const [selectedSubtitleId, setSelectedSubtitleId] = useState<string>('');

  useEffect(() => {
    if (!item) return;
    const defaultAudio =
      item.audioTracks.find((t) => t.isDefault) ?? item.audioTracks[0];
    const defaultSub =
      item.subtitleTracks.find((t) => t.isDefault) ?? item.subtitleTracks[0];
    setSelectedAudioId(defaultAudio?.id ?? '');
    setSelectedSubtitleId(defaultSub?.id ?? 'off');
  }, [item]);

  const orderedCast = useMemo(
    () => (item ? orderCastWithDirectorFirst(item.cast) : []),
    [item],
  );

  if (isLoading) {
    return (
      <div className="flex min-h-screen items-center justify-center bg-[#0A0A0B]">
        <div className="h-8 w-8 animate-spin rounded-full border-2 border-white/15 border-t-[#F0A04B]" />
      </div>
    );
  }

  if (!item) {
    return (
      <div className="flex min-h-screen flex-col items-center justify-center bg-[#0A0A0B] px-6 text-center">
        <h1 className="text-2xl font-semibold text-white">Title not found</h1>
        <p className="mt-2 text-sm text-white/55">
          This media item may have been moved or removed from your library.
        </p>
        <Link
          to="/"
          className="mt-6 rounded-full bg-white px-6 py-2.5 text-sm font-semibold text-[#0A0A0B] transition hover:bg-white/90"
        >
          Back to Home
        </Link>
      </div>
    );
  }

  const hasProgress =
    typeof item.progressSeconds === 'number' &&
    item.progressSeconds > 0 &&
    item.progressSeconds < item.durationSeconds - 60;

  const progressPct = hasProgress
    ? Math.min(98, Math.round(((item.progressSeconds ?? 0) / item.durationSeconds) * 100))
    : 0;

  const handlePlay = (episodeId?: string) => {
    const resolvedEpisodeId =
      episodeId ??
      (item.type === 'show' && item.episodes && item.episodes.length > 0
        ? (item.episodes.find(
            (ep) =>
              typeof ep.progressSeconds === 'number' &&
              ep.progressSeconds > 0 &&
              ep.progressSeconds < ep.durationSeconds - 60,
          )?.id ?? item.episodes[0]?.id)
        : undefined);

    void navigate({
      to: '/play/$id',
      params: { id: item.id },
      search: {
        audio: selectedAudioId || undefined,
        sub: selectedSubtitleId || undefined,
        episode: resolvedEpisodeId,
      },
    });
  };

  return (
    <div className="min-h-screen bg-[#0A0A0B] pb-24">
      {/* Full-bleed Backdrop Hero */}
      <section className="relative min-h-[72vh] w-full overflow-hidden">
        <div className="absolute inset-0">
          <MediaArtwork
            src={item.backdropUrl}
            alt={item.title}
            art={item.art}
            variant="backdrop"
          />
        </div>

        {/* Cinema bottom and left dark gradients */}
        <div className="absolute inset-0 bg-gradient-to-t from-[#0A0A0B] via-[#0A0A0B]/55 to-black/35" />
        <div className="absolute inset-0 bg-gradient-to-r from-[#0A0A0B]/92 via-[#0A0A0B]/50 to-transparent" />

        <div className="relative mx-auto flex min-h-[72vh] max-w-[1600px] flex-col justify-between px-6 pt-24 pb-12 sm:px-10 lg:px-14">
          {/* Back button */}
          <div>
            <button
              type="button"
              onClick={() => window.history.back()}
              className="inline-flex items-center gap-2 rounded-full border border-white/12 bg-white/[0.06] px-4 py-1.5 text-xs font-medium text-white/80 backdrop-blur-xl transition hover:border-white/25 hover:bg-white/12 hover:text-white"
            >
              <ArrowLeft className="h-3.5 w-3.5" />
              Back
            </button>
          </div>

          {/* Primary Metadata & Play CTA */}
          <div className="mt-16 max-w-3xl">
            <div className="flex flex-wrap items-center gap-2.5 text-xs font-medium text-white/65">
              <span>{item.type === 'movie' ? 'Movie' : 'TV Series'}</span>
              <span className="text-white/30">·</span>
              <span>{item.year}</span>
              <span className="text-white/30">·</span>
              <span>
                {item.type === 'show' && item.seasonCount
                  ? `${item.seasonCount} ${item.seasonCount === 1 ? 'Season' : 'Seasons'}`
                  : formatRuntime(item.runtimeMinutes)}
              </span>
              <span className="text-white/30">·</span>
              <span className="rounded border border-white/15 px-1.5 py-0.5 text-[11px] text-white/80">
                {item.rating}
              </span>
              <span className="text-white/30">·</span>
              <span className="inline-flex items-center gap-1 text-white/90">
                <Star className="h-3.5 w-3.5 fill-[#F0A04B] text-[#F0A04B]" />
                {item.score.toFixed(1)}
              </span>
            </div>

            <h1 className="mt-3 text-4xl font-semibold tracking-tight text-white sm:text-6xl">
              {item.title}
            </h1>

            <p className="mt-3 text-sm font-medium text-white/55">{item.genres.join(' · ')}</p>

            <p className="mt-4 max-w-2xl text-[15px] leading-relaxed text-white/80">
              {item.synopsis}
            </p>

            {/* Primary Play Action + Resume progress */}
            <div className="mt-7 flex flex-wrap items-center gap-4">
              <button
                type="button"
                onClick={() => handlePlay()}
                className="inline-flex items-center gap-2.5 rounded-full bg-white px-8 py-3.5 text-sm font-semibold text-[#0A0A0B] shadow-[0_10px_30px_rgba(0,0,0,0.45)] transition hover:bg-white/90"
              >
                <Play className="h-4 w-4 fill-current" />
                {hasProgress ? 'Resume' : 'Play'}
              </button>

              {hasProgress && (
                <div className="flex items-center gap-3 rounded-full border border-white/10 bg-white/[0.06] px-4 py-2.5 backdrop-blur-xl">
                  <div className="h-1.5 w-24 overflow-hidden rounded-full bg-white/15">
                    <div
                      className="h-full rounded-full bg-[#F0A04B]"
                      style={{ width: `${progressPct}%` }}
                    />
                  </div>
                  <span className="text-xs font-medium text-white/75">
                    {formatRemaining(item.durationSeconds, item.progressSeconds ?? 0)}
                  </span>
                </div>
              )}
            </div>
          </div>
        </div>
      </section>

      <div className="mx-auto max-w-[1600px] space-y-12 px-6 sm:px-10 lg:px-14">
        {/* Technical Strip (caramel-probe metadata) */}
        <section
          aria-label="Technical specifications"
          className="rounded-2xl border border-white/[0.08] bg-[#141416]/90 p-5 backdrop-blur-xl"
        >
          <div className="flex flex-wrap items-center justify-between gap-4">
            <div className="flex flex-wrap items-center gap-2">
              <TechBadge label={item.specs.resolution} size="md" />
              {item.specs.hdr !== 'SDR' && <TechBadge label={item.specs.hdr} size="md" />}
              <TechBadge label={item.specs.audioFormat} size="md" />
              <TechBadge label={item.specs.videoCodec} size="md" />
              <TechBadge label={item.specs.container} size="md" />
              <TechBadge label={`${item.specs.bitrateMbps.toFixed(1)} Mbps`} size="md" />
              <TechBadge label={`${item.specs.fileSizeGb.toFixed(1)} GB`} size="md" />
              {item.specs.directPlay && (
                <TechBadge label="Direct Play" variant="direct" size="md" />
              )}
            </div>

            <div className="flex items-center gap-2 text-xs text-white/45">
              <HardDrive className="h-3.5 w-3.5 shrink-0" />
              <span className="max-w-xs truncate font-mono text-[11px] sm:max-w-md">
                {item.specs.filePath}
              </span>
            </div>
          </div>

          {/* Interactive Audio & Subtitle Track Selectors */}
          <div className="mt-5 grid grid-cols-1 gap-4 border-t border-white/[0.08] pt-5 md:grid-cols-2">
            {/* Audio Track Selector */}
            <div>
              <label
                htmlFor="detail-audio-track"
                className="mb-2 flex items-center gap-2 text-xs font-medium tracking-wide text-white/55 uppercase"
              >
                <Volume2 className="h-3.5 w-3.5 text-white/60" />
                Audio Track
              </label>
              <div className="flex flex-wrap gap-2">
                {item.audioTracks.map((track) => {
                  const selected = track.id === selectedAudioId;
                  return (
                    <button
                      key={track.id}
                      id={selected ? 'detail-audio-track' : undefined}
                      type="button"
                      onClick={() => setSelectedAudioId(track.id)}
                      className={`inline-flex items-center gap-2 rounded-xl border px-3.5 py-2 text-xs font-medium transition ${
                        selected
                          ? 'border-[#F0A04B]/45 bg-[#F0A04B]/12 text-white'
                          : 'border-white/10 bg-white/[0.03] text-white/70 hover:border-white/20 hover:text-white'
                      }`}
                    >
                      <span>{track.title}</span>
                      {track.directPlay && (
                        <CheckCircle2 className="h-3.5 w-3.5 text-[#5BC883]" />
                      )}
                    </button>
                  );
                })}
              </div>
            </div>

            {/* Subtitle Track Selector */}
            <div>
              <label
                htmlFor="detail-subtitle-track"
                className="mb-2 flex items-center gap-2 text-xs font-medium tracking-wide text-white/55 uppercase"
              >
                <Subtitles className="h-3.5 w-3.5 text-white/60" />
                Subtitles
              </label>
              <div className="flex flex-wrap gap-2">
                {item.subtitleTracks.map((track) => {
                  const selected = track.id === selectedSubtitleId;
                  return (
                    <button
                      key={track.id}
                      id={selected ? 'detail-subtitle-track' : undefined}
                      type="button"
                      onClick={() => setSelectedSubtitleId(track.id)}
                      className={`inline-flex items-center gap-1.5 rounded-xl border px-3.5 py-2 text-xs font-medium transition ${
                        selected
                          ? 'border-[#F0A04B]/45 bg-[#F0A04B]/12 text-white'
                          : 'border-white/10 bg-white/[0.03] text-white/70 hover:border-white/20 hover:text-white'
                      }`}
                    >
                      <span>{track.title}</span>
                      {track.id !== 'off' && (
                        <span className="text-[10px] text-white/45">{track.format}</span>
                      )}
                    </button>
                  );
                })}
              </div>
            </div>
          </div>
        </section>

        {/* Episodes (TV Shows only) */}
        {item.type === 'show' && item.episodes && item.episodes.length > 0 && (
          <section>
            <div className="mb-4 flex items-end justify-between">
              <div>
                <h2 className="text-xl font-semibold tracking-tight text-white">Episodes</h2>
                <p className="mt-0.5 text-xs text-white/50">Season 1</p>
              </div>
            </div>

            <div className="grid grid-cols-1 gap-4 md:grid-cols-2">
              {item.episodes.map((ep) => {
                const epPct =
                  ep.progressSeconds && ep.durationSeconds > 0
                    ? Math.min(100, Math.round((ep.progressSeconds / ep.durationSeconds) * 100))
                    : 0;
                return (
                  <button
                    key={ep.id}
                    type="button"
                    onClick={() => handlePlay(ep.id)}
                    className="group flex items-start gap-4 rounded-xl border border-white/[0.08] bg-[#141416] p-4 text-left transition hover:border-white/20 hover:bg-[#1A1A1E]"
                  >
                    <div className="flex h-12 w-12 shrink-0 items-center justify-center rounded-lg border border-white/10 bg-white/[0.05] text-sm font-semibold text-white/80 group-hover:bg-white group-hover:text-[#0A0A0B] transition">
                      <Play className="h-4 w-4 fill-current" />
                    </div>
                    <div className="min-w-0 flex-1">
                      <div className="flex items-center justify-between gap-2">
                        <p className="truncate text-sm font-semibold text-white">
                          E{ep.episodeNumber} · {ep.title}
                        </p>
                        <span className="shrink-0 text-xs text-white/45">
                          {Math.round(ep.durationSeconds / 60)}m
                        </span>
                      </div>
                      <p className="mt-1 line-clamp-2 text-xs leading-relaxed text-white/55">
                        {ep.synopsis}
                      </p>
                      {epPct > 0 && (
                        <div className="mt-2.5 h-1 w-full overflow-hidden rounded-full bg-white/15">
                          <div
                            className="h-full rounded-full bg-[#F0A04B]"
                            style={{ width: `${epPct}%` }}
                          />
                        </div>
                      )}
                    </div>
                  </button>
                );
              })}
            </div>
          </section>
        )}

        {/* Cast & Crew Row — Director / Creator ALWAYS First */}
        <section aria-label="Cast and Crew">
          <div className="mb-5">
            <h2 className="text-xl font-semibold tracking-tight text-white">Cast &amp; Crew</h2>
            <p className="mt-0.5 text-xs text-white/50">
              {item.type === 'movie' ? 'Director' : 'Creator'} and principal cast
            </p>
          </div>

          <div className="no-scrollbar flex gap-5 overflow-x-auto pb-2">
            {orderedCast.map((person, index) => {
              const isLeadRole = index === 0 && Boolean(person.isDirectorOrCreator);
              return (
                <div
                  key={person.id}
                  className="flex w-32 shrink-0 flex-col items-center text-center"
                >
                  <div
                    className={`relative flex h-24 w-24 items-center justify-center rounded-full border text-lg font-semibold tracking-tight text-white/90 shadow-lg ${
                      isLeadRole
                        ? 'border-[#F0A04B]/50 ring-2 ring-[#F0A04B]/20'
                        : 'border-white/12'
                    }`}
                    style={{ backgroundColor: person.tone }}
                  >
                    {person.initials}
                    {isLeadRole && (
                      <span className="absolute -bottom-2 rounded-full border border-[#F0A04B]/40 bg-[#141416] px-2 py-0.5 text-[10px] font-semibold tracking-wide text-[#F0A04B]">
                        {person.role}
                      </span>
                    )}
                  </div>
                  <p className="mt-3.5 line-clamp-1 text-sm font-medium text-white">
                    {person.name}
                  </p>
                  <p className="mt-0.5 line-clamp-1 text-xs text-white/50">
                    {isLeadRole ? person.role : person.character ?? person.role}
                  </p>
                </div>
              );
            })}
          </div>
        </section>
      </div>
    </div>
  );
}
