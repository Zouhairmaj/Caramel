import { Check, ChevronDown, Info, Lock, Monitor, Tv, AlertCircle } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import {
  useApproveQuickConnect,
  useFindQuickConnectDevice,
  useUsers,
} from '@/api/queries';
import { ApiHttpError, apiErrorMessage } from '@/api/client';
import type { QuickConnectDevice, SessionUser } from '@/api/types';
import {
  QUICK_CONNECT_CODE_LENGTH,
  askedAgo,
  formatCode,
  normalizeCode,
} from '@/lib/quickConnect';

type Notice = {
  tone: 'error' | 'warning' | 'locked';
  text: string;
  /** `locked` only: how long the server keeps Quick Connect paused. */
  lockMs?: number;
};

// The server sends these sentences too; they are kept here for a server that does not.
const NOT_FOUND =
  'No device is waiting for this code. It may have a typo, or it expired after 10 minutes. Check the code on the TV, or start Quick Connect again there.';
const ALREADY_APPROVED =
  "This code is already approved. The device should be signing in. If it isn't, start Quick Connect again on the device to get a new code.";
const LOCKED =
  'Too many wrong codes. For safety, Quick Connect is paused for this account. Try again in 10 minutes.';
/** The server pauses Quick Connect for at most this long after too many wrong codes. */
const LOCK_MS = 10 * 60_000;
/** Ids that tie the code boxes to the line under them, for screen readers. */
const NOTICE_ID = 'quick-connect-notice';
const HELP_ID = 'quick-connect-help';

/** How long the server said to wait (`retryAfterSecs`, CAR-254), else the full pause. */
function lockMsFor(err: ApiHttpError): number {
  const body = err.message.replace(/^API \d+: /, '');
  try {
    const parsed = JSON.parse(body) as { retryAfterSecs?: unknown };
    const secs = parsed.retryAfterSecs;
    if (typeof secs === 'number' && Number.isFinite(secs) && secs > 0) {
      return Math.min(secs * 1000, LOCK_MS);
    }
  } catch {
    // Not JSON: fall through.
  }
  return LOCK_MS;
}

/** The message for a failed lookup or approval, from the server's status. */
function noticeFor(err: unknown): Notice {
  if (err instanceof ApiHttpError) {
    if (err.status === 410) return { tone: 'error', text: apiErrorMessage(err, NOT_FOUND) };
    if (err.status === 409) {
      return { tone: 'warning', text: apiErrorMessage(err, ALREADY_APPROVED) };
    }
    if (err.status === 429) {
      return { tone: 'locked', text: apiErrorMessage(err, LOCKED), lockMs: lockMsFor(err) };
    }
  }
  return {
    tone: 'error',
    text: apiErrorMessage(err, 'Caramel could not check this code. Try again.'),
  };
}

function NoticeLine({ notice }: { notice: Notice }) {
  const color =
    notice.tone === 'warning' ? 'text-[#F0A04B]' : 'text-[#E67B65]';
  const Icon = notice.tone === 'warning' ? Info : notice.tone === 'locked' ? Lock : AlertCircle;
  return (
    <p
      id={NOTICE_ID}
      role="alert"
      className={`flex items-start gap-2.5 text-[13px] leading-[19px] ${color}`}
    >
      <Icon className="mt-0.5 h-4 w-4 shrink-0" />
      {notice.text}
    </p>
  );
}

function CodeInput({
  value,
  onChange,
  invalid,
  disabled,
  describedBy,
}: {
  value: string;
  onChange: (code: string) => void;
  invalid: boolean;
  disabled: boolean;
  /** Id of the line under the boxes (help text or notice). */
  describedBy: string;
}) {
  const refs = useRef<(HTMLInputElement | null)[]>([]);
  // The code as last typed: a box focused right after typing must not see a stale value.
  const latest = useRef(value);
  latest.current = value;
  const focus = (index: number) =>
    refs.current[Math.min(Math.max(index, 0), QUICK_CONNECT_CODE_LENGTH - 1)]?.focus();

  const border = invalid
    ? 'border-[#E67B65] bg-[#E5735C]/[0.08]'
    : disabled
      ? 'border-white/[0.08] bg-white/[0.02]'
      : 'border-white/14 bg-white/[0.04] focus:border-[#E25B13] focus:bg-[#E25B13]/[0.08]';

  return (
    <div className="flex items-center gap-2 sm:gap-2.5" role="group" aria-label="Quick Connect code">
      {Array.from({ length: QUICK_CONNECT_CODE_LENGTH }, (_, index) => (
        <input
          // The six boxes never move: their position is their identity.
          key={index}
          ref={(el) => {
            refs.current[index] = el;
          }}
          type="text"
          inputMode="numeric"
          autoComplete={index === 0 ? 'one-time-code' : 'off'}
          aria-label={`Digit ${index + 1}`}
          disabled={disabled}
          aria-invalid={invalid}
          aria-describedby={describedBy}
          value={value[index] ?? ''}
          onChange={(e) => {
            // Delete or Cut emptied the box: the code stops before it, like Backspace.
            if (e.target.value === '') {
              if (latest.current.length > index) {
                latest.current = latest.current.slice(0, index);
                onChange(latest.current);
              }
              return;
            }
            const typed = normalizeCode(e.target.value);
            if (!typed) return;
            // Typing or pasting fills from this box on.
            const next = normalizeCode(latest.current.slice(0, index) + typed);
            latest.current = next;
            onChange(next);
            focus(next.length);
          }}
          onKeyDown={(e) => {
            if (e.key === 'Backspace') {
              e.preventDefault();
              const current = latest.current;
              const cut = current[index] ? index : index - 1;
              if (cut < 0) return;
              latest.current = current.slice(0, cut);
              onChange(latest.current);
              focus(cut);
            } else if (e.key === 'Delete') {
              e.preventDefault();
              const current = latest.current;
              if (current.length <= index) return;
              latest.current = current.slice(0, index);
              onChange(latest.current);
            } else if (e.key === 'ArrowLeft') {
              focus(index - 1);
            } else if (e.key === 'ArrowRight') {
              focus(index + 1);
            }
          }}
          onFocus={(e) => {
            // Always type in the first empty box.
            if (index > latest.current.length) focus(latest.current.length);
            else e.target.select();
          }}
          className={`h-[54px] w-[44px] rounded-[11px] border text-center text-[24px] font-semibold text-white outline-none sm:h-[60px] sm:w-[52px] sm:text-[26px] ${border} ${
            index === 3 ? 'ml-1.5 sm:ml-2.5' : ''
          } disabled:text-white/35`}
        />
      ))}
    </div>
  );
}

function SignInAs({
  users,
  currentUserId,
  value,
  onChange,
}: {
  users: SessionUser[];
  currentUserId: string;
  value: string;
  onChange: (id: string) => void;
}) {
  return (
    <div className="flex items-center gap-4 border-t border-white/[0.06] px-5 py-4">
      <div className="min-w-0 flex-1">
        <label htmlFor="quick-connect-user" className="block text-[14px] font-medium text-white">
          Sign in as
        </label>
        <p className="mt-0.5 text-[12px] text-white/45">
          Owners can sign a device in for another account.
        </p>
      </div>
      <div className="relative shrink-0">
        <select
          id="quick-connect-user"
          value={value}
          onChange={(e) => onChange(e.target.value)}
          className="h-9 appearance-none rounded-[10px] border border-white/14 bg-white/[0.03] pr-9 pl-3.5 text-[13px] font-medium text-white"
        >
          {users.map((u) => (
            <option key={u.id} value={u.id} className="bg-[#1C1816]">
              {(u.display_name || u.username) + (u.id === currentUserId ? ' (you)' : '')}
            </option>
          ))}
        </select>
        <ChevronDown className="pointer-events-none absolute top-1/2 right-3 h-4 w-4 -translate-y-1/2 text-white/55" />
      </div>
    </div>
  );
}

/**
 * Kite « Quick Connect » (CAR-228): approve the code a TV app shows, after checking which
 * device asked. Sits at the top of Settings › Account.
 */
export function QuickConnectCard({
  initialCode,
  currentUser,
  isAdmin,
}: {
  initialCode: string;
  currentUser: SessionUser;
  isAdmin: boolean;
}) {
  const findDevice = useFindQuickConnectDevice();
  const approve = useApproveQuickConnect();
  const { data: users } = useUsers(isAdmin);

  const [code, setCode] = useState(initialCode);
  const [device, setDevice] = useState<QuickConnectDevice | null>(null);
  const [approvedAs, setApprovedAs] = useState<string | null>(null);
  const [notice, setNotice] = useState<Notice | null>(null);
  const [targetId, setTargetId] = useState(currentUser.id);
  const cardRef = useRef<HTMLDivElement>(null);

  // A link with the code filled in (`/settings?code=…`) lands straight on this card.
  useEffect(() => {
    if (!initialCode) return;
    setCode(initialCode);
    // After the page has laid out (and the router restored its scroll).
    const frame = window.requestAnimationFrame(() =>
      cardRef.current?.scrollIntoView({ block: 'start' }),
    );
    return () => window.cancelAnimationFrame(frame);
  }, [initialCode]);

  const locked = notice?.tone === 'locked';
  const lockMs = locked ? (notice.lockMs ?? LOCK_MS) : 0;
  // The card lifts the pause when the server does (it says how long is left).
  useEffect(() => {
    if (!lockMs) return;
    const timer = window.setTimeout(() => setNotice(null), lockMs);
    return () => window.clearTimeout(timer);
  }, [lockMs]);
  const busy = findDevice.isPending || approve.isPending;
  const accounts = isAdmin && users && users.length > 1 ? users : null;
  const target = accounts?.find((u) => u.id === targetId) ?? currentUser;
  const targetName = target.display_name || target.username;

  const reset = () => {
    setCode('');
    setDevice(null);
    setApprovedAs(null);
    setNotice(null);
  };

  const handleContinue = async (e: React.FormEvent) => {
    e.preventDefault();
    if (code.length !== QUICK_CONNECT_CODE_LENGTH || busy) return;
    setNotice(null);
    try {
      const found = await findDevice.mutateAsync(code);
      if (found.approved) {
        setNotice({ tone: 'warning', text: ALREADY_APPROVED });
        return;
      }
      setDevice(found);
    } catch (err) {
      setNotice(noticeFor(err));
    }
  };

  const handleApprove = async () => {
    if (!device || busy) return;
    setNotice(null);
    try {
      await approve.mutateAsync({
        code: device.code,
        userId: target.id === currentUser.id ? undefined : target.id,
      });
      setApprovedAs(targetName);
    } catch (err) {
      setDevice(null);
      setNotice(noticeFor(err));
    }
  };

  return (
    <div
      ref={cardRef}
      id="quick-connect"
      className="kite-settings-card flex scroll-mt-36 flex-col"
    >
      <div className="flex items-center gap-4 p-5">
        <div className="flex h-11 w-11 shrink-0 items-center justify-center rounded-[12px] bg-[#E25B13]/14">
          <Tv className="h-5 w-5 text-[#F0854C]" strokeWidth={2} />
        </div>
        <div className="min-w-0">
          <p className="text-[18px] font-semibold text-white">Quick Connect</p>
          <p className="mt-0.5 text-[13px] text-white/50">
            Sign in a TV or another device without typing your password on it.
          </p>
        </div>
      </div>

      {approvedAs && device ? (
        <div className="flex flex-wrap items-center gap-4 border-t border-white/[0.06] px-5 py-6">
          <div className="flex h-11 w-11 shrink-0 items-center justify-center rounded-full bg-[#5BC883]/14">
            <Check className="h-[22px] w-[22px] text-[#5BC883]" strokeWidth={2.4} />
          </div>
          <div className="min-w-0 flex-1" role="status">
            <p className="text-[16px] font-semibold text-white">{device.deviceName} approved</p>
            <p className="mt-0.5 text-[13px] text-white/45">
              It signs in as {approvedAs} within a few seconds. You can close this page.
            </p>
          </div>
          <button
            type="button"
            onClick={reset}
            className="h-[38px] shrink-0 rounded-full border border-white/14 px-4 text-[13px] font-medium whitespace-nowrap text-white hover:bg-white/[0.06]"
          >
            Approve another code
          </button>
        </div>
      ) : device ? (
        <div className="flex flex-col gap-3.5 border-t border-white/[0.06] p-5">
          <p className="text-[14px] font-medium text-white">Is this your device?</p>
          <div className="flex flex-wrap items-center gap-4 rounded-[14px] border border-white/10 bg-white/[0.03] p-4">
            <div className="flex h-14 w-14 shrink-0 items-center justify-center rounded-[14px] bg-white/[0.06]">
              <Monitor className="h-[26px] w-[26px] text-white/80" strokeWidth={1.8} />
            </div>
            <div className="min-w-0 flex-1">
              <p className="truncate text-[16px] font-semibold text-white">{device.deviceName}</p>
              <p className="mt-0.5 text-[13px] text-white/50">
                {device.appName} {device.appVersion} · Code {formatCode(device.code)} ·{' '}
                {askedAgo(device.requestedAt)}
              </p>
            </div>
            <div className="flex w-full gap-2.5 sm:w-auto">
              <button
                type="button"
                onClick={reset}
                disabled={busy}
                className="h-11 flex-1 rounded-full border border-white/14 px-5 text-[14px] font-medium whitespace-nowrap text-white hover:bg-white/[0.06] sm:flex-none"
              >
                Not my device
              </button>
              <button
                type="button"
                onClick={() => void handleApprove()}
                disabled={busy}
                className="h-11 flex-1 rounded-full bg-[#E25B13] px-[22px] text-[14px] font-semibold whitespace-nowrap text-white hover:bg-[#F0692A] disabled:opacity-60 sm:flex-none"
              >
                Approve
              </button>
            </div>
          </div>
          <p className="text-[13px] text-white/45">
            Only approve a device you can see in front of you. It signs in as {targetName}.
          </p>
        </div>
      ) : (
        <form
          onSubmit={(e) => void handleContinue(e)}
          className="flex flex-col gap-3.5 border-t border-white/[0.06] p-5"
        >
          <p className={`text-[14px] font-medium ${locked ? 'text-white/45' : 'text-white'}`}>
            Enter the code shown on the device
          </p>
          <div className="flex flex-col gap-4 sm:flex-row sm:items-center sm:gap-5">
            <CodeInput
              value={code}
              onChange={(next) => {
                setCode(next);
                if (notice?.tone !== 'locked') setNotice(null);
              }}
              invalid={notice?.tone === 'error' && code.length === QUICK_CONNECT_CODE_LENGTH}
              disabled={locked}
              describedBy={notice ? NOTICE_ID : HELP_ID}
            />
            <button
              type="submit"
              disabled={locked || busy || code.length !== QUICK_CONNECT_CODE_LENGTH}
              className="h-11 shrink-0 rounded-full bg-[#E25B13] px-[22px] text-[14px] font-semibold whitespace-nowrap text-white hover:bg-[#F0692A] disabled:bg-white/[0.08] disabled:text-white/35"
            >
              Continue
            </button>
          </div>
          {notice ? (
            <NoticeLine notice={notice} />
          ) : (
            <p id={HELP_ID} className="text-[13px] text-white/45">
              On the TV, choose Quick Connect on the sign-in screen to get a 6-digit code. Codes
              last 10 minutes.
            </p>
          )}
        </form>
      )}

      {accounts && !approvedAs && (
        <SignInAs
          users={accounts}
          currentUserId={currentUser.id}
          value={target.id}
          onChange={setTargetId}
        />
      )}
    </div>
  );
}
