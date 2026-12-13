import type { HardwareInfo } from '@/api/types';

/** Colour of a status pill: green used, amber found but off, grey not used. */
export type HardwareStatusKind = 'used' | 'off' | 'unused';

export interface HardwareRow {
  key: 'videoChip' | 'processor' | 'memory';
  title: string;
  /** What was found, after the title (`Apple M2 Pro`, `16 GB, 9.2 GB free`). */
  meta: string;
  description: string;
  status: { kind: HardwareStatusKind; label: string };
  /** The video chip switch, when there is a chip to turn on or off. */
  toggle?: { checked: boolean; locked: boolean; title: string; description: string };
  /** Why the chip is not used and how to fix it, one sentence a line. */
  why?: { lines: string[]; code?: string[]; link?: { label: string; href: string } };
}

const DOCKER_GUIDE = 'https://caramel.video/docs/install/docker#video-chip';

/** `16 GB`, `9.2 GB`, `31 MB`. */
export function formatBytes(bytes: number): string {
  const mib = bytes / (1024 * 1024);
  if (mib < 1024) return `${Math.max(1, Math.round(mib))} MB`;
  const gib = mib / 1024;
  if (gib >= 1024) return `${Math.round((gib / 1024) * 10) / 10} TB`;
  return `${gib >= 10 ? Math.round(gib) : Math.round(gib * 10) / 10} GB`;
}

function videoChipRow(info: HardwareInfo): HardwareRow {
  const chip = info.videoChip;
  const found = chip.backend !== null || chip.appliesAfterRestart;
  const label = chip.name ?? chip.backend ?? 'found';

  if (!found) {
    const base = {
      key: 'videoChip' as const,
      title: 'Video chip',
      status: { kind: 'unused' as const, label: 'Not used' },
    };
    switch (chip.problem) {
      case 'containerWithoutDevice':
        return {
          ...base,
          meta: 'none reachable',
          description: 'Conversions run on the processor: slower, and 4K may not keep up.',
          why: {
            lines: [
              "Caramel runs in a container that can't see the chip: /dev/dri is not shared with it.",
              'Share it with the container, then restart Caramel:',
            ],
            code: ['--device /dev/dri  (Intel, AMD)', '--gpus all  (NVIDIA)'],
            link: { label: 'Docker guide', href: DOCKER_GUIDE },
          },
        };
      case 'notInThisBuild':
        return {
          ...base,
          meta: chip.name ?? 'found',
          description: 'Conversions run on the processor.',
          why: { lines: ["This build of Caramel can't use this chip yet."] },
        };
      case 'driverFailed':
        return {
          ...base,
          meta: chip.name ?? 'found',
          status: { kind: 'unused', label: 'Not usable' },
          description: 'Its driver refused to convert video: conversions run on the processor.',
          why: { lines: chip.failures.length > 0 ? chip.failures : ['No reason given.'] },
        };
      default:
        return {
          ...base,
          meta: 'none found',
          description: 'Conversions run on the processor.',
        };
    }
  }

  const locked = chip.setByEnvironment;
  const toggleDescription = locked
    ? 'Set by CARAMEL_TRANSCODE_HW on the server: change it there.'
    : chip.appliesAfterRestart
      ? 'Takes effect when Caramel starts again: stop and run it in Package Center.'
      : chip.onByDefault
        ? 'Tested on this kind of chip. Turn it off to convert on the processor.'
        : 'New on this kind of chip: Caramel has only been tested on Mac chips so far. If a movie stutters, turn it off.';
  const toggle = {
    checked: chip.enabled,
    locked,
    title: 'Convert video with the chip',
    description: toggleDescription,
  };
  const how = chip.backend ? `${chip.backend}. ` : '';

  if (chip.inUse) {
    return {
      key: 'videoChip',
      title: 'Video chip',
      meta: label,
      description: `${how}Converts a movie when a player can't read it, so the processor stays free.`,
      status: { kind: 'used', label: 'Used for conversions' },
      toggle,
    };
  }
  if (chip.appliesAfterRestart && chip.enabled) {
    return {
      key: 'videoChip',
      title: 'Video chip',
      meta: label,
      description: 'Turned on. Caramel uses it once it starts again.',
      status: { kind: 'off', label: 'On at next start' },
      toggle,
    };
  }
  return {
    key: 'videoChip',
    title: 'Video chip',
    meta: label,
    description: `${how}Found, but turned off: conversions run on the processor.`,
    status: { kind: 'off', label: 'Found, turned off' },
    toggle,
  };
}

/** The three rows of the "This server" card of Settings > Playback (Kite 5.3h to 5.3j). */
export function describeHardware(info: HardwareInfo): HardwareRow[] {
  const chipInUse = info.videoChip.inUse;
  const { model, threads } = info.processor;
  const threadsText = `${threads} ${threads === 1 ? 'thread' : 'threads'}`;
  const memory = info.memory;
  const memoryMeta =
    memory.totalBytes !== null
      ? memory.availableBytes !== null
        ? `${formatBytes(memory.totalBytes)}, ${formatBytes(memory.availableBytes)} free`
        : formatBytes(memory.totalBytes)
      : memory.availableBytes !== null
        ? `${formatBytes(memory.availableBytes)} free`
        : 'size not readable here';
  const caramelUse =
    memory.caramelBytes !== null ? `Caramel uses ${formatBytes(memory.caramelBytes)}. ` : '';

  return [
    videoChipRow(info),
    {
      key: 'processor',
      title: 'Processor',
      meta: model ? `${model}, ${threadsText}` : threadsText,
      description: chipInUse
        ? 'Converts sound and reads your library while the chip handles video.'
        : 'Converts video and sound, and reads your library.',
      status: { kind: 'used', label: 'Used' },
    },
    {
      key: 'memory',
      title: 'Memory',
      meta: memoryMeta,
      description: memory.guarded
        ? `${caramelUse}Background work waits when free memory runs low.`
        : `${caramelUse}Background work does not wait for free memory (CARAMEL_LOAD_GUARD=0).`,
      status: memory.guarded
        ? { kind: 'used', label: 'Watched' }
        : { kind: 'unused', label: 'Not watched' },
    },
  ];
}
