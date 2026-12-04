import { CheckCircle2 } from 'lucide-react';

interface TechBadgeProps {
  label: string;
  variant?: 'default' | 'direct' | 'accent';
  size?: 'sm' | 'md';
}

export function TechBadge({ label, variant = 'default', size = 'sm' }: TechBadgeProps) {
  const sizeClasses =
    size === 'sm' ? 'px-2 py-0.5 text-[11px] leading-4' : 'px-2.5 py-1 text-xs leading-4';

  if (variant === 'direct') {
    return (
      <span
        className={`inline-flex items-center gap-1 rounded-md border border-[#5BC883]/30 bg-[#5BC883]/12 font-medium tracking-wide text-[#5BC883] ${sizeClasses}`}
      >
        <CheckCircle2 className="h-3 w-3 shrink-0" />
        {label}
      </span>
    );
  }

  if (variant === 'accent') {
    return (
      <span
        className={`inline-flex items-center rounded-md border border-[#F0A04B]/30 bg-[#F0A04B]/12 font-medium tracking-wide text-[#F0A04B] ${sizeClasses}`}
      >
        {label}
      </span>
    );
  }

  return (
    <span
      className={`inline-flex items-center rounded-md border border-white/12 bg-white/[0.06] font-medium tracking-wide text-white/85 ${sizeClasses}`}
    >
      {label}
    </span>
  );
}
