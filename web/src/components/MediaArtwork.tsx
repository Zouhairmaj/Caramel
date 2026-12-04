import type { ArtPalette } from '@/api/types';

interface MediaArtworkProps {
  src?: string;
  alt: string;
  art: ArtPalette;
  variant: 'backdrop' | 'poster' | 'landscape';
  title?: string;
  subtitle?: string;
  className?: string;
}

export function MediaArtwork({
  src,
  alt,
  art,
  variant,
  title,
  subtitle,
  className = '',
}: MediaArtworkProps) {
  if (src) {
    return (
      <img
        src={src}
        alt={alt}
        loading={variant === 'backdrop' ? 'eager' : 'lazy'}
        className={`h-full w-full object-cover ${className}`}
      />
    );
  }

  return (
    <div
      aria-label={alt}
      role="img"
      className={`relative h-full w-full overflow-hidden select-none ${className}`}
      style={{
        background: `linear-gradient(155deg, ${art.mid} 0%, ${art.base} 62%, #0A0A0B 100%)`,
      }}
    >
      {/* Subtle directional cinema lighting (no neon or radial orange blobs) */}
      <div
        className="absolute inset-0 opacity-70"
        style={{
          background:
            variant === 'backdrop'
              ? `linear-gradient(115deg, transparent 22%, ${art.highlight}33 58%, ${art.horizon}24 100%)`
              : `linear-gradient(180deg, ${art.highlight}2A 0%, transparent 55%, ${art.base}E6 100%)`,
        }}
      />

      {/* Architectural / cinema horizon motif */}
      <svg
        viewBox="0 0 800 500"
        preserveAspectRatio="xMidYMid slice"
        className="absolute inset-0 h-full w-full opacity-35"
        aria-hidden="true"
      >
        {art.motif === 'dune' && (
          <>
            <path
              d="M0 360 Q240 275 490 335 T800 300 L800 500 L0 500 Z"
              fill={art.highlight}
              fillOpacity="0.35"
            />
            <path
              d="M0 410 Q280 350 560 400 T800 370 L800 500 L0 500 Z"
              fill={art.base}
              fillOpacity="0.85"
            />
            <circle cx="610" cy="145" r="56" fill={art.horizon} fillOpacity="0.22" />
          </>
        )}
        {art.motif === 'noir' && (
          <>
            <rect x="90" y="90" width="90" height="410" fill={art.highlight} fillOpacity="0.16" />
            <rect x="210" y="150" width="64" height="350" fill={art.horizon} fillOpacity="0.14" />
            <rect x="520" y="60" width="120" height="440" fill={art.highlight} fillOpacity="0.18" />
            <line
              x1="0"
              y1="340"
              x2="800"
              y2="340"
              stroke={art.horizon}
              strokeOpacity="0.25"
              strokeWidth="1.5"
            />
          </>
        )}
        {art.motif === 'monolith' && (
          <>
            <rect x="330" y="75" width="140" height="350" fill={art.highlight} fillOpacity="0.24" />
            <line
              x1="400"
              y1="0"
              x2="400"
              y2="500"
              stroke={art.horizon}
              strokeOpacity="0.18"
              strokeWidth="1"
            />
            <line
              x1="0"
              y1="250"
              x2="800"
              y2="250"
              stroke={art.horizon}
              strokeOpacity="0.12"
              strokeWidth="1"
            />
          </>
        )}
        {art.motif === 'cosmos' && (
          <>
            <circle
              cx="560"
              cy="220"
              r="140"
              fill="none"
              stroke={art.horizon}
              strokeOpacity="0.28"
              strokeWidth="1.5"
            />
            <ellipse
              cx="560"
              cy="220"
              rx="240"
              ry="42"
              transform="rotate(-14 560 220)"
              fill="none"
              stroke={art.highlight}
              strokeOpacity="0.35"
              strokeWidth="2"
            />
            <circle cx="560" cy="220" r="68" fill={art.base} fillOpacity="0.92" />
          </>
        )}
        {art.motif === 'horizon' && (
          <>
            <path
              d="M0 320 L800 320 L800 500 L0 500 Z"
              fill={art.base}
              fillOpacity="0.65"
            />
            <ellipse cx="440" cy="215" rx="70" ry="135" fill={art.highlight} fillOpacity="0.26" />
          </>
        )}
        {art.motif === 'vault' && (
          <>
            <circle
              cx="400"
              cy="250"
              r="185"
              fill="none"
              stroke={art.highlight}
              strokeOpacity="0.24"
              strokeWidth="2"
            />
            <circle
              cx="400"
              cy="250"
              r="125"
              fill="none"
              stroke={art.horizon}
              strokeOpacity="0.2"
              strokeWidth="1.5"
            />
            <circle
              cx="400"
              cy="250"
              r="65"
              fill="none"
              stroke={art.highlight}
              strokeOpacity="0.18"
              strokeWidth="1"
            />
          </>
        )}
        {art.motif === 'orbit' && (
          <>
            <path
              d="M-60 420 Q360 120 860 260"
              fill="none"
              stroke={art.horizon}
              strokeOpacity="0.3"
              strokeWidth="2"
            />
            <circle cx="585" cy="190" r="88" fill={art.highlight} fillOpacity="0.2" />
          </>
        )}
        {art.motif === 'studio' && (
          <>
            <path
              d="M0 380 L800 220 L800 500 L0 500 Z"
              fill={art.highlight}
              fillOpacity="0.18"
            />
            <line
              x1="0"
              y1="380"
              x2="800"
              y2="220"
              stroke={art.horizon}
              strokeOpacity="0.28"
              strokeWidth="1.5"
            />
          </>
        )}
      </svg>

      {/* Subtle poster/landscape title treatment when no remote artwork is loaded */}
      {variant === 'poster' && title && (
        <div className="absolute inset-x-0 bottom-0 flex flex-col justify-end bg-gradient-to-t from-black/85 via-black/35 to-transparent p-4 pt-16">
          <p className="text-[11px] font-medium tracking-[0.16em] text-white/55 uppercase">
            {subtitle ?? 'Caramel Cinema'}
          </p>
          <p className="mt-1 line-clamp-2 text-lg leading-tight font-semibold tracking-tight text-white/95">
            {title}
          </p>
        </div>
      )}
    </div>
  );
}
