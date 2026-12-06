import { useEffect, useState } from 'react';

interface HeroTitleProps {
  title: string;
  logoUrl?: string;
  size?: 'home' | 'detail';
}

/**
 * Renders the official transparent title logo (from TMDB / local artwork) matching
 * Kite `1.2 Home` (enlarged 20% to `456x180`, object-contain, object-left, mt-4.5) and `3.1/3.2` detail
 * heroes, with graceful fallback to crisp typographic H1 when no logo is available.
 */
export function HeroTitle({ title, logoUrl, size = 'home' }: HeroTitleProps) {
  const [logoFailed, setLogoFailed] = useState(false);

  useEffect(() => {
    setLogoFailed(false);
  }, [logoUrl]);

  if (logoUrl && !logoFailed) {
    return (
      <div className={size === 'home' ? 'mt-[18px]' : 'mt-1'}>
        <img
          src={logoUrl}
          alt={title}
          onError={() => setLogoFailed(true)}
          className={
            size === 'home'
              ? 'max-h-[180px] max-w-[min(456px,100%)] object-contain object-left drop-shadow-[0_6px_28px_rgba(0,0,0,0.65)]'
              : 'max-h-[140px] max-w-[380px] object-contain object-left drop-shadow-[0_6px_28px_rgba(0,0,0,0.65)]'
          }
        />
        <h1 className="sr-only">{title}</h1>
      </div>
    );
  }

  return (
    <h1
      className={
        size === 'home'
          ? 'mt-3 text-[54px] leading-[1.02] font-extrabold tracking-[-0.04em] text-white sm:text-[64px]'
          : 'text-[52px] leading-[1.03] font-extrabold tracking-[-0.04em] text-white sm:text-[62px]'
      }
    >
      {title}
    </h1>
  );
}
