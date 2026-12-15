import type { ListCacheSettings } from '@/api/types';

const MIB = 1024 * 1024;
const GIB = 1024 * MIB;

/** Values of the menu besides Auto, in MB (`CAR-352`, Kite 5.3k Option 3). */
export const LIST_CACHE_CHOICES_MB = [64, 256, 512, 1024] as const;

/** Share of the ceiling from which the lists count as almost full. */
const FULL_SHARE = 0.9;

export type ListCacheUsageState = 'empty' | 'normal' | 'full';

export interface ListCacheView {
  /** `auto`, or the chosen value in MB as text (the value of the menu). */
  menuValue: string;
  /** Label of the Auto entry, with what Auto gives here. */
  autoLabel: string;
  /** Values of the menu besides Auto, in MB, the saved one included. */
  choicesMb: number[];
  /** Next to the menu when a value is chosen. */
  autoHint: string | null;
  /** The variable decides: no menu, a padlock instead. */
  locked: { value: string; variable: string } | null;
  usage: { text: string; percent: number; state: ListCacheUsageState };
  canClear: boolean;
  footer: string;
}

/** `120 MB`, `1 GB` for a ceiling; whole megabytes. */
function formatLimit(bytes: number): string {
  const mib = Math.round(bytes / MIB);
  return mib >= 1024 && mib % 1024 === 0 ? `${mib / 1024} GB` : `${mib} MB`;
}

function formatUsed(bytes: number): string {
  if (bytes <= 0) return '0 MB';
  if (bytes < MIB) return '< 1 MB';
  return `${Math.round(bytes / MIB)} MB`;
}

function formatMemory(bytes: number): string {
  // One decimal: Auto counts whole steps of 2 GB, so 15.6 GB must not read as 16.
  return `${Math.round((bytes / GIB) * 10) / 10} GB`;
}

/** Choice label of the menu for a value in MB. */
export function choiceLabel(mb: number): string {
  return formatLimit(mb * MIB);
}

/** What the "Lists for TV apps" card shows for `settings`. */
export function describeListCache(settings: ListCacheSettings): ListCacheView {
  const limitMb = Math.round(settings.limitBytes / MIB);
  const auto = formatLimit(settings.autoBytes);
  const chosen = settings.source === 'chosen';

  const choicesMb: number[] = [...LIST_CACHE_CHOICES_MB];
  if (chosen && !choicesMb.includes(limitMb)) {
    choicesMb.push(limitMb);
    choicesMb.sort((a, b) => a - b);
  }

  const share = settings.limitBytes > 0 ? settings.usedBytes / settings.limitBytes : 0;
  const state: ListCacheUsageState =
    settings.usedBytes <= 0 ? 'empty' : share >= FULL_SHARE ? 'full' : 'normal';

  const memory = settings.memoryBytes === null ? null : formatMemory(settings.memoryBytes);
  let footer: string;
  if (settings.source === 'environment') {
    footer = memory
      ? `Auto would be ${auto} on this server (${memory}).`
      : `Auto would be ${auto} on this server.`;
  } else if (chosen) {
    footer = 'Chosen by you. Pick Auto in the menu to go back.';
  } else {
    const here = memory ? `This server has ${memory}, so ${auto}.` : `Memory unknown here, so ${auto}.`;
    footer = `Auto: 15 MB per full 2 GB of memory, from 15 to 120 MB. ${here}`;
  }

  return {
    menuValue: chosen ? String(limitMb) : 'auto',
    autoLabel: `Auto · ${auto}`,
    choicesMb,
    autoHint: chosen ? `Auto would be ${auto}` : null,
    locked:
      settings.source === 'environment'
        ? { value: formatLimit(settings.limitBytes), variable: `CARAMEL_LIST_CACHE_MB=${limitMb}` }
        : null,
    usage: {
      text: `${formatUsed(settings.usedBytes)} of ${formatLimit(settings.limitBytes)}`,
      // A sliver stays visible while anything is held.
      percent: settings.usedBytes > 0 ? Math.min(100, Math.max(1, Math.round(share * 100))) : 0,
      state,
    },
    canClear: settings.usedBytes > 0,
    footer,
  };
}
