import { useEffect, useRef, useState, type FormEvent } from 'react';
import { AlertCircle, ChevronsUpDown } from 'lucide-react';
import { apiErrorCode, apiErrorMessage } from '@/api/client';
import {
  useMissingSubtitles,
  useOpenSubtitlesAccount,
  useSaveOpenSubtitlesAccount,
  useSetMissingSubtitles,
} from '@/api/queries';
import type { MissingSubtitlesSettings, OpenSubtitlesAccount } from '@/api/types';
import { AlertCard } from '@/components/AlertCard';
import { ToggleSwitch } from '@/components/ToggleSwitch';
import {
  MAX_AUTO_LANGUAGES,
  SUBTITLE_LANGUAGE_CHOICES,
  accountView,
  defaultSubtitleLanguage,
  languageName,
  languagesLabel,
  toggleLanguage,
} from '@/lib/onlineSubtitles';

const BUTTON =
  'inline-flex h-[34px] shrink-0 items-center whitespace-nowrap rounded-[9px] border border-white/12 bg-white/[0.06] px-3.5 text-[13px] font-semibold text-white transition-colors hover:bg-white/[0.1] disabled:opacity-50';

/** Username, password, « Connect », and « Remove » for a saved account that stopped working. */
function AccountForm({ account }: { account: OpenSubtitlesAccount }) {
  const save = useSaveOpenSubtitlesAccount();
  const [username, setUsername] = useState(account.username ?? '');
  const [password, setPassword] = useState('');
  const view = accountView(account);
  const wrongPassword = apiErrorCode(save.error) === 'account_refused';
  const problem = !save.error
    ? view.problem
    : wrongPassword
      ? 'OpenSubtitles refused this username or password.'
      : apiErrorMessage(save.error, 'The account could not be changed. Try again in a moment.');
  const field = `h-[34px] w-full min-w-0 rounded-[9px] border bg-white/[0.06] px-3 text-[13px] text-white placeholder:text-white/40 sm:w-[150px] xl:w-[170px] ${
    wrongPassword ? 'border-[#E5706B]' : 'border-white/12'
  }`;

  const submit = (event: FormEvent) => {
    event.preventDefault();
    save.mutate({ username: username.trim(), password });
  };

  return (
    <form
      onSubmit={submit}
      className="flex flex-col gap-3 px-5 py-4 lg:flex-row lg:items-center lg:gap-4"
    >
      <div className="min-w-0 flex-1">
        <p className="text-[14px] font-medium text-white">OpenSubtitles account</p>
        <p className="mt-0.5 text-[12.5px] text-white/45">{view.help}</p>
        {problem && (
          <p
            id="opensubtitles-problem"
            role="alert"
            className="mt-1 text-[12.5px] font-medium text-[#F08A84] [overflow-wrap:anywhere]"
          >
            {problem}
          </p>
        )}
      </div>
      <div className="flex flex-col gap-2.5 sm:flex-row sm:items-center">
        {/* Never the browser's saved Caramel password: this one belongs to another service. */}
        <input
          type="text"
          name="opensubtitles-username"
          autoComplete="off"
          autoCapitalize="none"
          spellCheck={false}
          maxLength={256}
          aria-label="OpenSubtitles username"
          aria-invalid={wrongPassword}
          aria-describedby={problem ? 'opensubtitles-problem' : undefined}
          placeholder="Username"
          value={username}
          onChange={(e) => setUsername(e.target.value)}
          className={field}
        />
        <input
          type="password"
          name="opensubtitles-password"
          autoComplete="new-password"
          maxLength={256}
          aria-label="OpenSubtitles password"
          aria-invalid={wrongPassword}
          aria-describedby={problem ? 'opensubtitles-problem' : undefined}
          placeholder={view.state === 'refused' ? 'New password' : 'Password'}
          value={password}
          onChange={(e) => setPassword(e.target.value)}
          className={field}
        />
        <div className="flex gap-2.5">
          <button
            type="submit"
            disabled={save.isPending || !username.trim() || !password}
            className={BUTTON}
          >
            {save.isPending && save.variables ? 'Connecting…' : 'Connect'}
          </button>
          {view.state === 'refused' && (
            <button
              type="button"
              disabled={save.isPending}
              onClick={() => save.mutate(null)}
              className={BUTTON}
            >
              Remove
            </button>
          )}
        </div>
      </div>
    </form>
  );
}

function ConnectedAccount({ account }: { account: OpenSubtitlesAccount }) {
  const save = useSaveOpenSubtitlesAccount();
  return (
    <div className="flex items-center justify-between gap-4 px-5 py-4">
      <div className="min-w-0">
        <p className="text-[14px] font-medium text-white">OpenSubtitles account</p>
        <p className="mt-0.5 text-[12.5px] text-white/45 [overflow-wrap:anywhere]">
          {accountView(account).help}
        </p>
        {save.error && (
          <p role="alert" className="mt-1 text-[12.5px] font-medium text-[#F08A84]">
            {apiErrorMessage(save.error, 'The account could not be removed. Try again in a moment.')}
          </p>
        )}
      </div>
      <div className="flex shrink-0 flex-col items-end gap-2 sm:flex-row sm:items-center sm:gap-2.5">
        <span className="whitespace-nowrap rounded-full bg-[#5BC883]/[0.12] px-2.5 py-1 text-[12px] font-medium text-[#7FD99A]">
          Connected
        </span>
        <button
          type="button"
          disabled={save.isPending}
          onClick={() => save.mutate(null)}
          aria-label="Remove the OpenSubtitles account"
          className={BUTTON}
        >
          Remove
        </button>
      </div>
    </div>
  );
}

/** A button naming the chosen languages, which opens the list to check or uncheck. */
function LanguagesMenu({
  languages,
  disabled,
  onChange,
}: {
  languages: string[];
  disabled: boolean;
  onChange: (languages: string[]) => void;
}) {
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const button = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    if (!open) return;
    const outside = (event: PointerEvent) => {
      if (!root.current?.contains(event.target as Node)) setOpen(false);
    };
    document.addEventListener('pointerdown', outside);
    return () => document.removeEventListener('pointerdown', outside);
  }, [open]);

  // A language chosen elsewhere (the browser's own) stays in the list, so it can be removed.
  const choices = [...new Set([...SUBTITLE_LANGUAGE_CHOICES, ...languages])]
    .map((code) => ({ code, name: languageName(code) }))
    .sort((a, b) => a.name.localeCompare(b.name));

  return (
    <div
      ref={root}
      className="relative min-w-0 max-w-full"
      onKeyDown={(event) => {
        if (event.key === 'Escape' && open) {
          setOpen(false);
          button.current?.focus();
        }
      }}
      onBlur={(event) => {
        // Tab out of the list closes it; a click inside it keeps the focus there.
        if (event.relatedTarget && !root.current?.contains(event.relatedTarget)) setOpen(false);
      }}
    >
      <button
        ref={button}
        type="button"
        aria-expanded={open}
        aria-label={`Languages: ${languages.map(languageName).join(', ')}`}
        onClick={() => setOpen((value) => !value)}
        className={`${BUTTON} max-w-full gap-2.5`}
      >
        <span className="truncate">{languagesLabel(languages)}</span>
        <ChevronsUpDown className="h-3.5 w-3.5 shrink-0 text-white/50" aria-hidden="true" />
      </button>
      {open && (
        <fieldset className="absolute bottom-full left-0 z-20 mb-2 max-h-[260px] w-[230px] overflow-y-auto rounded-[12px] border border-white/12 bg-[#1E1916] p-1.5 shadow-[0_16px_40px_rgba(0,0,0,0.6)] sm:left-auto sm:right-0">
          <legend className="sr-only">Languages to add</legend>
          <p className="px-2.5 py-1.5 text-[12px] text-white/45">
            Up to {MAX_AUTO_LANGUAGES} languages
          </p>
          {choices.map(({ code, name }) => {
            const checked = languages.includes(code);
            const locked = checked ? languages.length === 1 : languages.length >= MAX_AUTO_LANGUAGES;
            return (
              <label
                key={code}
                className={`flex items-center gap-2.5 rounded-[8px] px-2.5 py-1.5 text-[13px] ${
                  locked ? 'text-white/40' : 'cursor-pointer text-white hover:bg-white/[0.06]'
                }`}
              >
                <input
                  type="checkbox"
                  checked={checked}
                  disabled={locked}
                  onChange={() => {
                    if (!disabled) onChange(toggleLanguage(languages, code));
                  }}
                  className="h-4 w-4 shrink-0 accent-[#E25B13] [color-scheme:dark]"
                />
                {name}
              </label>
            );
          })}
        </fieldset>
      )}
    </div>
  );
}

function AutomaticRows({ settings }: { settings: MissingSubtitlesSettings }) {
  const save = useSetMissingSubtitles();
  const { providers, enabled } = settings;
  const languages = settings.languages.length
    ? settings.languages
    : [defaultSubtitleLanguage(navigator.languages)];
  const services = [
    providers.openSubtitles && 'OpenSubtitles',
    providers.subDl && 'SubDL',
  ].filter(Boolean);
  return (
    <>
      <div className="flex items-center justify-between gap-4 px-5 py-4">
        <div className="min-w-0">
          <p className="text-[14px] font-medium text-white">Add missing subtitles automatically</p>
          <p className="mt-0.5 max-w-[640px] text-[12.5px] text-white/45">
            When a new movie or episode has no subtitles in your languages, Caramel looks for them
            online. This sends its TMDB number to {services.join(' and ')}
            {providers.openSubtitles && ', and a fingerprint of the file to OpenSubtitles'}.
          </p>
        </div>
        <ToggleSwitch
          checked={enabled}
          disabled={save.isPending}
          onChange={(next) => save.mutate({ enabled: next, languages })}
          label="Add missing subtitles automatically"
        />
      </div>
      {enabled && (
        <div className="flex flex-col gap-3 px-5 py-4 sm:flex-row sm:items-center sm:justify-between sm:gap-4">
          <div className="min-w-0">
            <p className="text-[14px] font-medium text-white">Languages</p>
            <p className="mt-0.5 text-[12.5px] text-white/45">
              Caramel downloads each of these languages when it is missing.
            </p>
          </div>
          <LanguagesMenu
            languages={languages}
            disabled={save.isPending}
            onChange={(next) => save.mutate({ enabled: true, languages: next })}
          />
        </div>
      )}
      {save.error && (
        <div className="px-5 py-4">
          <AlertCard icon={AlertCircle} title="Setting not changed">
            {apiErrorMessage(save.error, 'Try again in a moment.')}
          </AlertCard>
        </div>
      )}
    </>
  );
}

/**
 * "Online subtitles" card of Settings > Subtitles & Audio, admins only (CAR-169, Kite page
 * « Sous-titres en ligne », frames F to H): the optional OpenSubtitles account, and the
 * subtitles added on their own to new titles, off by default. Left out of a server without
 * a key for either service: nothing here would work.
 */
export function OnlineSubtitlesCard() {
  const { data: settings } = useMissingSubtitles();
  const { data: account } = useOpenSubtitlesAccount();
  if (!settings || !(settings.providers.openSubtitles || settings.providers.subDl)) return null;
  return (
    <div>
      <p className="mb-2.5 pl-1 text-[13px] font-semibold text-white/55">Online subtitles</p>
      <div className="kite-settings-card divide-y divide-white/[0.07]">
        {account?.available &&
          (accountView(account).state === 'connected' ? (
            <ConnectedAccount account={account} />
          ) : (
            // A new form for another account: the old password is gone.
            <AccountForm key={account.username ?? ''} account={account} />
          ))}
        <AutomaticRows settings={settings} />
      </div>
    </div>
  );
}
