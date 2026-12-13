/**
 * Dev-only data for Settings › Active Streams (`?streams=demo|worst|empty`), to check the
 * screen without a film playing. Never used in a production build.
 */
import type { ActiveStream, ActiveStreams, StreamEvent, StreamSample } from '@/api/types';
import { sendsFileAsIs } from '@/lib/activeStreams';

const now = Date.now();
const ago = (seconds: number) => new Date(now - seconds * 1000).toISOString();

function stream(overrides: Partial<ActiveStream>): ActiveStream {
  return {
    id: crypto.randomUUID(),
    userId: 'u-zouhair',
    userName: 'zouhair',
    avatarColor: '#E25B13',
    itemId: 'i-1',
    title: 'Project Hail Mary',
    subtitle: null,
    posterUrl: null,
    durationSecs: 9364,
    startedAt: ago(2538),
    client: { app: 'Wholphin', version: '1.1.2', device: 'Bedroom TV', os: 'Android TV', osSource: 'detected' },
    network: 'local',
    address: '192.168.31.161',
    delivery: {
      mode: 'remux',
      videoConvertedTo: null,
      dolbyVision: 'p7-to-8.1',
      audioConvertedTo: 'Opus',
      nightMode: false,
      dtsCore: false,
      audioTrack: null,
    },
    source: { video: 'HEVC · 4K · Dolby Vision 7', audio: 'E-AC-3 · 5.1 · eng', subtitleTracks: 3, subtitle: null, fileBitrateMbps: null },
    positionSecs: 2538,
    paused: false,
    bufferAheadSecs: 6,
    bufferSource: 'server',
    preparationSpeed: 0.8,
    bitrateMbps: 42.1,
    sentBytes: 13_300_000_000,
    fallingBehind: true,
    problems: 4,
    ...overrides,
  };
}

const demo: ActiveStreams = {
  streamsPerAccount: 2,
  streams: [
    stream({}),
    stream({
      userId: 'u-sarah',
      userName: 'sarah',
      avatarColor: '#2E6F8E',
      title: 'Spider-Noir',
      subtitle: 'S1 · E3 · The Long Night',
      durationSecs: 2890,
      positionSecs: 1265,
      startedAt: ago(1265),
      client: { app: 'Infuse', version: '8.2', device: 'Living Room', os: 'tvOS', osSource: 'detected' },
      address: '192.168.31.20',
      // Like Hail Mary on Infuse (13/12): direct play with Dolby Vision 7 rewritten as 8.1.
      delivery: { mode: 'direct', videoConvertedTo: null, dolbyVision: 'p7-to-8.1', audioConvertedTo: null, nightMode: false, dtsCore: false, audioTrack: null },
      source: { video: 'HEVC · 4K · Dolby Vision 7', audio: 'TrueHD · 7.1 · Atmos · eng', subtitleTracks: 36, subtitle: 'eng · PGS', fileBitrateMbps: 62.4 },
      sentBytes: 18_400_000_000,
      bufferAheadSecs: null,
      bufferSource: null,
      preparationSpeed: null,
      bitrateMbps: 24.6,
      fallingBehind: false,
      problems: 0,
    }),
    stream({
      userId: 'u-karim',
      userName: 'karim',
      avatarColor: '#4A4FB5',
      title: 'Dune',
      durationSecs: 9331,
      positionSecs: 7110,
      startedAt: ago(4000),
      client: { app: 'Caramel web', version: 'Chrome 143', device: null, os: 'macOS', osSource: 'browser' },
      network: 'tailscale',
      address: '100.101.12.4',
      delivery: { mode: 'remux', videoConvertedTo: null, dolbyVision: null, audioConvertedTo: 'Opus', nightMode: false, dtsCore: false, audioTrack: 1 },
      source: { video: 'HEVC · 4K · HDR10', audio: 'TrueHD · 7.1 · Atmos · eng', subtitleTracks: 4, subtitle: null, fileBitrateMbps: null },
      // Paused: a short buffer is no worry and nothing is being converted.
      paused: true,
      bufferAheadSecs: 14,
      bufferSource: 'player',
      preparationSpeed: 3.7,
      bitrateMbps: 0,
      fallingBehind: false,
      problems: 0,
    }),
  ],
};

const worst: ActiveStreams = {
  streamsPerAccount: 0,
  streams: [
    stream({
      userName: 'aleksandra.wisniewska-kowalczyk-and-family-account-1234567890',
      avatarColor: '#8E2E6F',
      title: 'Dr. Strangelove or: How I Learned to Stop Worrying and Love the Bomb',
      subtitle: null,
      durationSecs: null,
      positionSecs: null,
      client: {
        app: 'Jellyfin Media Player for Samsung Smart TV (Tizen)',
        version: '10.10.7-beta.3+build.20261213',
        device: 'Samsung QE65S95D Salon du rez-de-chaussée (côté fenêtre)',
        os: null,
        osSource: null,
      },
      network: 'internet',
      address: '2a01:cb04:0821:5e00:d1f6:9c3a:41b2:7e10',
      delivery: { mode: 'conversion', videoConvertedTo: 'H.264 (craft-video software)', dolbyVision: 'Dolby Vision sent as HDR10+', audioConvertedTo: 'AAC', nightMode: true, dtsCore: false, audioTrack: 17 },
      source: { video: 'HEVC · 4K · Dolby Vision 7', audio: 'TrueHD · 7.1 · Atmos · Français (Canada, VFQ, commentaire du réalisateur)', subtitleTracks: 38, subtitle: 'Français (Canada, VFQ, commentaire du réalisateur) · PGS · forced · Sous-titres forcés pour les passages en langue étrangère', fileBitrateMbps: 98.7 },
      sentBytes: 1_250_000_000_000,
      bufferAheadSecs: 0,
      preparationSpeed: 0.05,
      bitrateMbps: 312.4,
      problems: 1999,
    }),
    stream({
      userName: 'jo',
      avatarColor: '#2E8540',
      title: '東京物語',
      subtitle: 'S12 · E108 · 第百八話「さよなら、またいつか」',
      posterUrl: '/api/v1/artwork/missing-poster.webp',
      durationSecs: 0,
      positionSecs: 99999,
      paused: true,
      client: { app: 'Kodi', version: null, device: null, os: null, osSource: null },
      network: 'this_computer',
      address: '::1',
      delivery: { mode: null, videoConvertedTo: null, dolbyVision: null, audioConvertedTo: null, nightMode: false, dtsCore: false, audioTrack: null },
      source: { video: null, audio: null, subtitleTracks: 0, subtitle: null, fileBitrateMbps: null },
      bufferAheadSecs: null,
      bufferSource: null,
      preparationSpeed: null,
      bitrateMbps: 0,
      fallingBehind: false,
      problems: 0,
    }),
    ...Array.from({ length: 10 }, (_, i) =>
      // Every other guest in direct play, to see the « sent » graph with a long evening.
      i % 2 === 1
        ? stream({
            userName: `guest${i + 1}`,
            title: `Episode ${i + 1}`,
            delivery: { mode: 'direct', videoConvertedTo: null, dolbyVision: null, audioConvertedTo: null, nightMode: false, dtsCore: false, audioTrack: null },
            bufferAheadSecs: null,
            bufferSource: null,
            preparationSpeed: null,
            fallingBehind: false,
          })
        : stream({ userName: `guest${i + 1}`, title: `Episode ${i + 1}`, fallingBehind: i % 3 === 0, preparationSpeed: 12.5 + i }),
    ),
  ],
};

const empty: ActiveStreams = { streamsPerAccount: 2, streams: [] };

export type StreamsDemo = 'demo' | 'worst' | 'empty';

export function demoStreams(kind: StreamsDemo): ActiveStreams {
  if (kind === 'worst') return worst;
  if (kind === 'empty') return empty;
  return demo;
}

export function demoEvents(kind: StreamsDemo): StreamEvent[] {
  const events: StreamEvent[] = [
    { at: ago(2538), level: 'info', text: 'Playback started on Wholphin', detail: 'Local network · 192.168.31.161' },
    { at: ago(2537), level: 'info', text: 'Delivery: Remux (HLS)', detail: 'video HEVC copied, Dolby Vision P7 → 8.1, audio E-AC-3 → Opus' },
    { at: ago(2530), level: 'info', text: 'Segment 0 ready in 1.9 s', detail: '6 s of film' },
    { at: ago(120), level: 'warning', text: 'Buffer ahead fell below 10 s' },
    { at: ago(64), level: 'problem', text: 'Segment 423 asked again', detail: 'not ready after 10 s' },
    { at: ago(20), level: 'problem', text: 'Preparation slower than the film (0.8×)' },
  ];
  if (kind !== 'worst') return events;
  return Array.from({ length: 2000 }, (_, i) => ({
    at: ago(4000 - i * 2),
    level: (['info', 'warning', 'problem'] as const)[i % 3],
    text: i % 7 === 0 ? 'Audio track changed to TrueHD 7.1 Atmos Français (Canada, VFQ, commentaire du réalisateur) by the player' : `Segment ${i} ready in ${(i % 9) + 0.4} s`,
    detail: i % 2 === 0 ? `${(i % 6) + 1} s of film · audio ${(i % 5) + 0.1} s · video 0.3 s` : undefined,
  }));
}

/** Direct play: no buffer, no preparation, only what was sent (bursts, as Infuse reads). */
function demoSentSamples(count: number, worst: boolean): StreamSample[] {
  return Array.from({ length: count }, (_, i) => ({
    at: ago((count - i) * 5),
    positionSecs: i * 5,
    bufferAheadSecs: null,
    preparationSpeed: null,
    bitrateMbps: i === 0 ? 0 : worst && i % 40 < 6 ? 0 : 118 + 30 * Math.sin(i / 2) + (worst ? 600 * Number(i % 97 === 3) : 0),
    segment: null,
  }));
}

export function demoSamples(kind: StreamsDemo, of?: ActiveStream): StreamSample[] {
  const count = kind === 'worst' ? 8640 : kind === 'empty' ? 0 : 508;
  if (of && sendsFileAsIs(of)) return demoSentSamples(count, kind === 'worst');
  return Array.from({ length: count }, (_, i) => {
    const t = i / Math.max(1, count - 1);
    return {
      at: ago((count - i) * 5),
      positionSecs: i * 5,
      bufferAheadSecs: kind === 'worst' && i % 50 < 5 ? 0 : Math.max(0, 90 * Math.sin(Math.PI * t) + (t > 0.5 ? -60 * (t - 0.5) : 0)),
      preparationSpeed: t > 0.55 ? 0.8 + 0.1 * Math.sin(i) : 1.4 + 0.2 * Math.sin(i / 3),
      bitrateMbps: 40 + 3 * Math.sin(i / 5),
      segment: i,
    };
  });
}
