import { useNavigate } from '@tanstack/react-router';
import {
  ArrowLeft,
  ArrowRight,
  CheckCircle2,
  Film,
  FolderOpen,
  Lock,
  ShieldCheck,
  Tv,
  User,
} from 'lucide-react';
import { useState, type FormEvent } from 'react';
import { useCompleteOnboarding } from '@/api/queries';
import type { MediaType } from '@/api/types';

export function OnboardingPage() {
  const navigate = useNavigate();
  const { mutateAsync: completeOnboarding, isPending } = useCompleteOnboarding();

  const [step, setStep] = useState<1 | 2>(1);
  const [username, setUsername] = useState('admin');
  const [password, setPassword] = useState('');
  const [confirmPassword, setConfirmPassword] = useState('');
  const [accountError, setAccountError] = useState('');

  const [libraryName, setLibraryName] = useState('Cinema 4K');
  const [libraryType, setLibraryType] = useState<MediaType>('movie');
  const [libraryPath, setLibraryPath] = useState('/Volumes/Cinema/Movies');
  const [libraryError, setLibraryError] = useState('');

  const handleStep1Next = (e: FormEvent) => {
    e.preventDefault();
    setAccountError('');

    if (username.trim().length < 2) {
      setAccountError('Username must be at least 2 characters.');
      return;
    }
    if (password.length < 8) {
      setAccountError('Password must be at least 8 characters.');
      return;
    }
    if (password !== confirmPassword) {
      setAccountError('Passwords do not match.');
      return;
    }

    setStep(2);
  };

  const handleFinish = async (e: FormEvent) => {
    e.preventDefault();
    setLibraryError('');

    if (!libraryName.trim()) {
      setLibraryError('Please provide a display name for your library.');
      return;
    }
    if (!libraryPath.trim()) {
      setLibraryError('Please enter a local or NAS folder path.');
      return;
    }

    await completeOnboarding({
      username,
      password,
      libraryName,
      libraryType,
      libraryPath,
    });

    void navigate({ to: '/' });
  };

  return (
    <div className="flex min-h-screen flex-col items-center justify-center bg-[#0A0A0B] px-4 py-12">
      <div className="w-full max-w-lg">
        {/* Brand Header */}
        <div className="mb-8 flex flex-col items-center text-center">
          <img
            src="/caramel-icon.png"
            alt="Caramel"
            className="h-14 w-14 rounded-2xl object-contain shadow-[0_12px_36px_rgba(0,0,0,0.6)]"
          />
          <h1 className="mt-4 text-2xl font-semibold tracking-tight text-white">
            Welcome to Caramel
          </h1>
          <p className="mt-1.5 text-sm text-white/55">
            Local cinema server. Zero cloud accounts, zero telemetry.
          </p>

          {/* 2-Step Progress Pill */}
          <div className="mt-6 flex items-center gap-2.5">
            <div
              className={`flex items-center gap-2 rounded-full border px-3 py-1 text-xs font-medium transition ${
                step === 1
                  ? 'border-[#F0A04B]/45 bg-[#F0A04B]/12 text-[#F0A04B]'
                  : 'border-[#5BC883]/35 bg-[#5BC883]/12 text-[#5BC883]'
              }`}
            >
              {step > 1 ? (
                <CheckCircle2 className="h-3.5 w-3.5" />
              ) : (
                <span className="flex h-4 w-4 items-center justify-center rounded-full bg-[#F0A04B] text-[10px] font-bold text-[#0A0A0B]">
                  1
                </span>
              )}
              Admin Account
            </div>

            <div className="h-px w-6 bg-white/15" />

            <div
              className={`flex items-center gap-2 rounded-full border px-3 py-1 text-xs font-medium transition ${
                step === 2
                  ? 'border-[#F0A04B]/45 bg-[#F0A04B]/12 text-[#F0A04B]'
                  : 'border-white/10 bg-white/[0.04] text-white/45'
              }`}
            >
              <span
                className={`flex h-4 w-4 items-center justify-center rounded-full text-[10px] font-bold ${
                  step === 2 ? 'bg-[#F0A04B] text-[#0A0A0B]' : 'bg-white/15 text-white/60'
                }`}
              >
                2
              </span>
              First Library
            </div>
          </div>
        </div>

        {/* Setup Card */}
        <div className="rounded-2xl border border-white/10 bg-[#141416] p-6 shadow-[0_24px_64px_rgba(0,0,0,0.6)] sm:p-8">
          {step === 1 ? (
            <form onSubmit={handleStep1Next} className="space-y-5">
              <div>
                <h2 className="text-lg font-semibold text-white">Create local admin account</h2>
                <p className="mt-1 text-xs text-white/50">
                  Stored locally in your Caramel SQLite database. Never leaves your network.
                </p>
              </div>

              <div>
                <label
                  htmlFor="onb-username"
                  className="mb-1.5 block text-xs font-medium text-white/75"
                >
                  Username
                </label>
                <div className="relative">
                  <User className="pointer-events-none absolute top-1/2 left-3.5 h-4 w-4 -translate-y-1/2 text-white/40" />
                  <input
                    id="onb-username"
                    type="text"
                    required
                    value={username}
                    onChange={(e) => setUsername(e.target.value)}
                    placeholder="admin"
                    className="w-full rounded-xl border border-white/10 bg-[#0A0A0B] py-2.5 pr-4 pl-10 text-sm text-white placeholder:text-white/30 transition focus:border-[#F0A04B]/60"
                  />
                </div>
              </div>

              <div>
                <label
                  htmlFor="onb-password"
                  className="mb-1.5 block text-xs font-medium text-white/75"
                >
                  Password
                </label>
                <div className="relative">
                  <Lock className="pointer-events-none absolute top-1/2 left-3.5 h-4 w-4 -translate-y-1/2 text-white/40" />
                  <input
                    id="onb-password"
                    type="password"
                    required
                    value={password}
                    onChange={(e) => setPassword(e.target.value)}
                    placeholder="At least 8 characters"
                    className="w-full rounded-xl border border-white/10 bg-[#0A0A0B] py-2.5 pr-4 pl-10 text-sm text-white placeholder:text-white/30 transition focus:border-[#F0A04B]/60"
                  />
                </div>
              </div>

              <div>
                <label
                  htmlFor="onb-confirm"
                  className="mb-1.5 block text-xs font-medium text-white/75"
                >
                  Confirm password
                </label>
                <div className="relative">
                  <Lock className="pointer-events-none absolute top-1/2 left-3.5 h-4 w-4 -translate-y-1/2 text-white/40" />
                  <input
                    id="onb-confirm"
                    type="password"
                    required
                    value={confirmPassword}
                    onChange={(e) => setConfirmPassword(e.target.value)}
                    placeholder="Repeat password"
                    className="w-full rounded-xl border border-white/10 bg-[#0A0A0B] py-2.5 pr-4 pl-10 text-sm text-white placeholder:text-white/30 transition focus:border-[#F0A04B]/60"
                  />
                </div>
              </div>

              {accountError && (
                <p className="rounded-lg border border-red-500/25 bg-red-500/10 px-3 py-2 text-xs text-red-300">
                  {accountError}
                </p>
              )}

              <div className="flex items-center justify-between pt-2">
                <div className="inline-flex items-center gap-1.5 text-[11px] text-white/45">
                  <ShieldCheck className="h-3.5 w-3.5 text-[#5BC883]" />
                  100% local authentication
                </div>

                <button
                  type="submit"
                  className="inline-flex items-center gap-2 rounded-full bg-white px-6 py-2.5 text-sm font-semibold text-[#0A0A0B] transition hover:bg-white/90"
                >
                  Continue
                  <ArrowRight className="h-4 w-4" />
                </button>
              </div>
            </form>
          ) : (
            <form onSubmit={handleFinish} className="space-y-5">
              <div>
                <h2 className="text-lg font-semibold text-white">Add your first media library</h2>
                <p className="mt-1 text-xs text-white/50">
                  Caramel scans MKV &amp; MP4 headers natively with zero external dependencies.
                </p>
              </div>

              {/* Movies / TV Shows Toggle */}
              <div>
                <span className="mb-1.5 block text-xs font-medium text-white/75">
                  Library Type
                </span>
                <div className="grid grid-cols-2 gap-2.5">
                  <button
                    type="button"
                    onClick={() => {
                      setLibraryType('movie');
                      if (libraryName === 'TV Shows') setLibraryName('Cinema 4K');
                      if (libraryPath === '/Volumes/Cinema/TV Shows') {
                        setLibraryPath('/Volumes/Cinema/Movies');
                      }
                    }}
                    className={`flex items-center justify-center gap-2 rounded-xl border py-3 text-sm font-medium transition ${
                      libraryType === 'movie'
                        ? 'border-[#F0A04B]/45 bg-[#F0A04B]/12 text-white'
                        : 'border-white/10 bg-[#0A0A0B] text-white/60 hover:border-white/20 hover:text-white'
                    }`}
                  >
                    <Film className="h-4 w-4 text-[#F0A04B]" />
                    Movies
                  </button>

                  <button
                    type="button"
                    onClick={() => {
                      setLibraryType('show');
                      if (libraryName === 'Cinema 4K') setLibraryName('TV Shows');
                      if (libraryPath === '/Volumes/Cinema/Movies') {
                        setLibraryPath('/Volumes/Cinema/TV Shows');
                      }
                    }}
                    className={`flex items-center justify-center gap-2 rounded-xl border py-3 text-sm font-medium transition ${
                      libraryType === 'show'
                        ? 'border-[#F0A04B]/45 bg-[#F0A04B]/12 text-white'
                        : 'border-white/10 bg-[#0A0A0B] text-white/60 hover:border-white/20 hover:text-white'
                    }`}
                  >
                    <Tv className="h-4 w-4 text-[#F0A04B]" />
                    TV Shows
                  </button>
                </div>
              </div>

              <div>
                <label
                  htmlFor="onb-lib-name"
                  className="mb-1.5 block text-xs font-medium text-white/75"
                >
                  Library Name
                </label>
                <input
                  id="onb-lib-name"
                  type="text"
                  required
                  value={libraryName}
                  onChange={(e) => setLibraryName(e.target.value)}
                  placeholder="Movies 4K"
                  className="w-full rounded-xl border border-white/10 bg-[#0A0A0B] px-4 py-2.5 text-sm text-white placeholder:text-white/30 transition focus:border-[#F0A04B]/60"
                />
              </div>

              <div>
                <label
                  htmlFor="onb-lib-path"
                  className="mb-1.5 block text-xs font-medium text-white/75"
                >
                  Local or NAS Folder Path
                </label>
                <div className="relative">
                  <FolderOpen className="pointer-events-none absolute top-1/2 left-3.5 h-4 w-4 -translate-y-1/2 text-white/40" />
                  <input
                    id="onb-lib-path"
                    type="text"
                    required
                    value={libraryPath}
                    onChange={(e) => setLibraryPath(e.target.value)}
                    placeholder="/mnt/nas/movies"
                    className="w-full rounded-xl border border-white/10 bg-[#0A0A0B] py-2.5 pr-4 pl-10 font-mono text-xs text-white placeholder:text-white/30 transition focus:border-[#F0A04B]/60"
                  />
                </div>
                <p className="mt-1.5 text-[11px] text-white/40">
                  Examples: <code>/Volumes/Media/Movies</code> · <code>/mnt/nas/shows</code>
                </p>
              </div>

              {libraryError && (
                <p className="rounded-lg border border-red-500/25 bg-red-500/10 px-3 py-2 text-xs text-red-300">
                  {libraryError}
                </p>
              )}

              <div className="flex items-center justify-between pt-2">
                <button
                  type="button"
                  onClick={() => setStep(1)}
                  className="inline-flex items-center gap-1.5 rounded-full border border-white/12 bg-white/[0.04] px-4 py-2 text-xs font-medium text-white/75 transition hover:bg-white/10 hover:text-white"
                >
                  <ArrowLeft className="h-3.5 w-3.5" />
                  Back
                </button>

                <button
                  type="submit"
                  disabled={isPending}
                  className="inline-flex items-center gap-2 rounded-full bg-white px-6 py-2.5 text-sm font-semibold text-[#0A0A0B] transition hover:bg-white/90 disabled:opacity-60"
                >
                  {isPending ? 'Setting up...' : 'Launch Caramel'}
                  <ArrowRight className="h-4 w-4" />
                </button>
              </div>
            </form>
          )}
        </div>
      </div>
    </div>
  );
}
