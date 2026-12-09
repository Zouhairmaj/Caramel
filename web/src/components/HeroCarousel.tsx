import { Link } from '@tanstack/react-router';
import { Check, Info, Play, Plus } from 'lucide-react';
import { useCallback, useEffect, useState } from 'react';
import { formatRemaining, formatRuntime } from '@/api/types';
import type { HeroItem } from '@/api/types';
import { FormatStrip } from '@/components/FormatLogos';
import { TmdbRating } from '@/components/TmdbRating';
import { HeroTitle } from '@/components/HeroTitle';
import { MediaArtwork } from '@/components/MediaArtwork';
import { getMediaBackdropUrl, getMediaLogoUrl } from '@/lib/viewModel';

/** Time each slide stays on screen before the carousel moves on. */
const SLIDE_MS = 8000;

interface HeroCarouselProps {
  items: HeroItem[];
}

export function HeroCarousel({ items }: HeroCarouselProps) {
  const [index, setIndex] = useState(0);
  const [hovered, setHovered] = useState(false);
  const [focused, setFocused] = useState(false);
  const paused = hovered || focused;
  const count = items.length;
  const active = index < count ? index : 0;

  const goTo = useCallback((next: number) => setIndex(((next % count) + count) % count), [count]);

  useEffect(() => {
    if (count < 2 || paused) return;
    const timer = window.setTimeout(() => goTo(active + 1), SLIDE_MS);
    return () => window.clearTimeout(timer);
  }, [active, count, paused, goTo]);

  if (count === 0) return null;
  const hero = items[active];

  return (
    <section
      className="relative h-[760px] w-full overflow-hidden"
      aria-roledescription="carousel"
      aria-label="Featured"
      onMouseEnter={() => setHovered(true)}
      onMouseLeave={() => setHovered(false)}
      // Only keyboard focus pauses: a mouse click on a dot must not freeze the carousel.
      onFocus={(e) => setFocused(e.target.matches(':focus-visible'))}
      onBlur={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setFocused(false);
      }}
    >
      {/* Every backdrop stays mounted so switching slides is a crossfade, not a reload. */}
      {items.map((item, i) => (
        <div
          key={item.id}
          aria-hidden={i !== active}
          className={`absolute inset-0 transition-opacity duration-700 ease-out motion-reduce:transition-none ${
            i === active ? 'opacity-100' : 'opacity-0'
          }`}
        >
          <MediaArtwork
            src={getMediaBackdropUrl(item)}
            alt={i === active ? item.title : ''}
            art={item.art}
            variant="backdrop"
            objectPosition="center 25%"
            loading={i === active ? 'eager' : 'lazy'}
          />
        </div>
      ))}
      <div className="kite-veil-left pointer-events-none absolute inset-0" />
      <div className="kite-veil-bottom pointer-events-none absolute inset-0" />

      {/* Text block centered between the navbar and the first rail. */}
      <div className="relative flex h-full w-full flex-col justify-center px-6 pt-[128px] md:pt-[80px] pb-[40px] md:px-12">
        <HeroSlide key={hero.id} hero={hero} />

        {count > 1 && (
          <div className="mt-6 flex items-center gap-2" role="group" aria-label="Choose a title">
            {items.map((item, i) => (
              <button
                key={item.id}
                type="button"
                aria-current={i === active ? 'true' : undefined}
                aria-label={item.title}
                onClick={() => goTo(i)}
                className="group flex h-6 items-center"
              >
                <span
                  className={`block h-1.5 rounded-full transition-all duration-300 ${
                    i === active ? 'w-6 bg-white' : 'w-1.5 bg-white/40 group-hover:bg-white/70'
                  }`}
                />
              </button>
            ))}
          </div>
        )}
      </div>
    </section>
  );
}

/** « 2019 · 3h 8m » after the format logos; parts the server does not know are left out. */
function yearAndRuntime(hero: HeroItem): string | undefined {
  const parts = [
    hero.year > 0 ? String(hero.year) : undefined,
    hero.type === 'movie' && hero.runtimeMinutes > 0 ? formatRuntime(hero.runtimeMinutes) : undefined,
  ].filter(Boolean);
  return parts.length > 0 ? parts.join(' · ') : undefined;
}

function HeroSlide({ hero }: { hero: HeroItem }) {
  const [inMyList, setInMyList] = useState(false);
  // Without a known duration there is no honest progress to show.
  const resume = hero.resume && hero.resume.durationSeconds > 0 ? hero.resume : undefined;
  const ratio = resume ? resume.positionSeconds / resume.durationSeconds : 0;

  const progressLabel = resume
    ? [
        resume.seasonNumber !== undefined && resume.episodeNumber !== undefined
          ? `S${resume.seasonNumber} · E${resume.episodeNumber}${resume.episodeTitle ? ` — ${resume.episodeTitle}` : ''}`
          : undefined,
        formatRemaining(resume.durationSeconds, resume.positionSeconds),
      ]
        .filter(Boolean)
        .join(' · ')
    : undefined;

  return (
    <div className="caramel-hero-in flex max-w-[600px] flex-col items-start">
      {/* No "Movie · year · runtime" line: the space goes to a bigger logo (asked 7/12). */}
      <HeroTitle title={hero.title} logoUrl={getMediaLogoUrl(hero)} size="home" />

      {/* Kite « Notes » page, chosen 9/12: logo, formats · year · runtime, synopsis, stars,
          buttons, 24 px between blocks. */}
      <div className="mt-6">
        <FormatStrip
          resolution={hero.specs.resolution}
          resolutionLabel={hero.specs.resolutionRange}
          hdr={hero.specs.hdr}
          audio={hero.specs.audioFormat}
          extraText={yearAndRuntime(hero)}
        />
      </div>

      <p className="mt-6 line-clamp-3 max-w-[520px] text-[16px] leading-[1.55] text-white/78">
        {hero.synopsis}
      </p>

      {hero.score > 0 && (
        <div className="mt-6">
          <TmdbRating score={hero.score} votes={hero.scoreVotes} />
        </div>
      )}

      {/* Progress sits right above « Resume », the button it belongs to. */}
      {resume && progressLabel && (
        <div className="mt-6 flex items-center gap-3">
          <div className="h-1 w-[180px] overflow-hidden rounded-[2px] bg-white/22">
            <div
              className="h-full rounded-[2px] bg-[#E25B13]"
              style={{ width: `${Math.max(5, Math.round(ratio * 100))}%` }}
            />
          </div>
          <span className="text-[13px] text-white/60">{progressLabel}</span>
        </div>
      )}

      <div className="mt-6 flex items-center gap-3">
        <Link
          to="/play/$id"
          params={{ id: hero.id }}
          search={resume?.episodeId ? { episode: resume.episodeId } : {}}
          className="flex h-[46px] items-center gap-2.5 rounded-[23px] bg-white px-6 text-[15px] font-semibold text-[#141110] transition hover:bg-white/92"
        >
          <Play className="h-[17px] w-[17px] fill-current" />
          <span>{resume ? 'Resume' : 'Play'}</span>
        </Link>

        <Link
          to="/media/$id"
          params={{ id: hero.id }}
          className="kite-glass-btn flex h-[46px] items-center gap-2 rounded-[23px] px-5 text-[15px] font-semibold text-white transition"
        >
          <Info className="h-[17px] w-[17px]" strokeWidth={1.9} />
          <span>More Info</span>
        </Link>

        <button
          type="button"
          onClick={() => setInMyList((v) => !v)}
          aria-label={inMyList ? 'Remove from My List' : 'Add to My List'}
          className={`kite-glass-btn flex h-[46px] w-[46px] items-center justify-center rounded-full transition ${
            inMyList ? 'border-[#E25B13]/60 text-[#F0854C]' : 'text-white'
          }`}
        >
          {inMyList ? <Check className="h-5 w-5" /> : <Plus className="h-5 w-5" />}
        </button>
      </div>
    </div>
  );
}
