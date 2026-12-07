import { useNavigate, useSearch } from '@tanstack/react-router';
import { AlertCircle, Eye, EyeOff, Lock } from 'lucide-react';
import { useEffect, useState } from 'react';
import { sanitizeRedirect } from '@/api/auth';
import { ApiHttpError } from '@/api/client';
import { useLogin, useServerStatus } from '@/api/queries';

function signInErrorMessage(err: unknown): string {
  if (err instanceof ApiHttpError) {
    if (err.status === 401) return 'Incorrect username or password.';
    return `Sign-in failed (HTTP ${err.status}). Try again.`;
  }
  return 'Caramel could not be reached. Check that the server is running.';
}

/** Kite 1.4 Sign In — v0.1 (DRAFT page) and 1.4b for the expired-session and error states. */
export function LoginPage() {
  const navigate = useNavigate();
  const search = useSearch({ from: '/login' });
  const { data: status } = useServerStatus();
  const login = useLogin();

  const [username, setUsername] = useState('');
  const [usernameTouched, setUsernameTouched] = useState(false);
  const [password, setPassword] = useState('');
  const [showPassword, setShowPassword] = useState(false);
  const [error, setError] = useState<string | null>(null);

  // Single-admin servers: prefill the known account name until the user types their own.
  const knownUsername = status?.apiConnected ? status.account.username : '';
  useEffect(() => {
    if (!usernameTouched && knownUsername) setUsername(knownUsername);
  }, [knownUsername, usernameTouched]);

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    setError(null);
    if (!username.trim() || !password) {
      setError('Enter your username and password.');
      return;
    }
    try {
      await login.mutateAsync({ username: username.trim(), password });
      void navigate({ href: sanitizeRedirect(search.redirect), replace: true });
    } catch (err) {
      setError(signInErrorMessage(err));
      setPassword('');
    }
  };

  const host = typeof window !== 'undefined' ? window.location.host : '';

  return (
    <div className="relative flex min-h-screen w-full items-center justify-center overflow-hidden bg-[#0A0A0B] px-6 py-12 text-white">
      <div
        className="pointer-events-none absolute inset-0"
        style={{
          backgroundImage:
            'radial-gradient(circle at 50% 45%, rgba(28, 25, 22, 0.36) 0%, rgba(10, 10, 11, 0.96) 72%)',
        }}
      />

      <div className="relative z-10 flex w-full max-w-[440px] flex-col items-center gap-7 rounded-[24px] border border-white/[0.09] bg-[#141416]/[0.84] px-[38px] pt-[42px] pb-[34px] shadow-[0_32px_84px_rgba(0,0,0,0.72)] backdrop-blur-[40px]">
        <div className="flex flex-col items-center gap-4 text-center">
          <img
            src="/caramel-icon.png"
            alt="Caramel"
            className="h-[56px] w-[56px] rounded-[14px] object-contain"
          />
          <div className="flex flex-col items-center gap-1.5">
            <h1 className="text-[26px] leading-tight font-bold tracking-[-0.6px] text-white">
              Welcome back
            </h1>
            <p className="text-[14px] leading-[20px] text-white/[0.56]">
              Sign in to your Caramel server.
            </p>
          </div>
        </div>

        {search.reason === 'expired' && (
          <div
            role="status"
            className="flex w-full items-start gap-2.5 rounded-[12px] border border-[#F0A04B]/30 bg-[#F0A04B]/10 px-3.5 py-3 text-[13px] leading-[19px] text-white/85"
          >
            <Lock className="mt-px h-4 w-4 shrink-0 text-[#F0A04B]" strokeWidth={2} />
            <span>Your session has ended. Sign in again to save changes.</span>
          </div>
        )}

        <form onSubmit={handleSubmit} className="flex w-full flex-col gap-[14px]" noValidate>
          <div className="flex flex-col gap-1.5">
            <label htmlFor="login-username" className="text-[12px] font-medium text-white/[0.52]">
              Username
            </label>
            <input
              id="login-username"
              type="text"
              value={username}
              onChange={(e) => {
                setUsernameTouched(true);
                setUsername(e.target.value);
              }}
              autoComplete="username"
              autoFocus={!knownUsername}
              autoCapitalize="none"
              spellCheck={false}
              className="h-[46px] w-full rounded-[12px] border border-white/[0.08] bg-white/[0.06] px-4 text-[14px] text-white placeholder:text-white/30 focus:border-[#F0A04B]/55"
            />
          </div>

          <div className="flex flex-col gap-1.5">
            <label htmlFor="login-password" className="text-[12px] font-medium text-white/[0.52]">
              Password
            </label>
            <div
              className={`relative flex h-[46px] w-full items-center rounded-[12px] border bg-white/[0.06] px-4 ${
                error ? 'border-[#FF6B5E]/70' : 'border-white/[0.08] focus-within:border-[#F0A04B]/55'
              }`}
            >
              <input
                id="login-password"
                type={showPassword ? 'text' : 'password'}
                value={password}
                onChange={(e) => setPassword(e.target.value)}
                autoComplete="current-password"
                autoFocus={Boolean(knownUsername)}
                aria-invalid={error ? true : undefined}
                aria-describedby={error ? 'login-error' : undefined}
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
            {error && (
              <p id="login-error" role="alert" className="flex items-center gap-1.5 text-[12px] text-[#FF6B5E]">
                <AlertCircle className="h-3.5 w-3.5 shrink-0" strokeWidth={2} />
                <span>{error}</span>
              </p>
            )}
          </div>

          <div className="flex flex-col gap-3.5 pt-2">
            <button
              type="submit"
              disabled={login.isPending}
              className="flex h-[46px] w-full items-center justify-center rounded-[23px] bg-white text-[15px] font-semibold text-[#0A0A0B] transition hover:bg-white/92 disabled:opacity-60"
            >
              {login.isPending ? 'Signing In…' : 'Sign In'}
            </button>
            {host && (
              <p className="flex items-center justify-center gap-2 text-[12px] text-white/40">
                <span className="h-1.5 w-1.5 rounded-full bg-[#5BC883]" />
                <span className="font-mono">{host}</span>
              </p>
            )}
          </div>
        </form>
      </div>

      <p className="absolute inset-x-0 bottom-9 text-center text-[12px] text-white/[0.38]">
        Local account only · No cloud sign-in required
      </p>
    </div>
  );
}
