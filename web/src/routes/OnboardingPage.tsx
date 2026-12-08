import { useNavigate } from '@tanstack/react-router';
import { Eye, EyeOff, Folder } from 'lucide-react';
import { useState } from 'react';
import { useCompleteOnboarding } from '@/api/queries';
import { CaramelLogo } from '@/components/BrandMarks';
import { FolderPicker, useBrowseFolder } from '@/components/FolderPicker';

export function OnboardingPage() {
  const navigate = useNavigate();
  const completeOnboarding = useCompleteOnboarding();

  const [username, setUsername] = useState('zouhair');
  const [password, setPassword] = useState('caramel-local');
  const [showPassword, setShowPassword] = useState(false);
  const [libraryPath, setLibraryPath] = useState('/Volumes/Media/Movies');
  const folderBrowse = useBrowseFolder(setLibraryPath);
  const [error, setError] = useState<string | null>(null);

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    setError(null);
    if (!username.trim()) {
      setError('Please enter a username.');
      return;
    }
    if (password.length < 4) {
      setError('Password must be at least 4 characters.');
      return;
    }
    try {
      await completeOnboarding.mutateAsync({
        username: username.trim(),
        password,
        libraryName: 'Movies',
        libraryType: 'movie',
        libraryPath: libraryPath.trim() || '/Volumes/Media/Movies',
      });
      void navigate({ to: '/' });
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Unable to complete setup.');
    }
  };

  return (
    <div className="relative flex min-h-screen w-full items-center justify-center overflow-hidden bg-[#141110] px-6 py-12 text-white">
      {/* Subtle cinema ambient backdrop (exact Kite 1.1 Onboarding) */}
      <div
        className="pointer-events-none absolute inset-0"
        style={{
          backgroundImage:
            'radial-gradient(circle at 50% 45%, rgba(28, 25, 22, 0.36) 0%, rgba(20, 17, 16, 0.96) 72%)',
        }}
      />

      {/* Centered Glass Card (440px, radius 24px, exact Kite padding & gaps) */}
      <div className="relative z-10 flex w-full max-w-[440px] flex-col items-center gap-7 rounded-[24px] border border-white/[0.09] bg-[#1E1916]/[0.84] px-[38px] pt-[42px] pb-[36px] shadow-[0_32px_84px_rgba(0,0,0,0.72)] backdrop-blur-[40px]">
        {/* Brand Header */}
        <div className="flex flex-col items-center gap-4 text-center">
          <CaramelLogo className="h-[61px] w-auto" />
          <div className="flex flex-col items-center gap-1.5">
            <h1 className="text-[26px] leading-tight font-bold tracking-[-0.6px] text-white">
              Welcome to Caramel
            </h1>
            <p className="text-[14px] leading-[20px] text-white/[0.56]">
              Create your local admin account and choose your first media folder.
            </p>
          </div>
        </div>

        {/* Form */}
        <form onSubmit={handleSubmit} className="flex w-full flex-col gap-[14px]">
          <div className="flex flex-col gap-1.5">
            <label htmlFor="onb-username" className="text-[12px] font-medium text-white/[0.52]">
              Username
            </label>
            <input
              id="onb-username"
              type="text"
              value={username}
              onChange={(e) => setUsername(e.target.value)}
              autoComplete="username"
              className="h-[46px] w-full rounded-[12px] border border-[#E25B13]/55 bg-white/[0.06] px-4 text-[14px] text-white placeholder:text-white/30 focus:border-[#E25B13]"
            />
          </div>

          <div className="flex flex-col gap-1.5">
            <label htmlFor="onb-password" className="text-[12px] font-medium text-white/[0.52]">
              Password
            </label>
            <div className="relative flex h-[46px] w-full items-center rounded-[12px] border border-white/[0.08] bg-white/[0.06] px-4 focus-within:border-[#E25B13]/60">
              <input
                id="onb-password"
                type={showPassword ? 'text' : 'password'}
                value={password}
                onChange={(e) => setPassword(e.target.value)}
                autoComplete="new-password"
                className="w-full bg-transparent pr-8 text-[14px] tracking-wider text-white/90 placeholder:text-white/30"
              />
              <button
                type="button"
                onClick={() => setShowPassword((v) => !v)}
                aria-label={showPassword ? 'Hide password' : 'Show password'}
                className="absolute right-3.5 text-white/40 transition hover:text-white/75"
              >
                {showPassword ? <Eye className="h-4 w-4" /> : <EyeOff className="h-4 w-4" />}
              </button>
            </div>
          </div>

          <div className="flex flex-col gap-1.5">
            <label htmlFor="onb-folder" className="text-[12px] font-medium text-white/[0.52]">
              First media folder
            </label>
            <div className="flex h-[46px] w-full items-center justify-between gap-2.5 rounded-[12px] border border-white/[0.08] bg-white/[0.06] px-4 focus-within:border-[#E25B13]/60">
              <div className="flex min-w-0 flex-1 items-center gap-2.5">
                <Folder className="h-4 w-4 shrink-0 text-[#F0854C]" strokeWidth={2} />
                <input
                  id="onb-folder"
                  type="text"
                  value={libraryPath}
                  onChange={(e) => setLibraryPath(e.target.value)}
                  className="w-full bg-transparent font-mono text-[13px] text-white placeholder:text-white/30"
                />
              </div>
              <button
                type="button"
                onClick={() => void folderBrowse.browse()}
                disabled={folderBrowse.waitingForNative}
                className="shrink-0 text-[12px] text-white/55 transition hover:text-white disabled:opacity-60"
              >
                {folderBrowse.waitingForNative ? 'Choosing…' : 'Browse…'}
              </button>
            </div>
          </div>

          {error && <p className="text-[12px] text-[#FF6B5E]">{error}</p>}

          <div className="flex flex-col gap-3.5 pt-2">
            <button
              type="submit"
              disabled={completeOnboarding.isPending}
              className="flex h-[46px] w-full items-center justify-center rounded-[23px] bg-white text-[15px] font-semibold text-[#141110] transition hover:bg-white/92 disabled:opacity-60"
            >
              {completeOnboarding.isPending ? 'Starting Caramel…' : 'Start Caramel'}
            </button>
            <p className="text-center text-[12px] text-white/[0.38]">
              Local account only · No cloud sign-in required
            </p>
          </div>
        </form>
      </div>

      {folderBrowse.pickerOpen && (
        <FolderPicker
          initialPath={libraryPath}
          onClose={folderBrowse.closePicker}
          onSelect={(picked) => {
            setLibraryPath(picked);
            folderBrowse.closePicker();
          }}
        />
      )}
    </div>
  );
}
