import { AlertCircle, Cpu, MemoryStick, Microchip } from 'lucide-react';
import type { LucideIcon } from 'lucide-react';
import { useHardware, useSetVideoChipEnabled } from '@/api/queries';
import { describeHardware, type HardwareRow, type HardwareStatusKind } from '@/lib/hardware';
import { AlertCard } from '@/components/AlertCard';
import { ToggleSwitch } from '@/components/ToggleSwitch';

const ICONS: Record<HardwareRow['key'], LucideIcon> = {
  videoChip: Microchip,
  processor: Cpu,
  memory: MemoryStick,
};

const PILLS: Record<HardwareStatusKind, { pill: string; dot: string }> = {
  used: { pill: 'bg-[#5BC883]/[0.12] text-[#7FD99A]', dot: 'bg-[#5BC883]' },
  off: { pill: 'bg-[#F0A04B]/[0.12] text-[#F0B45C]', dot: 'bg-[#F0A04B]' },
  unused: { pill: 'bg-white/[0.07] text-white/60', dot: 'bg-white/40' },
};

function StatusPill({ kind, label }: { kind: HardwareStatusKind; label: string }) {
  const style = PILLS[kind];
  return (
    <span
      className={`inline-flex h-7 shrink-0 items-center gap-[7px] whitespace-nowrap rounded-full px-3 text-[12.5px] font-semibold ${style.pill}`}
    >
      <span className={`h-[7px] w-[7px] shrink-0 rounded-full ${style.dot}`} aria-hidden="true" />
      {label}
    </span>
  );
}

function Row({
  row,
  first,
  onToggle,
  toggling,
}: {
  row: HardwareRow;
  first: boolean;
  onToggle: (next: boolean) => void;
  toggling: boolean;
}) {
  const Icon = ICONS[row.key];
  return (
    <div className={first ? '' : 'border-t border-white/[0.06]'}>
      <div className="flex items-start gap-4 px-5 py-4 sm:items-center">
        <span className="flex h-[38px] w-[38px] shrink-0 items-center justify-center rounded-[10px] bg-white/[0.06]">
          <Icon className="h-[18px] w-[18px] text-white/75" aria-hidden="true" />
        </span>
        <div className="min-w-0 flex-1">
          <p className="text-[14px] font-medium text-white [overflow-wrap:anywhere]">
            {row.title} <span className="font-normal text-white/45">· {row.meta}</span>
          </p>
          <p className="mt-0.5 text-[12.5px] text-white/45">{row.description}</p>
          {/* On a phone the pill goes under the text, which keeps the full width. */}
          <div className="mt-2 sm:hidden">
            <StatusPill kind={row.status.kind} label={row.status.label} />
          </div>
        </div>
        <div className="hidden sm:block">
          <StatusPill kind={row.status.kind} label={row.status.label} />
        </div>
      </div>
      {row.toggle && (
        <div className="-mt-1 flex items-center gap-4 pb-4 pl-5 pr-5 sm:pl-[74px]">
          <div className="min-w-0 flex-1">
            <p className="text-[14px] font-medium text-white">{row.toggle.title}</p>
            <p className="mt-0.5 text-[12.5px] text-white/45">{row.toggle.description}</p>
          </div>
          <ToggleSwitch
            checked={row.toggle.checked}
            onChange={onToggle}
            label={row.toggle.title}
            disabled={row.toggle.locked || toggling}
          />
        </div>
      )}
      {row.why && (
        <div className="mx-5 mb-4 flex sm:ml-[74px] flex-col gap-1.5 rounded-[10px] border border-white/[0.06] bg-white/[0.04] px-3.5 py-3 text-[13px] text-white/65">
          {row.why.lines.map((line) => (
            <p key={line} className="[overflow-wrap:anywhere]">
              {line}
            </p>
          ))}
          {row.why.code?.map((line) => (
            <code key={line} className="font-mono text-[12px] text-[#F0854C]">
              {line}
            </code>
          ))}
          {row.why.link && (
            <a
              href={row.why.link.href}
              target="_blank"
              rel="noreferrer"
              className="w-fit whitespace-nowrap text-[13px] font-semibold text-[#F0854C] hover:underline"
            >
              {row.why.link.label} →
            </a>
          )}
        </div>
      )}
    </div>
  );
}

/**
 * "This server" card at the top of Settings > Playback, admins only (CAR-320, Kite 5.3h to
 * 5.3j): the video chip, the processor and the memory Caramel found, and whether it uses each.
 */
export function HardwareCard() {
  const { data, isPending, isError } = useHardware(true);
  const setChip = useSetVideoChipEnabled();

  // An older server has no such route: nothing to show.
  if (isError) return null;

  return (
    <>
      <p className="-mb-2.5 flex items-center gap-2 pl-1 text-[13px] font-semibold text-white/55">
        This server
        <span className="rounded-md bg-white/[0.07] px-2 py-0.5 text-[11px] font-semibold text-white/50">
          Admins only
        </span>
      </p>
      <div className="kite-settings-card">
        {isPending || !data ? (
          <p className="px-5 py-4 text-[13px] text-white/45">Looking for a video chip…</p>
        ) : (
          describeHardware(data).map((row, index) => (
            <Row
              key={row.key}
              row={row}
              first={index === 0}
              onToggle={(next) => setChip.mutate(next)}
              toggling={setChip.isPending}
            />
          ))
        )}
      </div>
      {setChip.isError && (
        <AlertCard icon={AlertCircle} title="Setting not changed" className="mt-2">
          {setChip.error instanceof Error ? setChip.error.message : 'Try again in a moment.'}
        </AlertCard>
      )}
      <p className="pl-1 text-[12.5px] text-white/45">
        The video chip is looked for once per start: restart Caramel after changing its hardware or Docker settings.
      </p>
    </>
  );
}
