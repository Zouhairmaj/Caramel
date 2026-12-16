import { describe, expect, it } from 'vitest';
import type { ActiveStream, StreamEvent, StreamSample } from '@/api/types';
import {
  advice,
  audioLine,
  bufferState,
  deliveryText,
  sizeLabel,
  subtitlesLine,
  timeAxis,
  convertingNow,
  clock,
  duration,
  eventsBySample,
  fileName,
  graphCsv,
  graphReport,
  graphSummary,
  reportSummary,
  sendSummary,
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
    source: { video: 'HEVC · 4K · Dolby Vision 7', audio: 'E-AC-3 · 5.1', subtitleTracks: 2, subtitle: null, fileBitrateMbps: null },
    positionSecs: 2538,
    paused: false,
    bufferAheadSecs: 6,
    bufferSource: 'server',
    preparationSpeed: 0.8,
    bitrateMbps: 42.1,
    sentBytes: 0,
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

  it('says when direct play still rewrites Dolby Vision', () => {
    const direct = stream({ delivery: { ...stream().delivery, mode: 'direct', audioConvertedTo: null, dolbyVision: null } });
    expect(deliveryText(direct).explanation).toBe('The file is sent as it is');
    const p7 = stream({ delivery: { ...direct.delivery, dolbyVision: 'p7-to-8.1' } });
    expect(deliveryText(p7)).toEqual({ title: 'Direct play', explanation: 'Sent directly, Dolby Vision 7 converted to 8.1 on the fly' });
  });

  it('names the subtitle track the player shows', () => {
    const source = stream().source;
    expect(subtitlesLine(stream())).toBe('Chosen in the player · 2 in the file');
    expect(subtitlesLine(stream({ source: { ...source, subtitle: 'eng · PGS' } }))).toBe('eng · PGS · 2 in the file');
    expect(subtitlesLine(stream({ source: { ...source, subtitle: 'Off' } }))).toBe('Off · 2 in the file');
    expect(subtitlesLine(stream({ source: { ...source, subtitleTracks: 0 } }))).toBe('None in the file');
  });

  it('writes sizes like a file manager', () => {
    expect(sizeLabel(0)).toBe('0 MB');
    expect(sizeLabel(512_000_000)).toBe('512 MB');
    expect(sizeLabel(18_400_000_000)).toBe('18.4 GB');
    expect(sizeLabel(1_250_000_000_000)).toBe('1.25 TB');
  });

  it('colours the buffer by state only', () => {
    expect(bufferState(6)).toBe('low');
    expect(bufferState(20)).toBe('short');
    expect(bufferState(130)).toBe('ok');
  });

  it('counts a paused stream as converting nothing', () => {
    const converting = stream();
    expect(convertingNow([converting, stream({ paused: true })])).toBe(1);
    expect(
      convertingNow([stream({ delivery: { ...converting.delivery, audioConvertedTo: null, nightMode: false } })]),
    ).toBe(0);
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
    expect(graphSummary(samples)).toMatchObject({ lowestBuffer: 0, secondsBelowOne: 10, stopsToBuffer: 2, points: 4 });
    // 8 s at the lowest without a stop is a normal web player start, not a problem.
    expect(graphSummary(samples).alarming).toBe(true);
    expect(graphSummary([sample('2026-12-13T19:09:05Z', 12.7, 4.5), sample('2026-12-13T19:09:10Z', 8, 4.6)]).alarming).toBe(false);
    expect(graphSummary([])).toEqual({ lowestBuffer: null, secondsBelowOne: 0, stopsToBuffer: 0, points: 0, alarming: false });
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
    expect(report).toContain('Summary: Remux, video sent as Dolby Vision 8.1, audio converted to Opus, buffer 0 to 6 s, preparation 0.8× to 1.4×, 2 stops to buffer\ntime,');
  });
});

describe('graph time axis', () => {
  it('shows seconds on a short session and never the same label twice', () => {
    // Hail Mary, 13/12: 19:04:58 → 19:07:13 drew 19:04, 19:05, 19:05.
    const labels = (a: string, b: string) => timeAxis(a, b).ticks.map((t) => t.label);
    expect(labels('2026-12-13T19:04:58', '2026-12-13T19:07:13')).toEqual(['19:04:58', '19:05:43', '19:06:28']);
    expect(timeAxis('2026-12-13T19:04:58', '2026-12-13T19:07:13').now).toBe('19:07:13');
    expect(labels('2026-12-13T07:00:00', '2026-12-13T19:00:00')).toEqual(['07:00', '11:00', '15:00']);
    // Under a few seconds the ticks would repeat, and match « now »: keep what differs.
    expect(labels('2026-12-13T19:00:00', '2026-12-13T19:00:01')).toEqual(['19:00:00']);
  });
});

describe('graph in direct play', () => {
  const direct = stream({
    client: { app: 'Infuse-Direct', version: '8.5.12', device: 'Apple TV', os: 'tvOS', osSource: 'detected' },
    delivery: { mode: 'direct', videoConvertedTo: null, dolbyVision: 'p7-to-8.1', audioConvertedTo: null, nightMode: false, dtsCore: false, audioTrack: null },
    bufferAheadSecs: null,
    bufferSource: null,
    preparationSpeed: null,
    bitrateMbps: 125,
    fallingBehind: false,
    problems: 0,
  });
  const sent = (at: string, mbps: number): StreamSample => ({
    at,
    positionSecs: null,
    bufferAheadSecs: null,
    preparationSpeed: null,
    bitrateMbps: mbps,
    segment: null,
  });
  const samples = [
    sent('2026-12-13T19:04:58Z', 0),
    sent('2026-12-13T19:05:03Z', 148.1),
    sent('2026-12-13T19:05:08Z', 100),
    sent('2026-12-13T19:05:13Z', 20),
    // Paused, or Infuse waiting with enough read ahead: nothing sent, not a slow link.
    sent('2026-12-13T19:05:18Z', 0),
  ];

  it('sums up what was sent, leaving out the points that sent nothing', () => {
    expect(sendSummary(samples)).toEqual({ averageMbps: 268.1 / 3, peakMbps: 148.1, lowestMbps: 20 });
    expect(sendSummary([sent('2026-12-13T19:04:58Z', 0)])).toEqual({ averageMbps: null, peakMbps: null, lowestMbps: null });
  });

  it('tells an AI why buffer and speed are empty', () => {
    const report = graphReport(direct, samples, []);
    expect(report).toContain('Direct play: Infuse-Direct reads the file and keeps its own buffer');
    expect(report).toContain('bitrate_mbps: megabits per second sent, over the last 20 s');
    expect(report).not.toContain('prep_speed_x: film seconds prepared per second');
    expect(report).toContain('Summary: Direct play, Dolby Vision 7 converted to 8.1 on the fly, nothing else converted, sent 20 to 148 Mb/s (89 on average), stops to buffer not visible to the server');
  });
});


describe('report summary (CAR-333)', () => {
  it('says when a remux turns Dolby Vision 7 into 8.1 on its own', () => {
    const remux = stream({
      delivery: { mode: 'remux', videoConvertedTo: null, dolbyVision: 'p7-to-8.1', audioConvertedTo: null, nightMode: false, dtsCore: false, audioTrack: null },
    });
    expect(deliveryText(remux).explanation).toBe('Repackaged for the player, Dolby Vision 7 converted to 8.1 on the fly');
    expect(reportSummary(remux, [])).toContain('Remux, Dolby Vision 7 converted to 8.1 on the fly');
  });

  const hlsPoint = (at: string, buffer: number | null): StreamSample => ({
    at,
    positionSecs: null,
    bufferAheadSecs: buffer,
    preparationSpeed: null,
    bitrateMbps: 0,
    segment: null,
  });

  it('does not call a converted picture Dolby Vision', () => {
    const converted = stream({
      delivery: {
        mode: 'conversion',
        videoConvertedTo: 'H.264 (software)',
        dolbyVision: 'Dolby Vision 8.1',
        audioConvertedTo: null,
        nightMode: false,
        dtsCore: false,
        audioTrack: null,
      },
    });
    const summary = reportSummary(converted, []);
    expect(summary).toContain('video converted to H.264 (software)');
    expect(summary).not.toContain('Dolby Vision');
  });

  it('says how much a direct play sent before any bitrate is measured', () => {
    const direct = stream({
      delivery: { mode: 'direct', videoConvertedTo: null, dolbyVision: null, audioConvertedTo: null, nightMode: false, dtsCore: false, audioTrack: null },
      sentBytes: 734_003_200,
    });
    expect(reportSummary(direct, [])).toContain(`sent ${sizeLabel(734_003_200)} so far`);
    expect(reportSummary({ ...direct, sentBytes: 0 }, [])).toContain('nothing sent yet');
  });

  it('does not claim no stops when no buffer was measured', () => {
    const summary = reportSummary(stream(), [hlsPoint('2026-12-13T19:00:00Z', null), hlsPoint('2026-12-13T19:00:05Z', null)]);
    expect(summary).not.toContain('no stops to buffer');
    expect(summary).toContain('buffer not measured yet');
    expect(reportSummary(stream(), [hlsPoint('2026-12-13T19:00:00Z', 8)])).toContain('no stops to buffer');
  });
});
