/**
 * Settings › Active Streams (`CAR-114`, Kite 5.9 / 5.9a-d, phone M18): who is watching what,
 * how it is sent, whether the server keeps up; Stop, the stream's log and its graph.
 */
import {
  Activity,
  ChartLine,
  Check,
  Copy,
  Download,
  Film,
  HeartPulse,
  Monitor,
  ScrollText,
  Square,
  X,
} from 'lucide-react';
import { useEffect, useId, useMemo, useRef, useState, type ReactNode } from 'react';
import { apiErrorMessage } from '@/api/client';
import {
  useActiveStreams,
  useSetStreamsPerAccount,
  useStopStream,
  useStreamGraph,
  useStreamLogs,
} from '@/api/queries';
import type { ActiveStream, ActiveStreams, StreamEvent, StreamSample } from '@/api/types';
import {
  advice,
  audioLine,
  bitrateLabel,
  bufferState,
  clock,
  deliveryText,
  deviceName,
  duration,
  fileName,
  graphCsv,
  graphReport,
  convertingNow,
  graphSummary,
  sendSummary,
  sendsFileAsIs,
  sizeLabel,
  timeAxis,
  logText,
  networkLabel,
  osLabel,
  playerLabel,
  speedLabel,
  subtitlesLine,
  timeOfDay,
  videoLine,
} from '@/lib/activeStreams';
import { useDialogFocus } from '@/lib/useDialogFocus';
import type { StreamsDemo } from './activeStreamsDemo';

type DemoModule = typeof import('./activeStreamsDemo');

/** Made-up streams for a dev build only: loaded on demand, so never in a production build. */
interface Demo {
  kind: StreamsDemo;
  data: DemoModule;
}

const RED = '#FF6B5E';
const AMBER = '#F2B84B';
const GREEN = '#4CC38A';
const ORANGE = '#F0854C';
/** A value that needs no colour (a paused stream's buffer). */
const NEUTRAL = 'rgba(255,255,255,0.85)';

/** `?streams=demo|worst|empty` in a dev build shows made-up streams (never in production). */
function devDemoKind(): StreamsDemo | null {
  if (!import.meta.env.DEV) return null;
  const value = new URLSearchParams(window.location.search).get('streams');
  return value === 'demo' || value === 'worst' || value === 'empty' ? value : null;
}

function useDevDemo(): { wanted: boolean; demo: Demo | null } {
  const [kind] = useState(devDemoKind);
  const [data, setData] = useState<DemoModule | null>(null);
  useEffect(() => {
    if (import.meta.env.DEV && kind) void import('./activeStreamsDemo').then(setData);
  }, [kind]);
  return { wanted: kind !== null, demo: kind && data ? { kind, data } : null };
}

/** Copies text, also on a plain `http://` address where the Clipboard API is missing. */
async function copyText(text: string): Promise<boolean> {
  try {
    if (navigator.clipboard && window.isSecureContext) {
      await navigator.clipboard.writeText(text);
      return true;
    }
  } catch {
    // Fall back below.
  }
  const area = document.createElement('textarea');
  area.value = text;
  area.setAttribute('readonly', '');
  area.style.position = 'fixed';
  area.style.opacity = '0';
  document.body.appendChild(area);
  area.select();
  let ok = false;
  try {
    ok = document.execCommand('copy');
  } catch {
    ok = false;
  }
  area.remove();
  return ok;
}

function downloadText(text: string, name: string, type: string) {
  const url = URL.createObjectURL(new Blob([text], { type }));
  const link = document.createElement('a');
  link.href = url;
  link.download = name;
  document.body.appendChild(link);
  link.click();
  link.remove();
  window.setTimeout(() => URL.revokeObjectURL(url), 1000);
}

function useCopied(): [boolean, (text: string) => void] {
  const [copied, setCopied] = useState(false);
  const timer = useRef<number | undefined>(undefined);
  const copy = (text: string) => {
    void copyText(text).then((ok) => {
      if (!ok) return;
      setCopied(true);
      window.clearTimeout(timer.current);
      timer.current = window.setTimeout(() => setCopied(false), 2000);
    });
  };
  return [copied, copy];
}

const smallButton =
  'flex h-[30px] items-center justify-center gap-1.5 rounded-[9px] border border-white/12 bg-white/[0.03] px-2.5 text-[12.5px] font-medium text-white/85 transition hover:bg-white/[0.08] hover:text-white disabled:opacity-40';

function Poster({ stream, className }: { stream: ActiveStream; className: string }) {
  const [failed, setFailed] = useState(false);
  if (!stream.posterUrl || failed) {
    return (
      <div
        className={`flex shrink-0 items-center justify-center rounded-[8px] bg-white/[0.06] ${className}`}
        aria-hidden="true"
      >
        <Film className="h-5 w-5 text-white/30" />
      </div>
    );
  }
  return (
    <img
      src={stream.posterUrl}
      alt=""
      loading="lazy"
      onError={() => setFailed(true)}
      className={`shrink-0 rounded-[8px] object-cover ${className}`}
    />
  );
}

function Viewer({ stream }: { stream: ActiveStream }) {
  const letter = (stream.userName.trim().charAt(0) || '?').toUpperCase();
  return (
    <div className="flex min-w-0 items-center gap-2">
      <span className="truncate text-[13px] text-white/80" title={stream.userName}>
        {stream.userName}
      </span>
      <span
        aria-hidden="true"
        className="flex h-6 w-6 shrink-0 items-center justify-center rounded-full text-[11px] font-bold text-white"
        style={{ backgroundColor: stream.avatarColor }}
      >
        {letter}
      </span>
    </div>
  );
}

function Group({ icon, title, children }: { icon: ReactNode; title: string; children: ReactNode }) {
  return (
    <section className="min-w-0 rounded-[12px] bg-white/[0.035] p-3.5">
      <h4 className="flex items-center gap-1.5 text-[12px] text-white/50">
        {icon}
        {title}
      </h4>
      <div className="mt-2.5 space-y-2.5">{children}</div>
    </section>
  );
}

/** A label and a number on one line (bitrate, size). */
function Row({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="flex items-baseline justify-between gap-2">
      <span className="text-[11.5px] text-white/42">{label}</span>
      <span className="text-[13px] tabular-nums text-white/90">{children}</span>
    </div>
  );
}

function Field({ label, children, hint }: { label: string; children: ReactNode; hint?: string }) {
  return (
    <div className="min-w-0">
      <div className="text-[11.5px] text-white/42">
        {label}
        {hint && <span className="text-white/32"> · {hint}</span>}
      </div>
      <div className="mt-0.5 break-words text-[13px] text-white/90">{children}</div>
    </div>
  );
}

function Gauge({
  label,
  hint,
  value,
  color,
  fill,
  tick,
}: {
  label: string;
  hint?: string;
  value: string;
  color: string;
  /** 0 to 1. */
  fill: number;
  /** Mark at this share of the bar (1× on the speed bar). */
  tick?: number;
}) {
  return (
    <div>
      <div className="flex items-baseline justify-between gap-2">
        <span className="text-[11.5px] text-white/42">
          {label}
          {hint && <span className="text-white/32"> · {hint}</span>}
        </span>
        <span className="text-[17px] font-semibold tabular-nums" style={{ color }}>
          {value}
        </span>
      </div>
      <div className="relative mt-1.5 h-[4px] rounded-full bg-white/[0.08]">
        <div
          className="h-full rounded-full"
          style={{ width: `${Math.max(2, Math.min(1, fill) * 100)}%`, backgroundColor: color }}
        />
        {tick !== undefined && (
          <div className="absolute -top-[3px] h-[10px] w-px bg-white/45" style={{ left: `${tick * 100}%` }} />
        )}
      </div>
    </div>
  );
}

function Health({ stream }: { stream: ActiveStream }) {
  const buffer = stream.bufferAheadSecs;
  const speed = stream.preparationSpeed;
  const direct = sendsFileAsIs(stream);
  // Paused, the buffer cannot run out: no colour, nothing to worry about.
  const bufferColor =
    buffer === null
      ? ''
      : stream.paused
        ? NEUTRAL
        : { low: RED, short: AMBER, ok: GREEN }[bufferState(buffer)];
  return (
    <>
      {buffer === null ? (
        <Field label="Buffer ahead">
          {direct ? `Managed by ${stream.client.app}` : 'Not known yet'}
        </Field>
      ) : (
        <Gauge
          label="Buffer ahead"
          hint={stream.paused ? 'paused' : stream.bufferSource === 'server' ? 'estimated' : undefined}
          value={duration(buffer)}
          color={bufferColor}
          fill={buffer / 120}
        />
      )}
      {direct ? null : speed === null ? (
        <Field label="Preparation speed">Waiting for a segment</Field>
      ) : (
        <Gauge
          label="Preparation speed"
          hint="needs 1×"
          value={speedLabel(speed)}
          color={speed < 1 ? RED : GREEN}
          fill={speed / 2}
          tick={0.5}
        />
      )}
      {/* Direct play: nothing is prepared, so what the server sees is what it sends. */}
      {direct && stream.source.fileBitrateMbps !== null && (
        <Row label="Film average">{bitrateLabel(stream.source.fileBitrateMbps)}</Row>
      )}
      <Row label={direct ? 'Sending now' : 'Bitrate'}>{bitrateLabel(stream.bitrateMbps)}</Row>
      <Row label="Sent so far">{sizeLabel(stream.sentBytes)}</Row>
    </>
  );
}

function StreamButtons({
  onStop,
  onLogs,
  onGraph,
  className,
}: {
  onStop: () => void;
  onLogs: () => void;
  onGraph: () => void;
  className: string;
}) {
  return (
    <div className={className}>
      <button type="button" onClick={onStop} className={smallButton}>
        <Square className="h-3 w-3" strokeWidth={2.2} />
        Stop
      </button>
      <button type="button" onClick={onLogs} className={smallButton}>
        <ScrollText className="h-3.5 w-3.5" />
        Logs
      </button>
      <button type="button" onClick={onGraph} className={smallButton}>
        <ChartLine className="h-3.5 w-3.5" />
        Graph
      </button>
    </div>
  );
}

function StreamCard({
  stream,
  onStop,
  onLogs,
  onGraph,
}: {
  stream: ActiveStream;
  onStop: () => void;
  onLogs: () => void;
  onGraph: () => void;
}) {
  const delivery = deliveryText(stream);
  const video = videoLine(stream);
  const audio = audioLine(stream);
  const os = osLabel(stream);
  const tip = advice(stream);
  const position = stream.positionSecs;
  const length = stream.durationSecs && stream.durationSecs > 0 ? stream.durationSecs : null;
  const progress = position !== null && length ? Math.min(1, position / length) : 0;
  return (
    <article
      className={`rounded-[16px] border p-4 md:p-5 ${
        stream.fallingBehind ? 'border-[#FF6B5E]/35 bg-[#FF6B5E]/[0.025]' : 'border-white/[0.08] bg-white/[0.025]'
      }`}
    >
      <div className="grid grid-cols-[64px_minmax(0,1fr)] gap-x-4 md:grid-cols-[76px_minmax(0,1fr)]">
        <div className="flex flex-col gap-2 md:row-span-3">
          <Poster stream={stream} className="h-[96px] w-[64px] md:h-[114px] md:w-[76px]" />
          <StreamButtons
            onStop={onStop}
            onLogs={onLogs}
            onGraph={onGraph}
            className="hidden flex-col gap-1.5 md:flex"
          />
        </div>
        <div className="min-w-0">
          <div className="flex items-start justify-between gap-3">
            <div className="min-w-0">
              <h3 className="text-[16px] font-semibold leading-snug text-white [overflow-wrap:anywhere]">
                {stream.title}
                {stream.subtitle && (
                  <span className="font-normal text-white/45"> {stream.subtitle}</span>
                )}
              </h3>
              <p className="mt-0.5 truncate text-[12.5px] text-white/50">
                {deviceName(stream)} · started {timeOfDay(stream.startedAt)}
                {stream.paused && ' · paused'}
              </p>
            </div>
            <div className="hidden max-w-[40%] md:block">
              <Viewer stream={stream} />
            </div>
          </div>
          <div className="mt-1 md:hidden">
            <Viewer stream={stream} />
          </div>

          <div className="mt-3 flex items-center gap-3">
            <div className="h-[3px] flex-1 rounded-full bg-white/[0.1]">
              <div className="h-full rounded-full bg-white/70" style={{ width: `${progress * 100}%` }} />
            </div>
            <span className="shrink-0 text-[11.5px] tabular-nums text-white/45">
              {position === null ? '–' : clock(length ? Math.min(position, length) : position)}
              {length ? ` / ${clock(length)}` : ''}
            </span>
          </div>
        </div>

      <div className="col-span-2 mt-3.5 grid grid-cols-1 gap-2.5 md:col-span-1 lg:grid-cols-3">
        <Group icon={<Monitor className="h-3.5 w-3.5" />} title="Device">
          <Field label="Player">
            <span className="font-semibold">{playerLabel(stream)}</span>
            {os && <div className="text-[11.5px] text-white/42">{os}</div>}
          </Field>
          <Field label="Network">
            {networkLabel(stream.network)} · <span className="tabular-nums">{stream.address}</span>
          </Field>
        </Group>
        <Group icon={<Film className="h-3.5 w-3.5" />} title="Stream">
          <Field label="Delivery">
            <span className="font-semibold">{delivery.title}</span>
            <div className="text-[11.5px] text-white/42">{delivery.explanation}</div>
          </Field>
          <Field label="Video" hint={video.label}>
            {video.value}
          </Field>
          <Field label="Audio" hint={audio.label}>
            <span style={audio.converted ? { color: ORANGE } : undefined}>{audio.value}</span>
          </Field>
          <Field label="Subtitles">{subtitlesLine(stream)}</Field>
        </Group>
        <Group icon={<HeartPulse className="h-3.5 w-3.5" />} title="Health">
          <Health stream={stream} />
        </Group>
      </div>

      {tip && (
        <p className="col-span-2 mt-3 flex gap-2 text-[12.5px] leading-relaxed text-[#FF9A90] md:col-span-1">
          <Activity className="mt-0.5 h-3.5 w-3.5 shrink-0" />
          {tip}
        </p>
      )}
      </div>

      <StreamButtons
        onStop={onStop}
        onLogs={onLogs}
        onGraph={onGraph}
        className="mt-3.5 grid grid-cols-3 gap-2 md:hidden"
      />
    </article>
  );
}

function Tile({ label, value, unit, color }: { label: string; value: string; unit?: string; color?: string }) {
  return (
    <div className="min-w-0 px-4 py-3.5">
      <div className="text-[12px] text-white/45">{label}</div>
      <div className="mt-1 text-[22px] font-semibold tabular-nums text-white" style={color ? { color } : undefined}>
        {value}
        {unit && <span className="ml-1 text-[13px] font-normal text-white/45">{unit}</span>}
      </div>
    </div>
  );
}

function Summary({ streams }: { streams: ActiveStream[] }) {
  const sending = streams.reduce((sum, s) => sum + s.bitrateMbps, 0);
  const converting = convertingNow(streams);
  const behind = streams.filter((s) => s.fallingBehind).length;
  return (
    <div className="grid grid-cols-2 divide-white/[0.07] rounded-[16px] border border-white/[0.08] bg-white/[0.025] md:grid-cols-4 md:divide-x">
      <Tile label="Streams" value={String(streams.length)} />
      <Tile label="Sending" value={sending >= 100 ? String(Math.round(sending)) : sending.toFixed(1)} unit="Mb/s" />
      <Tile label="Converting" value={String(converting)} />
      <Tile label="Falling behind" value={String(behind)} color={behind > 0 ? RED : undefined} />
    </div>
  );
}

function Limits({ data, demo }: { data: ActiveStreams; demo: boolean }) {
  const setLimit = useSetStreamsPerAccount();
  const options = [0, 1, 2, 3, 4, 5, 6, 8, 10];
  const current = data.streamsPerAccount;
  if (!options.includes(current)) options.push(current);
  return (
    <section className="space-y-2.5">
      <h3 className="text-[13px] text-white/55">Limits</h3>
      <div className="flex flex-wrap items-center justify-between gap-3 rounded-[16px] border border-white/[0.08] bg-white/[0.025] px-4 py-3.5">
        <div className="min-w-0">
          <label htmlFor="streams-per-account" className="text-[14px] font-medium text-white">
            Streams at once, per account
          </label>
          <p className="mt-0.5 text-[12px] text-white/45">
            A new stream beyond this is refused with a message to stop another one first.
          </p>
          {setLimit.isError && (
            <p role="alert" className="mt-1 text-[12px]" style={{ color: RED }}>
              {apiErrorMessage(setLimit.error, 'Could not save the limit.')}
            </p>
          )}
        </div>
        <select
          id="streams-per-account"
          value={current}
          disabled={demo || setLimit.isPending}
          onChange={(e) => setLimit.mutate(Number(e.target.value))}
          className="h-[34px] rounded-[10px] border border-white/14 bg-white/[0.05] px-3 text-[13px] text-white"
        >
          {options
            .sort((a, b) => a - b)
            .map((n) => (
              <option key={n} value={n} className="bg-[#1c1917]">
                {n === 0 ? 'No limit' : `${n} stream${n === 1 ? '' : 's'}`}
              </option>
            ))}
        </select>
      </div>
    </section>
  );
}

function StopDialog({
  stream,
  demo,
  onClose,
}: {
  stream: ActiveStream;
  demo: boolean;
  onClose: () => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const titleId = useId();
  const [message, setMessage] = useState('');
  const stop = useStopStream();
  useDialogFocus(ref, onClose);
  const submit = () => {
    if (demo) {
      onClose();
      return;
    }
    stop.mutate({ id: stream.id, message }, { onSuccess: onClose });
  };
  return (
    <div
      className="fixed inset-0 z-50 flex items-end justify-center bg-[#141110]/75 backdrop-blur-md md:items-center md:px-4"
      onClick={onClose}
    >
      <div
        ref={ref}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        tabIndex={-1}
        className="kite-glass-modal w-full max-w-[460px] rounded-t-[22px] p-6 outline-none md:rounded-[22px]"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-start justify-between gap-4">
          <h2 id={titleId} className="text-[18px] font-semibold text-white">
            Stop this stream?
          </h2>
          <button
            type="button"
            aria-label="Close"
            onClick={onClose}
            className="flex h-8 w-8 shrink-0 items-center justify-center rounded-full text-white/55 hover:bg-white/10 hover:text-white"
          >
            <X className="h-4 w-4" />
          </button>
        </div>
        <p className="mt-2 text-[13px] leading-relaxed text-white/60 [overflow-wrap:anywhere]">
          {stream.userName} stops watching {stream.title} on {deviceName(stream)}. The same
          film on that device can start again in 10 minutes.
        </p>
        <label htmlFor={`${titleId}-message`} className="mt-4 block text-[12px] text-white/52">
          Message <span className="text-white/35">· optional</span>
        </label>
        <textarea
          id={`${titleId}-message`}
          data-autofocus
          value={message}
          maxLength={280}
          rows={3}
          onChange={(e) => setMessage(e.target.value)}
          placeholder="Bedtime, finish it tomorrow"
          className="mt-1.5 w-full resize-none rounded-[12px] border border-white/10 bg-white/[0.06] px-3.5 py-2.5 text-[14px] text-white placeholder:text-white/30"
        />
        <p className="mt-1.5 text-[11.5px] text-white/40">
          Shown in the Caramel web player. Jellyfin apps (Infuse, Wholphin…) show a playback
          error instead.
        </p>
        {stop.isError && (
          <p role="alert" className="mt-2 text-[12.5px]" style={{ color: RED }}>
            {apiErrorMessage(stop.error, 'This stream has already ended.')}
          </p>
        )}
        <div className="mt-5 flex justify-end gap-2.5">
          <button
            type="button"
            onClick={onClose}
            className="h-[38px] rounded-[12px] px-4 text-[13.5px] font-medium text-white/75 hover:bg-white/[0.07] hover:text-white"
          >
            Cancel
          </button>
          <button
            type="button"
            onClick={submit}
            disabled={stop.isPending}
            className="h-[38px] rounded-[12px] bg-[#E5484D] px-4 text-[13.5px] font-semibold text-white hover:bg-[#d93f44] disabled:opacity-60"
          >
            Stop stream
          </button>
        </div>
      </div>
    </div>
  );
}

const LEVEL_COLOR: Record<StreamEvent['level'], string> = {
  info: 'rgba(255,255,255,0.3)',
  warning: AMBER,
  problem: RED,
};

function LogsPanel({
  stream,
  demo,
  onClose,
}: {
  stream: ActiveStream;
  demo: Demo | null;
  onClose: () => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const titleId = useId();
  useDialogFocus(ref, onClose);
  const query = useStreamLogs(demo ? null : stream.id);
  const shown = demo ? stream : (query.data?.stream ?? stream);
  const events = useMemo(
    () => (demo ? demo.data.demoEvents(demo.kind) : (query.data?.events ?? [])),
    [demo, query.data],
  );
  const ended = !demo && query.isError;
  const [filter, setFilter] = useState<'all' | 'problems'>('all');
  const [copied, copy] = useCopied();
  const problems = events.filter((e) => e.level !== 'info').length;
  const visible = (filter === 'all' ? events : events.filter((e) => e.level !== 'info'))
    .slice()
    .reverse();
  const text = () => logText(shown, events);
  return (
    <div className="fixed inset-0 z-50 flex justify-end bg-[#141110]/60" onClick={onClose}>
      <div
        ref={ref}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        tabIndex={-1}
        className="kite-glass-modal flex h-full w-full max-w-[600px] flex-col outline-none"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-start gap-3 border-b border-white/[0.07] px-5 py-4">
          <Poster stream={shown} className="h-[54px] w-[36px] !rounded-[5px]" />
          <div className="min-w-0 flex-1">
            <h2 id={titleId} className="truncate text-[16px] font-semibold text-white">
              Logs · {shown.title}
            </h2>
            <p className="truncate text-[12px] text-white/50">
              {shown.userName} · {deviceName(shown)} · {playerLabel(shown)} · since{' '}
              {timeOfDay(shown.startedAt)}
            </p>
          </div>
          <button
            type="button"
            aria-label="Close"
            onClick={onClose}
            className="flex h-8 w-8 shrink-0 items-center justify-center rounded-full text-white/55 hover:bg-white/10 hover:text-white"
          >
            <X className="h-4 w-4" />
          </button>
        </div>
        <div className="flex flex-wrap items-center gap-2 border-b border-white/[0.07] px-5 py-3">
          <div className="flex rounded-[9px] bg-white/[0.05] p-0.5" role="group" aria-label="Show">
            {(['all', 'problems'] as const).map((f) => (
              <button
                key={f}
                type="button"
                aria-pressed={filter === f}
                onClick={() => setFilter(f)}
                className={`h-[26px] rounded-[7px] px-2.5 text-[12px] font-medium ${
                  filter === f ? 'bg-white/[0.12] text-white' : 'text-white/55 hover:text-white'
                }`}
              >
                {f === 'all' ? 'All' : 'Problems'}
                {f === 'problems' && problems > 0 && (
                  <span className="ml-1 tabular-nums" style={{ color: ORANGE }}>
                    {problems}
                  </span>
                )}
              </button>
            ))}
          </div>
          <span className="ml-auto flex items-center gap-1.5 text-[11.5px] text-white/45">
            <span
              className="h-1.5 w-1.5 rounded-full"
              style={{ backgroundColor: ended ? 'rgba(255,255,255,0.3)' : GREEN }}
            />
            {ended ? 'Stream ended' : 'Following live'}
          </span>
          <button type="button" onClick={() => copy(text())} className={smallButton}>
            {copied ? <Check className="h-3.5 w-3.5" /> : <Copy className="h-3.5 w-3.5" />}
            {copied ? 'Copied' : 'Copy'}
          </button>
          <button
            type="button"
            onClick={() => downloadText(text(), fileName(shown.title, 'txt'), 'text/plain')}
            className={smallButton}
          >
            <Download className="h-3.5 w-3.5" />
            Download
          </button>
        </div>
        <ol className="min-h-0 flex-1 overflow-y-auto px-5 py-2">
          {visible.length === 0 && (
            <li className="py-6 text-center text-[13px] text-white/45">
              {query.isPending && !demo
                ? 'Loading…'
                : filter === 'problems'
                  ? 'No problems so far.'
                  : 'Nothing logged yet.'}
            </li>
          )}
          {visible.map((event, i) => (
            <li
              key={`${event.at}-${i}`}
              className="grid grid-cols-[64px_10px_minmax(0,1fr)] items-baseline gap-2 border-b border-white/[0.05] py-2 text-[12.5px]"
            >
              <span className="tabular-nums text-white/42">{timeOfDay(event.at, true)}</span>
              <span
                aria-label={event.level === 'info' ? undefined : event.level}
                className="h-1.5 w-1.5 translate-y-[-1px] rounded-full"
                style={{ backgroundColor: LEVEL_COLOR[event.level] }}
              />
              <span className="text-white/88 [overflow-wrap:anywhere]">
                {event.text}
                {event.detail && <span className="text-white/42"> · {event.detail}</span>}
              </span>
            </li>
          ))}
        </ol>
      </div>
    </div>
  );
}

/**
 * One point per bucket for a long evening: the lowest buffer and speed, so a stall survives,
 * and the highest bitrate, so the line reaches the Peak tile and the axis fits it.
 */
function bucketed(samples: StreamSample[], max: number): StreamSample[] {
  if (samples.length <= max) return samples;
  const size = Math.ceil(samples.length / max);
  const out: StreamSample[] = [];
  for (let i = 0; i < samples.length; i += size) {
    const bucket = samples.slice(i, i + size);
    const pick = (key: 'bufferAheadSecs' | 'preparationSpeed') => {
      const values = bucket.map((s) => s[key]).filter((v): v is number => v !== null);
      return values.length ? Math.min(...values) : null;
    };
    const sent = Math.max(...bucket.map((s) => s.bitrateMbps));
    out.push({
      ...bucket[bucket.length - 1],
      bufferAheadSecs: pick('bufferAheadSecs'),
      preparationSpeed: pick('preparationSpeed'),
      bitrateMbps: sent,
    });
  }
  return out;
}

function niceMax(value: number, floor: number): number {
  const v = Math.max(floor, value);
  const steps = [60, 120, 180, 300, 600, 900, 1800, 3600];
  return steps.find((s) => s >= v) ?? Math.ceil(v / 600) * 600;
}

function Chart({ samples }: { samples: StreamSample[] }) {
  const W = 840;
  const H = 190;
  const pad = { left: 34, right: 30, top: 10, bottom: 24 };
  const points = bucketed(samples, 600);
  if (points.length < 2) {
    return (
      <div className="flex h-[190px] items-center justify-center text-[13px] text-white/45">
        The first point comes 5 s after the start.
      </div>
    );
  }
  const t0 = new Date(points[0].at).getTime();
  const t1 = new Date(points[points.length - 1].at).getTime();
  const span = Math.max(1, t1 - t0);
  const maxBuffer = niceMax(Math.max(0, ...points.map((p) => p.bufferAheadSecs ?? 0)), 60);
  const maxSpeed = Math.max(2, Math.ceil(Math.max(0, ...points.map((p) => Math.min(p.preparationSpeed ?? 0, 20)))));
  const x = (at: string) => pad.left + ((new Date(at).getTime() - t0) / span) * (W - pad.left - pad.right);
  const yB = (v: number) => pad.top + (1 - v / maxBuffer) * (H - pad.top - pad.bottom);
  const yS = (v: number) => pad.top + (1 - Math.min(v, maxSpeed) / maxSpeed) * (H - pad.top - pad.bottom);
  const path = (key: 'bufferAheadSecs' | 'preparationSpeed', y: (v: number) => number) => {
    let d = '';
    let pen = false;
    for (const p of points) {
      const v = p[key];
      if (v === null) {
        pen = false;
        continue;
      }
      d += `${pen ? 'L' : 'M'}${x(p.at).toFixed(1)},${y(v).toFixed(1)}`;
      pen = true;
    }
    return d;
  };
  const slow = points
    .map((p, i) => ({ p, next: points[i + 1] }))
    .filter(({ p, next }) => next && p.preparationSpeed !== null && p.preparationSpeed < 1);
  const axis = timeAxis(points[0].at, points[points.length - 1].at);
  const lastBuffer = [...points].reverse().find((p) => p.bufferAheadSecs !== null);
  const lastSpeed = [...points].reverse().find((p) => p.preparationSpeed !== null);
  return (
    <svg viewBox={`0 0 ${W} ${H}`} className="h-auto w-full" role="img" aria-label="Buffer ahead and preparation speed over the session">
      {slow.map(({ p, next }) => (
        <rect
          key={p.at}
          x={x(p.at)}
          y={pad.top}
          width={Math.max(0.5, x(next.at) - x(p.at))}
          height={H - pad.top - pad.bottom}
          fill="rgba(255,107,94,0.08)"
        />
      ))}
      {[0, 0.5, 1].map((f) => (
        <g key={f}>
          <text x={pad.left - 6} y={yB(maxBuffer * f) + 3} textAnchor="end" fontSize="10" fill="rgba(255,255,255,0.4)">
            {Math.round(maxBuffer * f)}
          </text>
          <text x={W - pad.right + 6} y={yS(maxSpeed * f) + 3} fontSize="10" fill="rgba(255,255,255,0.4)">
            {Number((maxSpeed * f).toFixed(1))}×
          </text>
        </g>
      ))}
      <line x1={pad.left} x2={W - pad.right} y1={yS(1)} y2={yS(1)} stroke="rgba(255,255,255,0.3)" strokeDasharray="3 4" />
      <line x1={pad.left} x2={W - pad.right} y1={H - pad.bottom} y2={H - pad.bottom} stroke="rgba(255,255,255,0.12)" />
      <path d={path('preparationSpeed', yS)} fill="none" stroke={ORANGE} strokeWidth="1.6" />
      <path d={path('bufferAheadSecs', yB)} fill="none" stroke="rgba(255,255,255,0.85)" strokeWidth="1.6" />
      {lastBuffer?.bufferAheadSecs != null && (
        <circle cx={x(lastBuffer.at)} cy={yB(lastBuffer.bufferAheadSecs)} r="3" fill="white" />
      )}
      {lastSpeed?.preparationSpeed != null && (
        <circle cx={x(lastSpeed.at)} cy={yS(lastSpeed.preparationSpeed)} r="3" fill={ORANGE} />
      )}
      {axis.ticks.map((tick) => (
        <text key={tick.at} x={x(tick.at)} y={H - 6} textAnchor="middle" fontSize="10" fill="rgba(255,255,255,0.4)">
          {tick.label}
        </text>
      ))}
      <text x={W - pad.right} y={H - 6} textAnchor="end" fontSize="10" fill="rgba(255,255,255,0.75)">
        now {axis.now}
      </text>
    </svg>
  );
}

/** A round top for the Mb/s axis: 50, 100, 150, 200, 300, 500… */
function niceMbps(value: number): number {
  const steps = [10, 20, 50, 100, 150, 200, 300, 500, 1000];
  return steps.find((s) => s >= value) ?? Math.ceil(value / 500) * 500;
}

/** Direct play: what was sent, the only thing the server sees of a player that reads the file. */
function SendChart({ samples, average }: { samples: StreamSample[]; average: number | null }) {
  const W = 840;
  const H = 190;
  const pad = { left: 34, right: 30, top: 10, bottom: 24 };
  const points = bucketed(samples, 600);
  if (points.length < 2) {
    return (
      <div className="flex h-[190px] items-center justify-center text-[13px] text-white/45">
        The first point comes 5 s after the start.
      </div>
    );
  }
  const t0 = new Date(points[0].at).getTime();
  const t1 = new Date(points[points.length - 1].at).getTime();
  const span = Math.max(1, t1 - t0);
  const max = niceMbps(Math.max(1, ...points.map((p) => p.bitrateMbps)));
  const x = (at: string) => pad.left + ((new Date(at).getTime() - t0) / span) * (W - pad.left - pad.right);
  const y = (v: number) => pad.top + (1 - Math.min(Math.max(v, 0), max) / max) * (H - pad.top - pad.bottom);
  const line = points.map((p, i) => `${i ? 'L' : 'M'}${x(p.at).toFixed(1)},${y(p.bitrateMbps).toFixed(1)}`).join('');
  const area = `${line}L${x(points[points.length - 1].at).toFixed(1)},${y(0)}L${x(points[0].at).toFixed(1)},${y(0)}Z`;
  const axis = timeAxis(points[0].at, points[points.length - 1].at);
  const last = points[points.length - 1];
  return (
    <svg viewBox={`0 0 ${W} ${H}`} className="h-auto w-full" role="img" aria-label="Megabits per second sent over the session">
      {[0, 0.5, 1].map((f) => (
        <text key={f} x={pad.left - 6} y={y(max * f) + 3} textAnchor="end" fontSize="10" fill="rgba(255,255,255,0.4)">
          {Math.round(max * f)}
        </text>
      ))}
      <text x={W - pad.right + 6} y={y(max) + 3} fontSize="10" fill="rgba(255,255,255,0.4)">
        Mb/s
      </text>
      <line x1={pad.left} x2={W - pad.right} y1={H - pad.bottom} y2={H - pad.bottom} stroke="rgba(255,255,255,0.12)" />
      {average !== null && (
        <line x1={pad.left} x2={W - pad.right} y1={y(average)} y2={y(average)} stroke="rgba(255,255,255,0.3)" strokeDasharray="3 4" />
      )}
      <path d={area} fill="rgba(255,255,255,0.05)" />
      <path d={line} fill="none" stroke="rgba(255,255,255,0.85)" strokeWidth="1.6" strokeLinejoin="round" />
      <circle cx={x(last.at)} cy={y(last.bitrateMbps)} r="3" fill="white" />
      {axis.ticks.map((tick) => (
        <text key={tick.at} x={x(tick.at)} y={H - 6} textAnchor="middle" fontSize="10" fill="rgba(255,255,255,0.4)">
          {tick.label}
        </text>
      ))}
      <text x={W - pad.right} y={H - 6} textAnchor="end" fontSize="10" fill="rgba(255,255,255,0.75)">
        now {axis.now}
      </text>
    </svg>
  );
}

/** `125` / `8.4`, `–` when nothing was sent yet. */
function formatMbps(value: number | null): string {
  if (value === null) return '–';
  return value >= 100 ? String(Math.round(value)) : value.toFixed(1);
}

function GraphModal({
  stream,
  demo,
  onClose,
}: {
  stream: ActiveStream;
  demo: Demo | null;
  onClose: () => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const titleId = useId();
  useDialogFocus(ref, onClose);
  const query = useStreamGraph(demo ? null : stream.id);
  const shown = demo ? stream : (query.data?.stream ?? stream);
  const samples = useMemo(
    () => (demo ? demo.data.demoSamples(demo.kind, stream) : (query.data?.samples ?? [])),
    [demo, query.data, stream],
  );
  const events = useMemo(
    () => (demo ? demo.data.demoEvents(demo.kind) : (query.data?.events ?? [])),
    [demo, query.data],
  );
  const server = demo
    ? { version: '0.5.0-beta.5', os: 'linux', arch: 'aarch64', otherStreams: 2 }
    : query.data?.server;
  const report = useMemo(
    () => graphReport(shown, samples, events, server),
    [shown, samples, events, server],
  );
  const summary = graphSummary(samples);
  const direct = sendsFileAsIs(shown);
  const sent = sendSummary(samples);
  const [copied, copy] = useCopied();
  const lines = report.split('\n');
  const preview = lines.length > 12 ? [...lines.slice(0, 9), '…', lines[lines.length - 1]] : lines;
  const sizeKb = Math.max(1, Math.round(new Blob([report]).size / 1024));
  const lowest = summary.lowestBuffer;
  return (
    <div
      className="fixed inset-0 z-50 flex items-end justify-center bg-[#141110]/75 backdrop-blur-md md:items-center md:px-4"
      onClick={onClose}
    >
      <div
        ref={ref}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        tabIndex={-1}
        className="kite-glass-modal flex max-h-[94vh] w-full max-w-[920px] flex-col overflow-y-auto rounded-t-[22px] outline-none md:rounded-[22px]"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-start gap-3 border-b border-white/[0.07] px-5 py-4">
          <Poster stream={shown} className="h-[54px] w-[36px] !rounded-[5px]" />
          <div className="min-w-0 flex-1">
            <h2 id={titleId} className="truncate text-[16px] font-semibold text-white">
              {shown.title} · whole session
            </h2>
            <p className="truncate text-[12px] text-white/50">
              {shown.userName} · {deviceName(shown)} · {timeOfDay(shown.startedAt)} → now · one
              point every 5 s
            </p>
          </div>
          <button
            type="button"
            aria-label="Close"
            onClick={onClose}
            className="flex h-8 w-8 shrink-0 items-center justify-center rounded-full text-white/55 hover:bg-white/10 hover:text-white"
          >
            <X className="h-4 w-4" />
          </button>
        </div>
        <div className="space-y-4 px-5 py-4">
          {direct ? (
            <>
              <div className="flex flex-wrap gap-x-5 gap-y-1 text-[11.5px] text-white/55">
                <span className="flex items-center gap-1.5">
                  <span className="h-[2px] w-3.5 bg-white/85" /> Sent
                  <span className="text-white/35">(Mb/s, over 20 s)</span>
                </span>
                <span className="flex items-center gap-1.5">
                  <span className="w-3.5 border-t border-dashed border-white/40" /> Average
                </span>
                <span className="text-white/35">
                  Direct play: {shown.client.app} reads the file and keeps its own buffer
                </span>
              </div>
              <SendChart samples={samples} average={sent.averageMbps} />
              <div className="grid grid-cols-2 divide-white/[0.07] rounded-[12px] border border-white/[0.08] md:grid-cols-4 md:divide-x">
                <Tile label="Average sent" value={formatMbps(sent.averageMbps)} unit={sent.averageMbps === null ? undefined : 'Mb/s'} />
                <Tile label="Peak" value={formatMbps(sent.peakMbps)} unit={sent.peakMbps === null ? undefined : 'Mb/s'} />
                <Tile label="Lowest" value={formatMbps(sent.lowestMbps)} unit={sent.lowestMbps === null ? undefined : 'Mb/s'} />
                <Tile label="Points" value={summary.points.toLocaleString('en-US')} />
              </div>
            </>
          ) : (
            <>
            <div className="flex flex-wrap gap-x-5 gap-y-1 text-[11.5px] text-white/55">
              <span className="flex items-center gap-1.5">
                <span className="h-[2px] w-3.5 bg-white/85" /> Buffer ahead
                <span className="text-white/35">(left, seconds)</span>
              </span>
              <span className="flex items-center gap-1.5">
                <span className="h-[2px] w-3.5" style={{ backgroundColor: ORANGE }} /> Preparation speed
                <span className="text-white/35">(right, × playback)</span>
              </span>
              <span className="flex items-center gap-1.5">
                <span className="w-3.5 border-t border-dashed border-white/40" /> 1× = just in time
              </span>
            </div>
            <Chart samples={samples} />
            <div className="grid grid-cols-2 divide-white/[0.07] rounded-[12px] border border-white/[0.08] md:grid-cols-4 md:divide-x">
              <Tile
                label="Lowest buffer"
                value={lowest === null ? '–' : duration(lowest)}
                color={summary.alarming ? RED : undefined}
              />
              <Tile label="Time below 1×" value={summary.secondsBelowOne === 0 ? '0' : duration(summary.secondsBelowOne)} />
              <Tile
                label="Stops to buffer"
                value={summary.stopsToBuffer === 0 ? '0 so far' : String(summary.stopsToBuffer)}
              />
              <Tile label="Points" value={summary.points.toLocaleString('en-US')} />
            </div>
            </>
          )}
          <div>
            <div className="text-[11.5px] text-white/50">
              What Copy puts on the clipboard{' '}
              <span className="text-white/35">· plain text, ready to paste into an AI chat</span>
            </div>
            <pre className="mt-1.5 max-h-[220px] overflow-auto rounded-[12px] bg-black/30 p-3.5 font-mono text-[11.5px] leading-[1.6] text-white/80">
              {preview.join('\n')}
            </pre>
          </div>
          <div className="flex flex-wrap items-center justify-between gap-3">
            <span className="text-[11.5px] text-white/42">
              {summary.points.toLocaleString('en-US')} rows · {sizeKb} KB
            </span>
            <div className="flex gap-2">
              <button
                type="button"
                onClick={() => downloadText(graphCsv(samples, events), fileName(shown.title, 'csv'), 'text/csv')}
                className={smallButton}
              >
                <Download className="h-3.5 w-3.5" />
                Download CSV
              </button>
              <button
                type="button"
                data-autofocus
                onClick={() => copy(report)}
                className="flex h-[30px] items-center gap-1.5 rounded-[9px] bg-white px-3 text-[12.5px] font-semibold text-[#141110] hover:bg-white/90"
              >
                {copied ? <Check className="h-3.5 w-3.5" /> : <Copy className="h-3.5 w-3.5" />}
                {copied ? 'Copied' : 'Copy'}
              </button>
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}

export function ActiveStreamsPanel() {
  const { wanted, demo } = useDevDemo();
  const query = useActiveStreams(!wanted, true);
  const data = demo ? demo.data.demoStreams(demo.kind) : query.data;
  const [stopping, setStopping] = useState<ActiveStream | null>(null);
  const [logsOf, setLogsOf] = useState<ActiveStream | null>(null);
  const [graphOf, setGraphOf] = useState<ActiveStream | null>(null);
  const streams = data?.streams ?? [];

  return (
    <div className="space-y-5">
      <div className="flex flex-wrap items-end justify-between gap-3">
        <div>
          <h2 className="text-[22px] font-semibold tracking-[-0.3px] text-white">Active Streams</h2>
          <p className="mt-1 text-[13px] text-white/50">
            Who is watching right now, and how hard the server works to keep up.
          </p>
        </div>
        <span className="flex items-center gap-1.5 text-[11.5px] text-white/45">
          <span
            className="h-1.5 w-1.5 rounded-full"
            style={{ backgroundColor: query.isError && !demo ? RED : GREEN }}
          />
          {query.isError && !demo ? 'Server not answering' : 'Live · updated every 2 s'}
        </span>
      </div>

      {data && <Summary streams={streams} />}

      {!data && query.isPending && (
        <div className="rounded-[16px] border border-white/[0.08] px-5 py-10 text-center text-[13px] text-white/45">
          Loading…
        </div>
      )}

      {data && streams.length === 0 && (
        <div className="rounded-[16px] border border-white/[0.08] bg-white/[0.02] px-6 py-12 text-center">
          <div className="mx-auto flex h-11 w-11 items-center justify-center rounded-full bg-white/[0.06]">
            <Activity className="h-5 w-5 text-white/45" />
          </div>
          <h3 className="mt-3 text-[15px] font-semibold text-white">Nobody is watching</h3>
          <p className="mx-auto mt-1 max-w-[380px] text-[13px] text-white/50">
            Films played in Caramel or in a Jellyfin app (Infuse, Wholphin, Swiftfin…) show up
            here while they play.
          </p>
        </div>
      )}

      {streams.length > 0 && (
        <section className="space-y-2.5">
          <h3 className="text-[13px] text-white/55">Now playing</h3>
          {streams.map((stream) => (
            <StreamCard
              key={stream.id}
              stream={stream}
              onStop={() => setStopping(stream)}
              onLogs={() => setLogsOf(stream)}
              onGraph={() => setGraphOf(stream)}
            />
          ))}
        </section>
      )}

      {data && <Limits data={data} demo={demo !== null} />}

      {stopping && <StopDialog stream={stopping} demo={demo !== null} onClose={() => setStopping(null)} />}
      {logsOf && <LogsPanel stream={logsOf} demo={demo} onClose={() => setLogsOf(null)} />}
      {graphOf && <GraphModal stream={graphOf} demo={demo} onClose={() => setGraphOf(null)} />}
    </div>
  );
}

/** Number of streams for the Settings tab's count (admins only, refreshed every 15 s). */
export function useStreamCount(enabled: boolean, live: boolean): number {
  const { wanted, demo } = useDevDemo();
  const query = useActiveStreams(enabled && !wanted, live);
  if (demo) return demo.data.demoStreams(demo.kind).streams.length;
  return query.data?.streams.length ?? 0;
}
