import { describe, expect, it } from 'vitest';
import type { ActiveStream, StreamEvent, StreamSample } from '@/api/types';
import {
  advice,
  audioLine,
  bufferState,
  clock,
  duration,
  eventsBySample,
  fileName,
  graphCsv,
  graphReport,
  graphSummary,
  osLabel,
  videoLine,
} from './activeStreams';

function stream(overrides: Partial<ActiveStream> = {}): ActiveStream {
  return {
    id: 's1',
    userId: 'u1',
    userName: 'zouhair',
    avatarColor: '#E25B13',
    itemId: 'i1',
    title: 'Project Hail Mary',
    subtitle: null,
    posterUrl: null,
    durationSecs: 9364,
    startedAt: '2026-12-13T13:58:02Z',
    client: { app: 'Wholphin', version: '1.1.2', device: 'Bedroom TV', os: 'Android TV', osSource: 'detected' },
    network: 'local',
    address: '192.168.31.161',
    delivery: {
      mode: 'remux',
      videoConvertedTo: null,
      dolbyVision: 'Dolby Vision 8.1',
      audioConvertedTo: 'Opus',
      nightMode: false,
      dtsCore: false,
      audioTrack: null,
    },
    source: { video: 'HEVC · 4K · Dolby Vision 7', audio: 'E-AC-3 · 5.1', subtitleTracks: 2 },
    positionSecs: 2538,
    paused: false,
    bufferAheadSecs: 6,
    bufferSource: 'server',
    preparationSpeed: 0.8,
    bitrateMbps: 42.1,
    fallingBehind: true,
    problems: 3,
    ...overrides,
  };
}

const sample = (at: string, buffer: number | null, speed: number | null, segment: number | null = null): StreamSample => ({
  at,
  positionSecs: null,
  bufferAheadSecs: buffer,
  preparationSpeed: speed,
  bitrateMbps: 40,
  segment,
});

describe('active streams text', () => {
  it('formats clocks and durations like a player', () => {
    expect(clock(2538)).toBe('42:18');
    expect(clock(9364)).toBe('2:36:04');
    expect(clock(-3)).toBe('0:00');
    expect(duration(6)).toBe('6 s');
    expect(duration(130)).toBe('2 min 10 s');
    expect(duration(120)).toBe('2 min');
  });

  it('says where the OS comes from', () => {
    expect(osLabel(stream())).toBe('Android TV · detected');
    expect(osLabel(stream({ client: { app: 'Caramel web', version: null, device: null, os: 'macOS', osSource: 'browser' } }))).toBe(
      'macOS · from the browser',
    );
    expect(osLabel(stream({ client: { app: 'Kodi', version: null, device: null, os: null, osSource: null } }))).toBeNull();
  });

  it('names what is converted', () => {
    expect(videoLine(stream())).toEqual({ label: 'copied', value: 'HEVC · 4K · Dolby Vision 7 → Dolby Vision 8.1' });
    expect(audioLine(stream())).toEqual({ label: 'converted', value: 'E-AC-3 · 5.1 → Opus', converted: true });
    const direct = stream({ delivery: { ...stream().delivery, mode: 'direct', audioConvertedTo: null, dolbyVision: null } });
    expect(audioLine(direct).label).toBe('original');
    expect(videoLine(direct).label).toBe('original');
  });

  it('colours the buffer by state only', () => {
    expect(bufferState(6)).toBe('low');
    expect(bufferState(20)).toBe('short');
    expect(bufferState(130)).toBe('ok');
  });

  it('gives advice only to a stream that falls behind, with when the buffer runs out', () => {
    expect(advice(stream())).toContain('Audio conversion is slower than the movie');
    expect(advice(stream())).toContain('in about 30 s');
    expect(advice(stream({ fallingBehind: false }))).toBeNull();
  });

  it('builds a safe file name', () => {
    expect(fileName('Amélie: Le Fabuleux Destin', 'csv')).toBe('caramel-stream-amelie-le-fabuleux-destin.csv');
    expect(fileName('東京物語', 'txt')).toBe('caramel-stream-log.txt');
  });
});

describe('graph', () => {
  const samples = [
    sample('2026-12-13T13:58:05Z', 6, 1.4, 0),
    sample('2026-12-13T13:58:10Z', 0, 0.9, 1),
    sample('2026-12-13T13:58:15Z', 4, 0.8, 2),
    sample('2026-12-13T13:58:20Z', 0, 1.2, 3),
  ];
  const events: StreamEvent[] = [
    { at: '2026-12-13T13:58:02Z', level: 'info', text: 'Playback started' },
    { at: '2026-12-13T13:58:12Z', level: 'problem', text: 'Segment 2 asked again, "slow"' },
  ];

  it('sums the time below 1× and counts the stops', () => {
    expect(graphSummary(samples)).toEqual({ lowestBuffer: 0, secondsBelowOne: 10, stopsToBuffer: 2, points: 4 });
    expect(graphSummary([])).toEqual({ lowestBuffer: null, secondsBelowOne: 0, stopsToBuffer: 0, points: 0 });
  });

  it('puts each event on the next point', () => {
    expect(eventsBySample(samples, events)).toEqual(['Playback started', '', 'Segment 2 asked again, "slow"', '']);
  });

  it('copies a CSV table with a header an AI can read', () => {
    const csv = graphCsv(samples, events).split('\n');
    expect(csv[0]).toBe('time,buffer_ahead_s,prep_speed_x,bitrate_mbps,segment,event');
    expect(csv).toHaveLength(5);
    expect(csv[3].endsWith(',2,"Segment 2 asked again, ""slow"""')).toBe(true);
    const report = graphReport(stream(), samples, events, {
      version: '0.5.0-beta.5',
      os: 'linux',
      arch: 'aarch64',
      otherStreams: 1,
    });
    expect(report).toContain('Server: Caramel 0.5.0-beta.5 on linux aarch64, 1 other stream playing now');
    expect(report.split('\n')[0]).toBe('Caramel stream report: Project Hail Mary');
    expect(report).toContain('Wholphin 1.1.2 (Android TV, detected), Local network');
    expect(report).toContain('time,buffer_ahead_s');
  });
});
