import { describe, expect, it } from 'vitest';
import type { HardwareInfo } from '@/api/types';
import { describeHardware, formatBytes } from './hardware';

const GIB = 1024 * 1024 * 1024;
const MIB = 1024 * 1024;

function info(chip: Partial<HardwareInfo['videoChip']>): HardwareInfo {
  return {
    videoChip: {
      backend: null,
      name: null,
      inUse: false,
      onByDefault: false,
      enabled: false,
      setByEnvironment: false,
      appliesAfterRestart: false,
      problem: null,
      failures: [],
      ...chip,
    },
    processor: { model: 'Apple M2 Pro', threads: 10 },
    memory: { totalBytes: 16 * GIB, availableBytes: 9.2 * GIB, caramelBytes: 31 * MIB, guarded: true },
  };
}

describe('describeHardware', () => {
  it('shows a Mac chip in use, with the processor and memory', () => {
    const [chip, cpu, memory] = describeHardware(
      info({ backend: 'VideoToolbox', name: 'Apple M2 Pro', inUse: true, onByDefault: true, enabled: true }),
    );
    expect(chip.meta).toBe('Apple M2 Pro');
    expect(chip.status).toEqual({ kind: 'used', label: 'Used for conversions' });
    expect(chip.toggle?.checked).toBe(true);
    expect(cpu.meta).toBe('Apple M2 Pro, 10 threads');
    expect(cpu.description).toContain('while the chip handles video');
    expect(memory.meta).toBe('16 GB, 9.2 GB free');
    expect(memory.description).toMatch(/^Caramel uses 31 MB\./);
    expect(memory.status.label).toBe('Watched');
  });

  it('offers the switch for an untested chip that is off', () => {
    const [chip] = describeHardware(info({ backend: 'VA-API', name: 'Intel' }));
    expect(chip.status).toEqual({ kind: 'off', label: 'Found, turned off' });
    expect(chip.toggle).toMatchObject({ checked: false, locked: false });
    expect(chip.toggle?.description).toContain('only been tested on Mac chips');
  });

  it('locks the switch when the environment decides', () => {
    const [chip] = describeHardware(info({ backend: 'NVENC', name: 'NVIDIA', setByEnvironment: true }));
    expect(chip.toggle?.locked).toBe(true);
    expect(chip.toggle?.description).toContain('CARAMEL_TRANSCODE_HW');
  });

  it('says a Synology switch applies at the next start', () => {
    const [chip] = describeHardware(info({ name: 'Intel', appliesAfterRestart: true, enabled: true }));
    expect(chip.status).toEqual({ kind: 'off', label: 'On at next start' });
    expect(chip.toggle?.description).toContain('Package Center');
  });

  it('explains a container that was not given the chip', () => {
    const [chip] = describeHardware(info({ problem: 'containerWithoutDevice' }));
    expect(chip.status).toEqual({ kind: 'unused', label: 'Not used' });
    expect(chip.toggle).toBeUndefined();
    expect(chip.why?.lines.join(' ')).toContain('/dev/dri');
    expect(chip.why?.link?.href).toContain('/docs/install/docker#video-chip');
  });

  it('lists the driver errors when the chip refused', () => {
    const [chip] = describeHardware(
      info({ problem: 'driverFailed', name: 'AMD', failures: ['VA-API: permission denied'] }),
    );
    expect(chip.status.label).toBe('Not usable');
    expect(chip.why?.lines).toEqual(['VA-API: permission denied']);
  });

  it('copes with a system that hides its memory and model', () => {
    const bare = info({ problem: 'noChip' });
    bare.processor = { model: null, threads: 1 };
    bare.memory = { totalBytes: null, availableBytes: null, caramelBytes: null, guarded: false };
    const [chip, cpu, memory] = describeHardware(bare);
    expect(chip.meta).toBe('none found');
    expect(chip.why).toBeUndefined();
    expect(cpu.meta).toBe('1 thread');
    expect(memory.meta).toBe('size not readable here');
    expect(memory.status).toEqual({ kind: 'unused', label: 'Not watched' });
  });
});

describe('formatBytes', () => {
  it('rounds to what a person reads', () => {
    expect(formatBytes(31 * MIB)).toBe('31 MB');
    expect(formatBytes(1024)).toBe('1 MB');
    expect(formatBytes(9.24 * GIB)).toBe('9.2 GB');
    expect(formatBytes(31.6 * GIB)).toBe('32 GB');
    expect(formatBytes(2048 * GIB)).toBe('2 TB');
  });
});
