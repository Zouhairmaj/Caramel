/**
 * Plain helpers of Settings › Active Streams (`CAR-114`): the words and numbers each card,
 * the log and the graph show, and the text « Copy » puts on the clipboard.
 */
import type { ActiveStream, StreamEvent, StreamNetwork, StreamSample, StreamServer } from '@/api/types';

/** Buffer below this many seconds is shown in red: the player is about to stop. */
export const LOW_BUFFER_SECS = 10;
/** Buffer below this many seconds is shown in amber. */
export const SHORT_BUFFER_SECS = 30;

/** `1:02:10` or `4:05`. */
export function clock(totalSeconds: number): string {
  const total = Math.max(0, Math.round(Number.isFinite(totalSeconds) ? totalSeconds : 0));
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  const mm = h > 0 ? String(m).padStart(2, '0') : String(m);
  return h > 0 ? `${h}:${mm}:${String(s).padStart(2, '0')}` : `${mm}:${String(s).padStart(2, '0')}`;
}

/** `14:05` in the viewer's time zone. */
export function timeOfDay(iso: string, withSeconds = false): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return '';
  const hh = String(date.getHours()).padStart(2, '0');
  const mm = String(date.getMinutes()).padStart(2, '0');
  if (!withSeconds) return `${hh}:${mm}`;
  return `${hh}:${mm}:${String(date.getSeconds()).padStart(2, '0')}`;
}

/** `6 s`, `48 s`, `2 min 10 s`, `1 h 4 min`. */
export function duration(seconds: number): string {
  const s = Math.max(0, Math.round(seconds));
  if (s < 60) return `${s} s`;
  if (s < 3600) {
    const rest = s % 60;
    return rest === 0 ? `${Math.floor(s / 60)} min` : `${Math.floor(s / 60)} min ${rest} s`;
  }
  return `${Math.floor(s / 3600)} h ${Math.floor((s % 3600) / 60)} min`;
}

export function networkLabel(network: StreamNetwork): string {
  switch (network) {
    case 'this_computer':
      return 'This computer';
    case 'local':
      return 'Local network';
    case 'tailscale':
      return 'Remote · Tailscale';
    case 'internet':
      return 'Remote · Internet';
  }
}

/** `Wholphin 1.1.2`. */
export function playerLabel(stream: ActiveStream): string {
  const { app, version } = stream.client;
  if (!version) return app;
  // `Caramel web · Chrome 143`, but `Wholphin 1.1.2`.
  return /^[0-9v]/i.test(version) && !/\s/.test(version) ? `${app} ${version}` : `${app} · ${version}`;
}

/** `Android TV · detected`, `macOS · from the browser`, or `null` when unknown. */
export function osLabel(stream: ActiveStream): string | null {
  const { os, osSource } = stream.client;
  if (!os) return null;
  if (osSource === 'browser') return `${os} · from the browser`;
  return `${os} · detected`;
}

/** The device name the app gave, else the app. */
export function deviceName(stream: ActiveStream): string {
  return stream.client.device?.trim() || stream.client.app;
}

export interface DeliveryText {
  title: string;
  explanation: string;
}

/** `dolbyVision` of a stream (direct play or HLS) whose Dolby Vision 7 is rewritten as 8.1. */
export const DV_P7_TO_81 = 'p7-to-8.1';

export function deliveryText(stream: ActiveStream): DeliveryText {
  switch (stream.delivery.mode) {
    case 'direct':
      return {
        title: 'Direct play',
        explanation:
          stream.delivery.dolbyVision === DV_P7_TO_81
            ? 'Sent directly, Dolby Vision 7 converted to 8.1 on the fly'
            : 'The file is sent as it is',
      };
    case 'remux':
      return {
        title: 'Remux',
        explanation:
          stream.delivery.dolbyVision === DV_P7_TO_81
            ? 'Repackaged for the player, Dolby Vision 7 converted to 8.1 on the fly'
            : 'Repackaged for the player, video untouched',
      };
    case 'conversion':
      return { title: 'Conversion', explanation: 'The video is converted by the server' };
    default:
      return { title: 'Starting', explanation: 'Waiting for the first request' };
  }
}

/** Video line: label (`copied`, `converted`…) and value. */
export function videoLine(stream: ActiveStream): { label: string; value: string } {
  const source = stream.source.video ?? 'Unknown video';
  const { videoConvertedTo, dolbyVision, mode } = stream.delivery;
  if (videoConvertedTo) return { label: 'converted', value: `${source} → ${videoConvertedTo}` };
  if (dolbyVision === DV_P7_TO_81) return { label: 'copied', value: `${source} → 8.1` };
  if (dolbyVision) return { label: 'copied', value: `${source} → ${dolbyVision}` };
  return { label: mode === 'direct' ? 'original' : 'copied', value: source };
}

/** Audio line: label and value. */
export function audioLine(stream: ActiveStream): { label: string; value: string; converted: boolean } {
  const source = stream.source.audio ?? 'Unknown audio';
  const { audioConvertedTo, nightMode, dtsCore } = stream.delivery;
  if (nightMode) return { label: 'converted', value: `${source} → Night mode stereo`, converted: true };
  if (audioConvertedTo) return { label: 'converted', value: `${source} → ${audioConvertedTo}`, converted: true };
  if (dtsCore) return { label: 'copied', value: `${source} → DTS core`, converted: false };
  return {
    label: stream.delivery.mode === 'direct' ? 'original' : 'copied',
    value: source,
    converted: false,
  };
}

export function subtitlesLine(stream: ActiveStream): string {
  const count = stream.source.subtitleTracks;
  if (count === 0) return 'None in the file';
  // The track the player says it shows; apps that never say keep « chosen in the player ».
  return `${stream.source.subtitle ?? 'Chosen in the player'} · ${count} in the file`;
}

/** Streams converting right now: a paused one prepares nothing. */
export function convertingNow(streams: ActiveStream[]): number {
  return streams.filter(
    (s) => !s.paused && Boolean(s.delivery.audioConvertedTo || s.delivery.videoConvertedTo || s.delivery.nightMode),
  ).length;
}

/** Colour state of a buffer: red when about to stop, amber when short, green otherwise. */
export function bufferState(seconds: number): 'low' | 'short' | 'ok' {
  if (seconds < LOW_BUFFER_SECS) return 'low';
  if (seconds < SHORT_BUFFER_SECS) return 'short';
  return 'ok';
}

/** `0.8×` / `3.2×`. */
export function speedLabel(speed: number): string {
  return `${speed >= 10 ? Math.round(speed) : speed.toFixed(1)}×`;
}

/** `512 MB` / `18.4 GB` / `1.25 TB` (decimal units, like a file manager). */
export function sizeLabel(bytes: number): string {
  if (bytes >= 1e12) return `${Number((bytes / 1e12).toPrecision(3))} TB`;
  if (bytes >= 1e9) return `${Number((bytes / 1e9).toPrecision(3))} GB`;
  return `${Math.round(bytes / 1e6)} MB`;
}

export interface TimeTick {
  at: string;
  label: string;
}

/**
 * Time labels for the graph axis (start, a third, two thirds, and the end, « now »), with
 * seconds when the session is under 10 minutes, and never the same label twice.
 */
export function timeAxis(startIso: string, endIso: string): { ticks: TimeTick[]; now: string } {
  const t0 = new Date(startIso).getTime();
  const span = Math.max(0, new Date(endIso).getTime() - t0);
  const withSeconds = span < 10 * 60 * 1000;
  const now = timeOfDay(endIso, withSeconds);
  const seen = new Set([now]);
  const ticks: TimeTick[] = [];
  for (const f of [0, 1 / 3, 2 / 3]) {
    const at = new Date(t0 + f * span).toISOString();
    const label = timeOfDay(at, withSeconds);
    if (seen.has(label)) continue;
    seen.add(label);
    ticks.push({ at, label });
  }
  return { ticks, now };
}

/** `42.1 Mb/s`. */
export function bitrateLabel(mbps: number): string {
  return `${mbps >= 100 ? Math.round(mbps) : mbps.toFixed(1)} Mb/s`;
}

/**
 * Plain advice for a stream that falls behind, or `null`. Says when the buffer runs out
 * when both the buffer and the preparation speed are known.
 */
export function advice(stream: ActiveStream): string | null {
  if (!stream.fallingBehind) return null;
  const speed = stream.preparationSpeed;
  const buffer = stream.bufferAheadSecs;
  let when = '';
  if (speed !== null && speed < 1 && buffer !== null && buffer > 0) {
    when = ` in about ${duration(buffer / (1 - speed))}`;
  }
  if (stream.delivery.nightMode || stream.delivery.audioConvertedTo) {
    return `Audio conversion is slower than the movie, so the player will stop to buffer${when}. Choosing the original audio track in the player avoids it.`;
  }
  if (stream.delivery.videoConvertedTo) {
    return `Video conversion is slower than the movie, so the player will stop to buffer${when}. A player that plays the original video avoids it.`;
  }
  if (buffer !== null && buffer < LOW_BUFFER_SECS) {
    return `The player has almost nothing left to play${when}. The server or the network does not send fast enough.`;
  }
  return `The server prepares the movie slower than it plays, so the player will stop to buffer${when}.`;
}

export interface GraphSummary {
  lowestBuffer: number | null;
  secondsBelowOne: number;
  stopsToBuffer: number;
  points: number;
  /** The player stopped to buffer: only then is the lowest buffer worth a red. */
  alarming: boolean;
}

/** Seconds between two points of the graph (the server takes one every 5 s at most). */
const SAMPLE_SECONDS = 5;

export function graphSummary(samples: StreamSample[]): GraphSummary {
  let lowest: number | null = null;
  let below = 0;
  let stops = 0;
  let empty = false;
  samples.forEach((sample, i) => {
    const buffer = sample.bufferAheadSecs;
    if (buffer !== null) {
      lowest = lowest === null ? buffer : Math.min(lowest, buffer);
      // A stop: the buffer reaches zero after having something.
      const nowEmpty = buffer <= 0.5;
      if (nowEmpty && !empty && i > 0) stops += 1;
      empty = nowEmpty;
    }
    if (sample.preparationSpeed !== null && sample.preparationSpeed < 1) {
      const next = samples[i + 1];
      const step = next
        ? (new Date(next.at).getTime() - new Date(sample.at).getTime()) / 1000
        : SAMPLE_SECONDS;
      below += Number.isFinite(step) && step > 0 ? Math.min(step, 60) : SAMPLE_SECONDS;
    }
  });
  return {
    lowestBuffer: lowest,
    secondsBelowOne: below,
    stopsToBuffer: stops,
    points: samples.length,
    alarming: stops > 0,
  };
}

export interface SendSummary {
  averageMbps: number | null;
  peakMbps: number | null;
  lowestMbps: number | null;
}

/**
 * What was sent, for direct play where the player keeps its own buffer and nothing is
 * prepared. Only the points where something was sent count: a pause, or a player that has
 * read far enough ahead and waits, sends nothing and says nothing about the link.
 */
export function sendSummary(samples: StreamSample[]): SendSummary {
  const sending = samples.map((s) => s.bitrateMbps).filter((v) => v > 0);
  if (sending.length === 0) return { averageMbps: null, peakMbps: null, lowestMbps: null };
  return {
    averageMbps: sending.reduce((sum, v) => sum + v, 0) / sending.length,
    peakMbps: Math.max(...sending),
    lowestMbps: Math.min(...sending),
  };
}

/** What the server converts for this stream, in words: `audio converted to Opus`. */
function conversions(stream: ActiveStream): string[] {
  const { videoConvertedTo, audioConvertedTo, nightMode, dolbyVision, mode } = stream.delivery;
  const out: string[] = [];
  // A converted picture is plain H.264: whatever Dolby Vision mode was asked does not apply.
  if (videoConvertedTo) out.push(`video converted to ${videoConvertedTo}`);
  else if (dolbyVision === DV_P7_TO_81) out.push('Dolby Vision 7 converted to 8.1 on the fly');
  else if (dolbyVision && mode !== 'direct') out.push(`video sent as ${dolbyVision}`);
  if (nightMode) out.push('audio converted to Night mode stereo');
  else if (audioConvertedTo) out.push(`audio converted to ${audioConvertedTo}`);
  return out;
}

function range(values: number[], format: (v: number) => string): string | null {
  if (values.length === 0) return null;
  const lo = format(Math.min(...values));
  const hi = format(Math.max(...values));
  return lo === hi ? lo : `${lo} to ${hi}`;
}

/** One line before the table, so a reader (or an AI) gets the session at a glance. */
export function reportSummary(stream: ActiveStream, samples: StreamSample[]): string {
  const parts = [deliveryText(stream).title];
  const converted = conversions(stream);
  if (converted.length === 0) parts.push('nothing converted');
  else parts.push(...converted, ...(sendsFileAsIs(stream) ? ['nothing else converted'] : []));
  if (sendsFileAsIs(stream)) {
    const sent = sendSummary(samples);
    const rate = range(
      samples.map((s) => s.bitrateMbps).filter((v) => v > 0),
      (v) => String(Math.round(v)),
    );
    parts.push(
      rate && sent.averageMbps !== null
        ? `sent ${rate} Mb/s (${Math.round(sent.averageMbps)} on average)`
        : stream.sentBytes > 0
          ? `sent ${sizeLabel(stream.sentBytes)} so far`
          : 'nothing sent yet',
      'stops to buffer not visible to the server',
    );
  } else {
    const buffer = range(
      samples.map((s) => s.bufferAheadSecs).filter((v): v is number => v !== null),
      (v) => String(Math.round(v)),
    );
    const speed = range(
      samples.map((s) => s.preparationSpeed).filter((v): v is number => v !== null),
      speedLabel,
    );
    if (buffer) parts.push(`buffer ${buffer} s`);
    if (speed) parts.push(`preparation ${speed}`);
    const stops = graphSummary(samples).stopsToBuffer;
    if (samples.length === 0) parts.push('no points yet');
    // Stops are read from the buffer: without one measured, none can be seen.
    else if (!buffer) parts.push('buffer not measured yet');
    else parts.push(stops === 0 ? 'no stops to buffer' : `${stops} stop${stops === 1 ? '' : 's'} to buffer`);
  }
  return `Summary: ${parts.join(', ')}`;
}

/** The player reads the file itself: no buffer to measure, nothing to prepare. */
export function sendsFileAsIs(stream: ActiveStream): boolean {
  return stream.delivery.mode === 'direct';
}

/** The events that happened up to each sample (after the previous one), joined by `; `. */
export function eventsBySample(samples: StreamSample[], events: StreamEvent[]): string[] {
  const sorted = [...events].sort((a, b) => a.at.localeCompare(b.at));
  let next = 0;
  return samples.map((sample, i) => {
    const until = new Date(sample.at).getTime();
    const out: string[] = [];
    while (next < sorted.length) {
      const at = new Date(sorted[next].at).getTime();
      const isLast = i === samples.length - 1;
      if (at > until && !isLast) break;
      out.push(sorted[next].text);
      next += 1;
    }
    return out.join('; ');
  });
}

function csvCell(value: string): string {
  return /[",\n]/.test(value) ? `"${value.replace(/"/g, '""')}"` : value;
}

function num(value: number | null, digits: number): string {
  return value === null || !Number.isFinite(value) ? '' : value.toFixed(digits).replace(/\.?0+$/, '') || '0';
}

/** The table of the graph: one row per point, ready for a spreadsheet. */
export function graphCsv(samples: StreamSample[], events: StreamEvent[]): string {
  const notes = eventsBySample(samples, events);
  const rows = samples.map((s, i) =>
    [
      timeOfDay(s.at, true),
      num(s.bufferAheadSecs, 1),
      num(s.preparationSpeed, 2),
      num(s.bitrateMbps, 1),
      s.segment === null ? '' : String(s.segment),
      csvCell(notes[i]),
    ].join(','),
  );
  return ['time,buffer_ahead_s,prep_speed_x,bitrate_mbps,segment,event', ...rows].join('\n');
}

/** What « Copy » puts on the clipboard: a short header for an AI chat, then the table. */
export function graphReport(
  stream: ActiveStream,
  samples: StreamSample[],
  events: StreamEvent[],
  server?: StreamServer,
): string {
  const delivery = deliveryText(stream);
  const video = videoLine(stream);
  const audio = audioLine(stream);
  const os = stream.client.os ? ` (${stream.client.os}, ${stream.client.osSource === 'browser' ? 'from the browser' : 'detected'})` : '';
  const first = samples[0]?.at ?? stream.startedAt;
  const last = samples[samples.length - 1]?.at ?? stream.startedAt;
  const summary = graphSummary(samples);
  const lines = [
    `Caramel stream report: ${stream.title}${stream.subtitle ? ` ${stream.subtitle}` : ''}`,
    `Viewer: ${stream.userName}, ${deviceName(stream)}, ${playerLabel(stream)}${os}, ${networkLabel(stream.network)}`,
    `Delivery: ${delivery.title}, video ${video.value} (${video.label}), audio ${audio.value} (${audio.label})`,
    ...(server
      ? [
          `Server: Caramel ${server.version} on ${server.os} ${server.arch}, ${server.otherStreams} other stream${server.otherStreams === 1 ? '' : 's'} playing now`,
        ]
      : []),
    `Session ${timeOfDay(first, true)} → ${timeOfDay(last, true)}, one row every ${SAMPLE_SECONDS} s at most, ${summary.points} rows`,
    `${
      sendsFileAsIs(stream)
        ? `Direct play: ${stream.client.app} reads the file and keeps its own buffer, so buffer_ahead_s and prep_speed_x stay empty`
        : 'buffer_ahead_s: seconds of film the player holds ahead; prep_speed_x: film seconds prepared per second (below 1 = slower than playback)'
    }; bitrate_mbps: megabits per second sent, over the last 20 s`,
    reportSummary(stream, samples),
    graphCsv(samples, events),
  ];
  return lines.join('\n');
}

/** The log as plain text (Copy / Download of the Logs panel). */
export function logText(stream: ActiveStream, events: StreamEvent[]): string {
  const header = `Caramel stream log: ${stream.title}${stream.subtitle ? ` ${stream.subtitle}` : ''} · ${stream.userName} · ${deviceName(stream)} · ${playerLabel(stream)}`;
  const lines = events.map((e) => {
    const level = e.level === 'info' ? '' : ` [${e.level}]`;
    return `${timeOfDay(e.at, true)}${level} ${e.text}${e.detail ? ` · ${e.detail}` : ''}`;
  });
  return [header, ...lines].join('\n');
}

/** A file name safe on every system: `caramel-stream-project-hail-mary.csv`. */
export function fileName(title: string, extension: string): string {
  const slug = title
    .normalize('NFKD')
    .replace(/[̀-ͯ]/g, '')
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '')
    .slice(0, 60);
  return `caramel-stream-${slug || 'log'}.${extension}`;
}
