import type { LucideIcon } from 'lucide-react';
import type { ReactNode } from 'react';

/**
 * One card for every problem, the same as the Mac menu and the Windows panel (Kite page
 * « Alertes », 9/12). Everything on the left: a round icon and a short title, the subjects
 * (a name over its path) in a dark block, one sentence, then at most two buttons, the main
 * one on the left and the other on the right. Red is an error, amber a warning.
 */
export type AlertLevel = 'error' | 'warning';

const LEVELS: Record<AlertLevel, { card: string; circle: string; icon: string }> = {
  error: {
    card: 'border-[#FF6B5E]/60 bg-[#FF6B5E]/[0.13]',
    circle: 'bg-[#FF6B5E]/24',
    icon: 'text-[#FF8A80]',
  },
  warning: {
    card: 'border-[#F5B547]/55 bg-[#F5B547]/[0.11]',
    circle: 'bg-[#F5B547]/22',
    icon: 'text-[#FFC970]',
  },
};

export interface AlertSubject {
  name: string;
  path?: string;
}

export interface AlertAction {
  label: string;
  onClick: () => void;
}

export function AlertCard({
  level = 'error',
  icon: Icon,
  title,
  subjects = [],
  children,
  primary,
  secondary,
  className = '',
}: {
  level?: AlertLevel;
  icon: LucideIcon;
  title: string;
  subjects?: AlertSubject[];
  /** The one sentence: what happened and what to do. */
  children?: ReactNode;
  primary?: AlertAction;
  secondary?: AlertAction;
  className?: string;
}) {
  const tone = LEVELS[level];
  return (
    <div
      role="alert"
      className={`flex flex-col gap-[9px] rounded-[12px] border p-3 text-left text-white ${tone.card} ${className}`}
    >
      <div className="flex min-w-0 items-center gap-2">
        <span
          className={`flex h-[22px] w-[22px] shrink-0 items-center justify-center rounded-full ${tone.circle}`}
        >
          <Icon className={`h-[13px] w-[13px] ${tone.icon}`} strokeWidth={2} aria-hidden />
        </span>
        <p className="truncate text-[13px] font-semibold">{title}</p>
      </div>
      {subjects.length > 0 && (
        <div className="flex flex-col divide-y divide-white/[0.08] rounded-[7px] bg-black/22 px-2.5 py-0.5">
          {subjects.map((s, i) => (
            <div key={i} className="flex min-w-0 flex-col gap-px py-1.5">
              <span className="truncate text-[12px] font-semibold">{s.name}</span>
              {s.path && (
                <span className="truncate font-mono text-[11px] text-white/75">{s.path}</span>
              )}
            </div>
          ))}
        </div>
      )}
      {children && <div className="text-[12px] leading-[1.45] text-white/68">{children}</div>}
      {(primary || secondary) && (
        <div className="flex items-center justify-between gap-2">
          {primary ? (
            <button
              type="button"
              onClick={primary.onClick}
              className="h-7 rounded-full bg-white/18 px-3 text-[12.5px] font-medium whitespace-nowrap text-white transition hover:bg-white/24"
            >
              {primary.label}
            </button>
          ) : (
            <span />
          )}
          {secondary && (
            <button
              type="button"
              onClick={secondary.onClick}
              className="h-7 rounded-full px-3 text-[12.5px] font-medium whitespace-nowrap text-white/80 transition hover:bg-white/10"
            >
              {secondary.label}
            </button>
          )}
        </div>
      )}
    </div>
  );
}
