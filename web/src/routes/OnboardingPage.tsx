import { useQuery, useQueryClient } from '@tanstack/react-query';
import { useNavigate } from '@tanstack/react-router';
import {
  ArrowLeft,
  ArrowRight,
  Check,
  Eye,
  EyeOff,
  Folder,
  FolderPlus,
  FolderSearch,
  LoaderCircle,
  X,
} from 'lucide-react';
import { useCallback, useEffect, useRef, useState } from 'react';
import { ApiHttpError, apiErrorMessage, caramelApi } from '@/api/client';
import { useCompleteOnboarding, useServerStatus } from '@/api/queries';
import type { LibraryScanStatus, ScanJobStatus } from '@/api/types';
import { CaramelLogo } from '@/components/BrandMarks';
import { FolderPicker, useBrowseFolder } from '@/components/FolderPicker';
import { PosterWall } from '@/components/PosterWall';

// First-run onboarding (Kite « Onboarding », CAR-150): O.1 welcome with the poster wall,
// O.2 admin account, O.3 media folders, O.4 scan, then Home opens by itself.

type Step = 'welcome' | 'account' | 'folders' | 'scan';

const USERNAME_PATTERN = /^[a-z0-9._-]+$/;
const MIN_PASSWORD = 8;
/** Home opens this long after the scan is done, so the last state can be seen. */
const DONE_REDIRECT_MS = 1500;

interface MediaFolder {
  path: string;
  counting: boolean;
  count: number | null;
  truncated: boolean;
  error: string | null;
}

const formatNumber = (n: number) => n.toLocaleString('en-US');

/** `/volume1/Movies/` → `/volume1/Movies` (a root stays as it is). */
function normalizePath(raw: string): string {
  const trimmed = raw.trim();
  if (trimmed.length > 1 && /[\\/]$/.test(trimmed) && !/^[A-Za-z]:\\$/.test(trimmed)) {
    return trimmed.replace(/[\\/]+$/, '');
  }
  return trimmed;
}

const capitalize = (text: string) => text.charAt(0).toUpperCase() + text.slice(1);

function folderName(path: string): string {
  const parts = path.split(/[\\/]/).filter(Boolean);
  return parts[parts.length - 1] ?? path;
}

export function OnboardingPage() {
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const status = useServerStatus();
  const completeOnboarding = useCompleteOnboarding();
  const [step, setStep] = useState<Step>('welcome');

  // Account
  const [username, setUsername] = useState('');
  const [password, setPassword] = useState('');
  const [confirm, setConfirm] = useState('');
  const [showPassword, setShowPassword] = useState(false);
  const [showConfirm, setShowConfirm] = useState(false);
  const [accountTried, setAccountTried] = useState(false);

  // Folders
  const [folders, setFolders] = useState<MediaFolder[]>([]);
  const [draftPath, setDraftPath] = useState('');
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // What already exists on the server, so a retry after a failure does not redo it.
  const accountCreated = useRef(false);
  const addedPaths = useRef(new Set<string>());

  // Onboarding already done (bookmark, back button): nothing to set up here.
  useEffect(() => {
    if (step === 'welcome' && status.data?.apiConnected && status.data.onboardingCompleted) {
      void navigate({ to: '/' });
    }
  }, [step, status.data, navigate]);

  const usernameOk = USERNAME_PATTERN.test(username);
  const passwordOk = password.length >= MIN_PASSWORD;
  const confirmOk = confirm.length > 0 && confirm === password;

  const addFolder = (raw: string) => {
    const path = normalizePath(raw);
    if (!path) return;
    if (folders.some((f) => f.path === path)) {
      setDraftPath('');
      return;
    }
    setFolders((list) => [
      ...list,
      { path, counting: true, count: null, truncated: false, error: null },
    ]);
    setDraftPath('');
    setError(null);
    caramelApi
      .countVideos(path)
      .then((res) =>
        setFolders((list) =>
          list.map((f) =>
            f.path === path
              ? { ...f, counting: false, count: res.count, truncated: res.truncated }
              : f,
          ),
        ),
      )
      .catch((err: unknown) =>
        setFolders((list) =>
          list.map((f) =>
            f.path === path
              ? {
                  ...f,
                  counting: false,
                  // An older server without the count, or setup from another device
                  // (403: folders are only readable from Caramel's own computer until
                  // the admin exists): just no number, the folder is still added.
                  error:
                    err instanceof ApiHttpError && err.status === 403
                      ? null
                      : capitalize(apiErrorMessage(err, '')) || null,
                }
              : f,
          ),
        ),
      );
  };

  // Finder / Explorer when the browser runs on the server's computer, else the server's
  // folder list (PR #145).
  const folderBrowse = useBrowseFolder(addFolder);

  const removeFolder = (path: string) => {
    setFolders((list) => list.filter((f) => f.path !== path));
  };

  const startScan = async () => {
    if (folders.length === 0 || submitting) return;
    if (folders.some((f) => f.error)) {
      setError('Remove the folders Caramel cannot open, then start the scan.');
      return;
    }
    setSubmitting(true);
    setError(null);
    try {
      if (!accountCreated.current) {
        try {
          // Account only: the folders follow, then one scan covers them all.
          await completeOnboarding.mutateAsync({
            username,
            password,
            libraryName: '',
            libraryType: 'movie',
            libraryPath: '',
          });
        } catch (err) {
          // Created by an earlier try whose answer was lost: sign in with it instead.
          if (!(err instanceof ApiHttpError && err.status === 409)) throw err;
          await caramelApi.login(username, password);
        }
        accountCreated.current = true;
        void queryClient.invalidateQueries();
      }
      for (const folder of folders) {
        if (addedPaths.current.has(folder.path)) continue;
        await caramelApi.addLibrary({
          name: folderName(folder.path),
          type: 'movie',
          path: folder.path,
        });
        addedPaths.current.add(folder.path);
      }
      await caramelApi.startScanAll();
      setStep('scan');
    } catch (err) {
      setError(
        apiErrorMessage(err, err instanceof Error ? err.message : 'Unable to start the scan.'),
      );
    } finally {
      setSubmitting(false);
    }
  };

  const goHome = useCallback(() => {
    void queryClient.invalidateQueries();
    void navigate({ to: '/' });
  }, [queryClient, navigate]);

  if (step === 'welcome') {
    return <WelcomeStep version={status.data?.version} onStart={() => setStep('account')} />;
  }

  return (
    <div className="relative flex min-h-screen w-full flex-col bg-[#141110] text-[#FAF5EC]">
      <StepsBar step={step} />

      {step === 'account' && (
        <form
          className="mx-auto mt-[92px] flex w-[480px] max-w-[calc(100%-48px)] flex-col pb-24"
          onSubmit={(e) => {
            e.preventDefault();
            setAccountTried(true);
            if (usernameOk && passwordOk && confirmOk) setStep('folders');
          }}
        >
          <h1 className="text-[34px] leading-[40px] font-extrabold tracking-[-0.9px]">
            Create your admin account
          </h1>
          <p className="mt-3 text-[15px] leading-6 text-[#FAF5EC]/60">
            This account manages the server: libraries, users and settings. Accounts for family
            and friends come later, in Settings › Users.
          </p>

          <div className="mt-9 flex flex-col gap-5">
            <Field label="Username" htmlFor="onb-username">
              <input
                id="onb-username"
                autoFocus
                value={username}
                onChange={(e) => setUsername(e.target.value.toLowerCase())}
                autoComplete="username"
                autoCapitalize="none"
                spellCheck={false}
                className={inputClass(accountTried && !usernameOk)}
              />
              <Hint tone={accountTried && !usernameOk ? 'error' : 'neutral'}>
                Lowercase letters, numbers, dots, dashes and underscores.
              </Hint>
            </Field>

            <Field label="Password" htmlFor="onb-password">
              <PasswordInput
                id="onb-password"
                value={password}
                onChange={setPassword}
                visible={showPassword}
                onToggle={() => setShowPassword((v) => !v)}
                invalid={accountTried && !passwordOk}
              />
              <Hint
                tone={passwordOk ? 'ok' : accountTried ? 'error' : 'neutral'}
                check={passwordOk}
              >
                At least {MIN_PASSWORD} characters
              </Hint>
            </Field>

            <Field label="Confirm password" htmlFor="onb-confirm">
              <PasswordInput
                id="onb-confirm"
                value={confirm}
                onChange={setConfirm}
                visible={showConfirm}
                onToggle={() => setShowConfirm((v) => !v)}
                invalid={(accountTried || confirm.length > 0) && !confirmOk && confirm !== ''}
              />
              {confirmOk ? (
                <Hint tone="ok" check>
                  Passwords match
                </Hint>
              ) : confirm.length > 0 || accountTried ? (
                <Hint tone="error">
                  {confirm.length > 0 ? "Passwords don't match" : 'Type the password again'}
                </Hint>
              ) : null}
            </Field>
          </div>

          <div className="mt-9 flex items-center justify-between">
            <BackButton onClick={() => setStep('welcome')} />
            <PrimaryButton type="submit">Continue</PrimaryButton>
          </div>
        </form>
      )}

      {step === 'account' && (
        <p className="absolute inset-x-0 bottom-10 text-center text-[12px] text-[#FAF5EC]/[0.38]">
          Stored on this server only. Caramel has no cloud account.
        </p>
      )}

      {step === 'folders' && (
        <div className="mx-auto mt-[92px] flex w-[520px] max-w-[calc(100%-48px)] flex-col pb-24">
          <h1 className="text-[34px] leading-[40px] font-extrabold tracking-[-0.9px]">
            Add your media folders
          </h1>
          <p className="mt-3 text-[15px] leading-6 text-[#FAF5EC]/60">
            Pick the folders on this server that hold your films and shows. Caramel sorts movies
            and TV shows on its own, so one folder can hold both.
          </p>

          <div className="mt-8 flex flex-col overflow-hidden rounded-2xl border border-[#FAF5EC]/[0.08] bg-[#1A1513]">
            {folders.map((folder) => (
              <div
                key={folder.path}
                className="flex h-16 items-center gap-3.5 border-b border-[#FAF5EC]/[0.07] pr-2.5 pl-4"
              >
                <div className="flex h-9 w-9 shrink-0 items-center justify-center rounded-[10px] bg-[#E25B13]/[0.14]">
                  <Folder className="h-[18px] w-[18px] text-[#F0854C]" strokeWidth={2} />
                </div>
                <div className="flex min-w-0 flex-1 flex-col">
                  <span
                    className="truncate font-mono text-[14px] text-[#FAF5EC]"
                    title={folder.path}
                  >
                    {folder.path}
                  </span>
                  <span
                    className={`mt-[3px] truncate text-[12px] ${
                      folder.error ? 'text-[#FF6B5E]' : 'text-[#FAF5EC]/45'
                    }`}
                  >
                    {folderCountLabel(folder)}
                  </span>
                </div>
                {!addedPaths.current.has(folder.path) && (
                  <button
                    type="button"
                    onClick={() => removeFolder(folder.path)}
                    aria-label={`Remove ${folder.path}`}
                    className="flex h-8 w-8 shrink-0 items-center justify-center rounded-full text-[#FAF5EC]/45 transition hover:bg-[#FAF5EC]/[0.06] hover:text-[#FAF5EC]"
                  >
                    <X className="h-4 w-4" strokeWidth={2} />
                  </button>
                )}
              </div>
            ))}

            <form
              className="flex items-center gap-2.5 py-3.5 pr-3.5 pl-4"
              onSubmit={(e) => {
                e.preventDefault();
                addFolder(draftPath);
              }}
            >
              <label className="flex h-11 min-w-0 flex-1 items-center gap-2.5 rounded-[10px] border border-[#FAF5EC]/10 bg-[#141110] px-3.5 focus-within:border-[#E25B13]">
                <FolderPlus className="h-4 w-4 shrink-0 text-[#FAF5EC]/40" strokeWidth={2} />
                <input
                  value={draftPath}
                  onChange={(e) => setDraftPath(e.target.value)}
                  onBlur={() => draftPath.trim() && addFolder(draftPath)}
                  placeholder="Type a path, e.g. /volume1/Kids"
                  spellCheck={false}
                  autoCapitalize="none"
                  aria-label="Folder path"
                  className="w-full min-w-0 bg-transparent font-mono text-[13px] text-[#FAF5EC] outline-none placeholder:text-[#FAF5EC]/35 focus-visible:shadow-none"
                />
              </label>
              <button
                type="button"
                onClick={() => void folderBrowse.browse()}
                disabled={folderBrowse.waitingForNative}
                className="flex h-11 shrink-0 items-center gap-2 rounded-[22px] border border-[#FAF5EC]/[0.22] px-[18px] text-[14px] font-semibold text-[#FAF5EC] transition hover:border-[#FAF5EC]/40 hover:bg-[#FAF5EC]/[0.04] disabled:opacity-60"
              >
                <FolderSearch className="h-4 w-4" strokeWidth={2} />
                {folderBrowse.waitingForNative ? 'Choosing…' : 'Browse…'}
              </button>
            </form>
          </div>

          <p className="mt-3.5 text-[12px] leading-[18px] text-[#FAF5EC]/45">
            Files stay where they are. You can change folders later in Settings › Library.
          </p>

          {error && <p className="mt-4 text-[13px] text-[#FF6B5E]">{error}</p>}

          <div className="mt-9 flex items-center justify-between">
            {accountCreated.current ? (
              <span />
            ) : (
              <BackButton onClick={() => setStep('account')} />
            )}
            <div className="flex items-center gap-4">
              <span className="text-[13px] whitespace-nowrap text-[#FAF5EC]/45">
                {folders.length === 1 ? '1 folder' : `${folders.length} folders`}
              </span>
              <PrimaryButton
                onClick={() => void startScan()}
                disabled={folders.length === 0 || submitting}
              >
                {submitting ? 'Starting…' : 'Start scan'}
              </PrimaryButton>
            </div>
          </div>
        </div>
      )}

      {step === 'scan' && <ScanStep onGoHome={goHome} />}

      {folderBrowse.pickerOpen && (
        <FolderPicker
          initialPath={draftPath || folders[folders.length - 1]?.path}
          onClose={folderBrowse.closePicker}
          onSelect={(picked) => {
            folderBrowse.closePicker();
            addFolder(picked);
          }}
        />
      )}
    </div>
  );
}

function folderCountLabel(folder: MediaFolder): string {
  if (folder.error) return folder.error;
  if (folder.counting) return 'Counting video files…';
  if (folder.count === null) return 'Ready to scan';
  const n = formatNumber(folder.count);
  if (folder.truncated) return `${n}+ video files found`;
  return folder.count === 1 ? '1 video file found' : `${n} video files found`;
}

/* ------------------------------------------------------------------ O.1 Welcome */

/** Empty poster wall: how often and how many times to ask the server again. */
const WALL_RETRY_MS = 8_000;
const WALL_RETRIES = 8;

function WelcomeStep({ version, onStart }: { version?: string; onStart: () => void }) {
  const wall = useQuery({
    queryKey: ['onboarding', 'posters'],
    queryFn: () => caramelApi.getPosterWall(),
    staleTime: Infinity,
    retry: false,
    // The first TMDB download can come back empty (slow link, TMDB busy): ask again
    // every few seconds, a limited number of times, so the posters appear on their own
    // instead of after a reload.
    refetchInterval: (query) =>
      (query.state.data?.posters.length ?? 0) === 0 && query.state.dataUpdateCount < WALL_RETRIES
        ? WALL_RETRY_MS
        : false,
  });

  return (
    <div className="relative min-h-screen w-full overflow-hidden bg-[#141110] text-[#FAF5EC]">
      <PosterWall posters={wall.data?.posters ?? []} />
      <div
        className="pointer-events-none absolute inset-0"
        style={{
          backgroundImage:
            'linear-gradient(90deg, #141110 0%, #141110 46%, rgba(20,17,16,0.82) 60%, rgba(20,17,16,0.35) 80%, rgba(20,17,16,0.55) 100%)',
        }}
      />
      <div
        className="pointer-events-none absolute inset-0"
        style={{
          backgroundImage:
            'linear-gradient(180deg, rgba(20,17,16,0.7) 0%, rgba(20,17,16,0) 22%, rgba(20,17,16,0) 72%, #141110 100%)',
        }}
      />

      <div className="relative z-10 flex min-h-screen w-[560px] max-w-[calc(100%-48px)] flex-col justify-center py-24 pl-6 sm:ml-[120px] sm:pl-0">
        <CaramelLogo className="h-auto w-[180px]" />
        <h1 className="mt-11 text-[50px] leading-[56px] font-extrabold tracking-[-1.6px] text-[#FAF5EC]">
          Your films and shows, on your own server.
        </h1>
        <p className="mt-5 max-w-[540px] text-[17px] leading-[27px] text-[#FAF5EC]/[0.64]">
          Three steps: create the admin account, choose your media folders, and Caramel scans
          them for posters, cast and artwork.
        </p>
        <div className="mt-10 flex flex-col items-start gap-[22px]">
          <button
            type="button"
            onClick={onStart}
            className="flex h-[54px] items-center gap-2.5 rounded-[27px] bg-[#E25B13] pr-[26px] pl-[30px] text-[16px] font-bold whitespace-nowrap text-white transition hover:bg-[#EE6A22] focus-visible:ring-4 focus-visible:ring-[#E25B13]/30 focus-visible:outline-none"
          >
            Set up Caramel
            <ArrowRight className="h-[18px] w-[18px]" strokeWidth={2} />
          </button>
        </div>
      </div>

      <div className="absolute bottom-11 left-6 z-10 flex items-center gap-2.5 text-[12px] whitespace-nowrap text-[#FAF5EC]/[0.38] sm:left-[120px]">
        {version && <span className="font-mono">Caramel {version}</span>}
        {version && <span>·</span>}
        <span>No Caramel cloud account. No telemetry.</span>
      </div>
    </div>
  );
}

/* ------------------------------------------------------------------ O.4 Scan */

function ScanStep({ onGoHome }: { onGoHome: () => void }) {
  const scan = useQuery({
    queryKey: ['libraries', 'scan-all'],
    queryFn: () => caramelApi.getScanStatus(),
    refetchInterval: (query) => (query.state.data?.state === 'done' ? false : 1000),
    retry: true,
  });
  const job = scan.data;
  const done = job?.state === 'done';

  useEffect(() => {
    if (!done) return;
    const timer = window.setTimeout(onGoHome, DONE_REDIRECT_MS);
    return () => window.clearTimeout(timer);
  }, [done, onGoHome]);

  const total = job?.totalFiles ?? 0;
  const processed = job?.processedFiles ?? 0;
  const ratio = done ? 1 : total > 0 ? Math.min(1, processed / total) : 0;
  const fetchingArtwork = job?.libraries.some((l) => l.state === 'metadata') ?? false;

  return (
    <div className="mx-auto flex w-[840px] max-w-[calc(100%-48px)] flex-1 flex-col pt-[74px]">
      <h1 className="text-[34px] leading-[40px] font-extrabold tracking-[-0.9px]">
        {done ? 'Your library is ready' : 'Building your library'}
      </h1>
      <p className="mt-3 max-w-[640px] text-[15px] leading-6 text-[#FAF5EC]/60">
        Caramel is reading your folders and fetching posters, cast and artwork. Home opens by
        itself when the scan is done.
      </p>

      <div className="mt-8 flex flex-col rounded-2xl border border-[#FAF5EC]/[0.08] bg-[#1A1513]">
        <div className="flex flex-col gap-3 px-5 pt-5 pb-[18px]">
          <div className="flex items-end justify-between gap-4">
            <div className="flex items-baseline gap-2 whitespace-nowrap">
              <span className="text-[26px] font-extrabold tracking-[-0.5px]">
                {formatNumber(processed)}
              </span>
              <span className="text-[14px] text-[#FAF5EC]/55">
                of {formatNumber(total)} {total === 1 ? 'file' : 'files'}
              </span>
            </div>
            <span className="text-[13px] whitespace-nowrap text-[#FAF5EC]/55">
              {timeLeftLabel(job, fetchingArtwork)}
            </span>
          </div>
          <div className="flex h-1.5 rounded-[3px] bg-[#FAF5EC]/[0.08]">
            <div
              className="h-1.5 rounded-[3px] bg-[#E25B13] transition-[width] duration-700 ease-out"
              style={{ width: `${ratio * 100}%` }}
            />
          </div>
          <div className="flex items-center justify-between gap-4">
            <div className="flex items-center gap-4 text-[12px] whitespace-nowrap text-[#FAF5EC]/55">
              <span className="flex items-center gap-1.5">
                <span className="h-[7px] w-[7px] rounded bg-[#5BC883]" />
                {formatNumber(job?.matched ?? 0)} matched
              </span>
              <span className="flex items-center gap-1.5">
                <span className="h-[7px] w-[7px] rounded bg-[#F0854C]" />
                {formatNumber(job?.needsAttention ?? 0)} need a look
              </span>
            </div>
            <span className="min-w-0 truncate font-mono text-[12px] text-[#FAF5EC]/40">
              {done
                ? ''
                : job?.currentFile
                  ? `Reading ${job.currentFile}`
                  : fetchingArtwork
                    ? 'Fetching posters and artwork'
                    : ''}
            </span>
          </div>
        </div>
        {(job?.libraries ?? []).map((lib) => (
          <LibraryRow key={lib.id} lib={lib} />
        ))}
      </div>

      <div className="mt-8 flex items-baseline justify-between">
        <span className="text-[15px] font-bold">Found so far</span>
        <span className="text-[12px] text-[#FAF5EC]/45">Newest first</span>
      </div>
      <div className="mt-3.5 flex gap-[26px] overflow-hidden">
        {Array.from({ length: 6 }, (_, i) => {
          const item = job?.recent[i];
          if (!item) {
            return (
              <div
                key={`empty-${i}`}
                className="h-[177px] w-[118px] shrink-0 rounded-lg bg-[#FAF5EC]/[0.04]"
              />
            );
          }
          if (!item.posterUrl) {
            return (
              <div
                key={item.id}
                title={item.title}
                className="flex h-[177px] w-[118px] shrink-0 flex-col items-center justify-center gap-2 rounded-lg bg-[#FAF5EC]/[0.06]"
              >
                <LoaderCircle
                  className="h-5 w-5 animate-spin text-[#FAF5EC]/40 motion-reduce:animate-none"
                  strokeWidth={2}
                />
                <span className="text-[11px] text-[#FAF5EC]/45">Fetching poster</span>
              </div>
            );
          }
          return (
            <img
              key={item.id}
              src={item.posterUrl}
              alt={item.title}
              className="h-[177px] w-[118px] shrink-0 rounded-lg object-cover"
            />
          );
        })}
      </div>

      <div className="mt-auto flex items-center justify-between gap-6 pt-10 pb-14">
        <span className="text-[13px] text-[#FAF5EC]/45">
          You can leave this page. The scan keeps running on the server.
        </span>
        <button
          type="button"
          onClick={onGoHome}
          className="flex h-[46px] shrink-0 items-center gap-2 rounded-[23px] border border-[#FAF5EC]/[0.22] px-[22px] text-[14px] font-semibold whitespace-nowrap text-[#FAF5EC] transition hover:border-[#FAF5EC]/40 hover:bg-[#FAF5EC]/[0.04]"
        >
          Go to Home now
          <ArrowRight className="h-4 w-4" strokeWidth={2} />
        </button>
      </div>
    </div>
  );
}

function timeLeftLabel(job: ScanJobStatus | undefined, fetchingArtwork: boolean): string {
  if (!job || job.state === 'idle') return 'Starting…';
  if (job.state === 'done') return 'Done';
  if (fetchingArtwork && job.processedFiles >= job.totalFiles) return 'Fetching artwork';
  if (!job.startedAt || job.processedFiles === 0) return 'Counting files…';
  const elapsed = (Date.now() - new Date(job.startedAt).getTime()) / 1000;
  if (elapsed < 5) return 'Estimating…';
  const perSecond = job.processedFiles / elapsed;
  const left = (job.totalFiles - job.processedFiles) / Math.max(perSecond, 0.001);
  if (left < 60) return 'Less than a minute left';
  const minutes = Math.round(left / 60);
  return minutes === 1 ? 'About 1 min left' : `About ${formatNumber(minutes)} min left`;
}

function LibraryRow({ lib }: { lib: LibraryScanStatus }) {
  return (
    <div className="flex items-center gap-3.5 border-t border-[#FAF5EC]/[0.07] px-5 py-3.5">
      <Folder className="h-[18px] w-[18px] shrink-0 text-[#F0854C]" strokeWidth={2} />
      <span className="min-w-0 flex-1 truncate font-mono text-[13px]" title={lib.path}>
        {lib.path}
      </span>
      <span className="text-[12px] whitespace-nowrap text-[#FAF5EC]/50">
        {formatNumber(lib.processedFiles)} of {formatNumber(lib.totalFiles)}
      </span>
      <span className="flex w-24 items-center justify-end gap-1.5 text-[12px] font-semibold whitespace-nowrap">
        {lib.state === 'done' && (
          <>
            <Check className="h-3.5 w-3.5 text-[#5BC883]" strokeWidth={2} />
            <span className="text-[#5BC883]">Done</span>
          </>
        )}
        {lib.state === 'scanning' && <span className="text-[#F0854C]">Scanning</span>}
        {lib.state === 'metadata' && <span className="text-[#F0854C]">Artwork</span>}
        {lib.state === 'pending' && <span className="text-[#FAF5EC]/45">Waiting</span>}
        {lib.state === 'failed' && (
          <span className="text-[#FF6B5E]" title={lib.error ?? undefined}>
            Failed
          </span>
        )}
      </span>
    </div>
  );
}

/* ------------------------------------------------------------------ Shared pieces */

const STEPS: { key: Step; label: string }[] = [
  { key: 'account', label: 'Account' },
  { key: 'folders', label: 'Media folders' },
  { key: 'scan', label: 'Scan' },
];

function StepsBar({ step }: { step: Step }) {
  const current = STEPS.findIndex((s) => s.key === step);
  return (
    <div className="mx-auto mt-8 flex h-11 w-[1344px] max-w-[calc(100%-48px)] items-center justify-between gap-6">
      <CaramelLogo className="h-auto w-[120px] shrink-0" />
      <ol className="hidden items-center gap-3 md:flex">
        {STEPS.map((s, i) => {
          const isDone = i < current;
          const isCurrent = i === current;
          return (
            <li key={s.key} className="flex items-center gap-3">
              {i > 0 && (
                <span
                  aria-hidden="true"
                  className={`h-px w-11 ${i <= current ? 'bg-[#E25B13]/50' : 'bg-[#FAF5EC]/[0.16]'}`}
                />
              )}
              <span
                aria-current={isCurrent ? 'step' : undefined}
                className={`flex items-center gap-2.5 text-[13px] font-semibold whitespace-nowrap ${
                  isCurrent
                    ? 'text-[#FAF5EC]'
                    : isDone
                      ? 'text-[#FAF5EC]/[0.72]'
                      : 'text-[#FAF5EC]/45'
                }`}
              >
                <span
                  className={`flex h-[26px] w-[26px] shrink-0 items-center justify-center rounded-full text-[12px] font-bold ${
                    isCurrent
                      ? 'bg-[#E25B13] text-white'
                      : isDone
                        ? 'bg-[#E25B13]/[0.18]'
                        : 'border border-[#FAF5EC]/20 text-[#FAF5EC]/55'
                  }`}
                >
                  {isDone ? (
                    <Check className="h-3.5 w-3.5 text-[#F0854C]" strokeWidth={2} />
                  ) : (
                    i + 1
                  )}
                </span>
                {s.label}
              </span>
            </li>
          );
        })}
      </ol>
      <span className="w-[120px] shrink-0 text-right text-[13px] whitespace-nowrap text-[#FAF5EC]/45">
        Step {current + 1} of 3
      </span>
    </div>
  );
}

function Field({
  label,
  htmlFor,
  children,
}: {
  label: string;
  htmlFor: string;
  children: React.ReactNode;
}) {
  return (
    <div className="flex flex-col gap-2">
      <label htmlFor={htmlFor} className="text-[13px] font-semibold text-[#FAF5EC]/[0.72]">
        {label}
      </label>
      {children}
    </div>
  );
}

function inputClass(invalid: boolean): string {
  return `h-12 w-full rounded-xl border bg-[#1D1815] px-4 text-[15px] text-[#FAF5EC] outline-none transition placeholder:text-[#FAF5EC]/30 focus:border-[#E25B13] focus:shadow-[0_0_0_3px_rgba(226,91,19,0.18)] ${
    invalid ? 'border-[#FF6B5E]/70' : 'border-[#FAF5EC]/10'
  }`;
}

function PasswordInput({
  id,
  value,
  onChange,
  visible,
  onToggle,
  invalid,
}: {
  id: string;
  value: string;
  onChange: (v: string) => void;
  visible: boolean;
  onToggle: () => void;
  invalid: boolean;
}) {
  return (
    <div className="relative">
      <input
        id={id}
        type={visible ? 'text' : 'password'}
        value={value}
        onChange={(e) => onChange(e.target.value)}
        autoComplete="new-password"
        className={`${inputClass(invalid)} pr-12 ${visible ? '' : 'tracking-[3px]'}`}
      />
      <button
        type="button"
        onClick={onToggle}
        aria-label={visible ? 'Hide password' : 'Show password'}
        className="absolute top-1/2 right-4 -translate-y-1/2 text-[#FAF5EC]/45 transition hover:text-[#FAF5EC]/80"
      >
        {visible ? (
          <Eye className="h-[18px] w-[18px]" strokeWidth={2} />
        ) : (
          <EyeOff className="h-[18px] w-[18px]" strokeWidth={2} />
        )}
      </button>
    </div>
  );
}

function Hint({
  tone,
  check = false,
  children,
}: {
  tone: 'neutral' | 'ok' | 'error';
  check?: boolean;
  children: React.ReactNode;
}) {
  const color =
    tone === 'ok' ? 'text-[#5BC883]' : tone === 'error' ? 'text-[#FF6B5E]' : 'text-[#FAF5EC]/45';
  return (
    <div className={`flex items-center gap-1.5 text-[12px] leading-4 ${color}`}>
      {check && <Check className="h-3.5 w-3.5" strokeWidth={2.5} />}
      <span>{children}</span>
    </div>
  );
}

function BackButton({ onClick }: { onClick: () => void }) {
  return (
    <button
      type="button"
      onClick={onClick}
      className="flex items-center gap-1.5 text-[14px] font-semibold whitespace-nowrap text-[#FAF5EC]/60 transition hover:text-[#FAF5EC]"
    >
      <ArrowLeft className="h-4 w-4" strokeWidth={2} />
      Back
    </button>
  );
}

function PrimaryButton({
  children,
  type = 'button',
  onClick,
  disabled,
}: {
  children: React.ReactNode;
  type?: 'button' | 'submit';
  onClick?: () => void;
  disabled?: boolean;
}) {
  return (
    <button
      type={type}
      onClick={onClick}
      disabled={disabled}
      className="flex h-[50px] items-center gap-2 rounded-[25px] bg-[#E25B13] px-[26px] text-[15px] font-bold whitespace-nowrap text-white transition hover:bg-[#EE6A22] focus-visible:ring-4 focus-visible:ring-[#E25B13]/30 focus-visible:outline-none disabled:cursor-not-allowed disabled:opacity-50"
    >
      {children}
      <ArrowRight className="h-[18px] w-[18px]" strokeWidth={2} />
    </button>
  );
}

