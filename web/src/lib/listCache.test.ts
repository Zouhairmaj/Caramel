import { describe, expect, it } from 'vitest';
import type { ListCacheSettings } from '@/api/types';
import { describeListCache, LIST_CACHE_CHOICES_MB } from './listCache';

const GIB = 1024 * 1024 * 1024;
const MIB = 1024 * 1024;

function settings(over: Partial<ListCacheSettings>): ListCacheSettings {
  return {
    source: 'auto',
    limitBytes: 120 * MIB,
    autoBytes: 120 * MIB,
    usedBytes: 18 * MIB,
    memoryBytes: 16 * GIB,
    ...over,
  };
}

describe('describeListCache', () => {
  it('shows Auto on a 16 GB machine with what is in use', () => {
    const view = describeListCache(settings({}));
    expect(view.menuValue).toBe('auto');
    expect(view.autoLabel).toBe('Auto · 120 MB');
    expect(view.locked).toBeNull();
    expect(view.usage).toEqual({ text: '18 MB of 120 MB', percent: 15, state: 'normal' });
    expect(view.canClear).toBe(true);
    expect(view.footer).toBe('Auto: 15 MB per full 2 GB of memory, from 15 to 120 MB. This server has 16 GB, so 120 MB.');
  });

  it('shows a value chosen in Settings and what Auto would give', () => {
    const view = describeListCache(settings({ source: 'chosen', limitBytes: 256 * MIB }));
    expect(view.menuValue).toBe('256');
    expect(view.autoHint).toBe('Auto would be 120 MB');
    expect(view.usage.text).toBe('18 MB of 256 MB');
    expect(view.footer).toBe('Chosen by you. Pick Auto in the menu to go back.');
  });

  it('keeps a saved value that is not one of the choices in the menu', () => {
    const view = describeListCache(settings({ source: 'chosen', limitBytes: 100 * MIB }));
    expect(view.menuValue).toBe('100');
    expect(view.choicesMb).toEqual([...LIST_CACHE_CHOICES_MB, 100].sort((a, b) => a - b));
  });

  it('locks the menu when the variable decides', () => {
    const view = describeListCache(settings({ source: 'environment', limitBytes: 64 * MIB }));
    expect(view.locked).toEqual({ value: '64 MB', variable: 'CARAMEL_LIST_CACHE_MB=64' });
    expect(view.footer).toBe('Auto would be 120 MB on this server (16 GB).');
  });

  it('warns when the lists almost fill their memory, on a small NAS', () => {
    const view = describeListCache(
      settings({ limitBytes: 15 * MIB, autoBytes: 15 * MIB, usedBytes: 14.6 * MIB, memoryBytes: 2 * GIB }),
    );
    expect(view.usage.state).toBe('full');
    expect(view.usage.percent).toBe(97);
    expect(view.footer).toContain('This server has 2 GB, so 15 MB.');
  });

  it('says the lists are empty and turns Clear off', () => {
    const view = describeListCache(settings({ usedBytes: 0 }));
    expect(view.usage).toEqual({ text: '0 MB of 120 MB', percent: 0, state: 'empty' });
    expect(view.canClear).toBe(false);
  });

  it('shows less than a megabyte without rounding it to zero', () => {
    const usage = describeListCache(settings({ usedBytes: 300 * 1024 })).usage;
    expect(usage.text).toBe('< 1 MB of 120 MB');
    expect(usage.percent).toBe(1);
  });

  it('does not round the memory up past what Auto counted', () => {
    const view = describeListCache(settings({ memoryBytes: 15.6 * GIB, limitBytes: 105 * MIB, autoBytes: 105 * MIB }));
    expect(view.footer).toContain('This server has 15.6 GB, so 105 MB.');
  });

  it('says so when the memory is unknown', () => {
    const view = describeListCache(settings({ memoryBytes: null, limitBytes: 15 * MIB, autoBytes: 15 * MIB }));
    expect(view.footer).toBe('Auto: 15 MB per full 2 GB of memory, from 15 to 120 MB. Memory unknown here, so 15 MB.');
  });
});
