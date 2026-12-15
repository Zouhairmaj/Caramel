import { useEffect, useState } from 'react';
import { AlertCircle, Check, ChevronsUpDown, Eraser, Lock } from 'lucide-react';
import { useClearListCache, useListCache, useSetListCacheLimit } from '@/api/queries';
import { choiceLabel, describeListCache, type ListCacheUsageState } from '@/lib/listCache';
import { AlertCard } from '@/components/AlertCard';

/** How long the green « Cleared » stays after a click. */
const CLEARED_MS = 4000;

const BAR: Record<ListCacheUsageState, string> = {
  empty: 'bg-transparent',
  normal: 'bg-[#E25B13]',
  full: 'bg-[#E0A23A]',
};

function Stat({ value, label, good }: { value: string; label: string; good?: boolean }) {
  return (
    <div className="min-w-0 flex-1 basis-0 rounded-xl bg-white/[0.04] px-4 py-3">
      <p className={`text-[20px] font-bold tracking-[-0.3px] ${good ? 'text-[#7FD99A]' : 'text-white'}`}>
        {value}
      </p>
      <p className="mt-1 text-[12px] text-white/50">{label}</p>
    </div>
  );
}

/**
 * "Lists for TV apps" card under the hardware card of Settings > Playback, admins only
 * (CAR-352, Kite 5.3k Option 3, states A to H): the memory the lists of the Jellyfin apps
 * may take (Auto, a value, or locked by CARAMEL_LIST_CACHE_MB), what they hold now, and a
 * button to let go of them.
 */
export function ListCacheCard() {
  const { data, isError } = useListCache(true);
  const setLimit = useSetListCacheLimit();
  const clear = useClearListCache();
  const [cleared, setCleared] = useState(false);

  useEffect(() => {
    if (!cleared) return;
    const timer = window.setTimeout(() => setCleared(false), CLEARED_MS);
    return () => window.clearTimeout(timer);
  }, [cleared]);

  // An older server has no such route: nothing to show.
  if (isError || !data) return null;
  const view = describeListCache(data);
  const failed = setLimit.error ?? clear.error;

  let hint: string | null = null;
  if (cleared) hint = "Each list is a bit slower the next time it's opened";
  else if (view.usage.state === 'empty') hint = 'Empty: no TV app asked for a list in the last 5 min';
  else if (view.usage.state === 'full') hint = 'Almost full: a bigger list would be read again each time';
  else hint = 'Lists unused for 5 min are let go';

  return (
    <>
      <p className="-mb-2.5 pl-1 text-[13px] font-semibold text-white/55">Lists for TV apps</p>
      <div className="kite-settings-card divide-y divide-white/[0.06]">
        <div className="flex flex-col gap-3 px-5 py-4 sm:flex-row sm:items-center sm:gap-4">
          <div className="min-w-0 flex-1">
            <p className="text-[14px] font-medium text-white">Memory for lists</p>
            {view.locked ? (
              <p className="mt-0.5 text-[12.5px] text-white/45 [overflow-wrap:anywhere]">
                Set by{' '}
                <code className="font-mono text-[11.5px] text-white/75">{view.locked.variable}</code>{' '}
                when Caramel starts. Remove the variable to choose here.
              </p>
            ) : (
              <p className="mt-0.5 text-[12.5px] text-white/45">
                TV apps get their movie and show lists from here. It's a maximum: nothing is reserved.
              </p>
            )}
          </div>
          <div className="flex shrink-0 flex-wrap items-center gap-3">
            {view.autoHint && (
              <span className="whitespace-nowrap text-[12.5px] text-white/45">{view.autoHint}</span>
            )}
            {view.locked ? (
              <span className="inline-flex h-[34px] items-center gap-2 whitespace-nowrap rounded-[9px] border border-white/[0.06] bg-white/[0.03] pl-3 pr-3.5 text-[13px] font-medium text-white/55">
                <Lock className="h-[13px] w-[13px] text-white/45" aria-hidden="true" />
                {view.locked.value}
              </span>
            ) : (
              <span className="relative inline-flex">
                <select
                  value={view.menuValue}
                  onChange={(e) =>
                    setLimit.mutate(e.target.value === 'auto' ? null : Number(e.target.value))
                  }
                  disabled={setLimit.isPending}
                  aria-label="Memory for lists"
                  className="h-[34px] appearance-none rounded-[9px] border border-white/10 bg-white/[0.06] pl-3.5 pr-9 text-[13px] font-medium text-white disabled:opacity-60"
                >
                  <option value="auto" className="bg-[#1E1916]">
                    {view.autoLabel}
                  </option>
                  {view.choicesMb.map((mb) => (
                    <option key={mb} value={String(mb)} className="bg-[#1E1916]">
                      {choiceLabel(mb)}
                    </option>
                  ))}
                </select>
                <ChevronsUpDown
                  className="pointer-events-none absolute right-3 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-white/50"
                  aria-hidden="true"
                />
              </span>
            )}
          </div>
        </div>

        <div className="flex flex-col gap-2 px-5 py-3.5">
          <div className="flex flex-wrap items-center justify-between gap-x-4 gap-y-2">
            <p className="whitespace-nowrap text-[13px] font-medium text-white">
              In use now <span className="font-normal text-white/50">· {view.usage.text}</span>
            </p>
            <div className="flex min-w-0 items-center gap-3">
              <span
                className={`min-w-0 text-[12px] ${
                  view.usage.state === 'full' && !cleared ? 'font-semibold text-[#F0B04C]' : 'text-white/45'
                }`}
              >
                {hint}
              </span>
              {cleared ? (
                <span className="inline-flex h-7 shrink-0 items-center gap-1.5 whitespace-nowrap rounded-lg bg-[#5BC883]/[0.12] px-3 text-[12.5px] font-semibold text-[#7FD99A]">
                  <Check className="h-[13px] w-[13px]" aria-hidden="true" />
                  Cleared
                </span>
              ) : (
                <button
                  type="button"
                  onClick={() => clear.mutate(undefined, { onSuccess: () => setCleared(true) })}
                  disabled={!view.canClear || clear.isPending}
                  className="inline-flex h-7 shrink-0 items-center gap-1.5 whitespace-nowrap rounded-lg border border-white/12 bg-white/[0.06] px-3 text-[12.5px] font-semibold text-white transition-colors hover:bg-white/[0.1] disabled:border-white/[0.06] disabled:bg-white/[0.02] disabled:text-white/30"
                >
                  <Eraser className="h-[13px] w-[13px]" aria-hidden="true" />
                  Clear
                </button>
              )}
            </div>
          </div>
          <div
            className="h-1.5 overflow-hidden rounded-full bg-white/[0.08]"
            role="progressbar"
            aria-label="Memory used by the lists"
            aria-valuemin={0}
            aria-valuemax={100}
            aria-valuenow={view.usage.percent}
          >
            <div
              className={`h-full rounded-full ${BAR[view.usage.state]}`}
              style={{ width: `${view.usage.percent}%` }}
            />
          </div>
        </div>

        <div className="flex flex-col gap-3 px-5 py-4">
          <div className="flex flex-col gap-3 sm:flex-row">
            <Stat value="0.25 s" label="Lists of 10,000 movies, kept in memory" good />
            <Stat value="0.85 s" label="The same lists, read again each time" />
          </div>
          <p className="text-[12px] text-white/45">{view.footer}</p>
        </div>
      </div>
      {failed && (
        <AlertCard icon={AlertCircle} title="Setting not changed" className="mt-2">
          {failed instanceof Error ? failed.message : 'Try again in a moment.'}
        </AlertCard>
      )}
    </>
  );
}
