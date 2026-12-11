import { Link, useNavigate, useRouterState } from '@tanstack/react-router';
import { LogOut, Settings, Tv } from 'lucide-react';
import { useEffect, useId, useRef, useState } from 'react';
import { useLogout, useServerStatus, useSession } from '@/api/queries';
import { Avatar } from '@/components/Avatar';

/**
 * Kite 6.1 Account Menu — v0.1 (DRAFT page): account header, Settings, Quick Connect (Kite
 * « Quick Connect », CAR-228), Sign Out.
 */
export function AccountMenu() {
  const navigate = useNavigate();
  const pathname = useRouterState({ select: (state) => state.location.pathname });
  const { data: status } = useServerStatus();
  const { data: user } = useSession();
  const logout = useLogout();
  const [open, setOpen] = useState(false);
  const [signOutError, setSignOutError] = useState<string | null>(null);
  const containerRef = useRef<HTMLDivElement>(null);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const panelId = useId();

  const isSettings = pathname.startsWith('/settings');
  const username = user?.username ?? status?.account.username ?? '';
  const roleLabel = user?.role === 'member' ? 'Member' : 'Admin';
  const host = typeof window !== 'undefined' ? window.location.hostname : '';

  useEffect(() => {
    setOpen(false);
  }, [pathname]);

  useEffect(() => {
    if (!open) setSignOutError(null);
  }, [open]);

  useEffect(() => {
    if (!open) return;
    const onPointerDown = (event: PointerEvent) => {
      if (!containerRef.current?.contains(event.target as Node)) setOpen(false);
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        setOpen(false);
        triggerRef.current?.focus();
      }
    };
    window.addEventListener('pointerdown', onPointerDown);
    window.addEventListener('keydown', onKeyDown);
    return () => {
      window.removeEventListener('pointerdown', onPointerDown);
      window.removeEventListener('keydown', onKeyDown);
    };
  }, [open]);

  const handleSignOut = async () => {
    setSignOutError(null);
    try {
      await logout.mutateAsync();
    } catch {
      // The session cookie is still valid: say so rather than pretend the user is signed out.
      setSignOutError('Could not sign out. Check that Caramel is reachable and try again.');
      return;
    }
    setOpen(false);
    void navigate({ to: '/login', replace: true });
  };

  return (
    <div
      ref={containerRef}
      className="relative"
      onBlur={(event) => {
        // Disabling the focused Sign Out button can blur it: keep the menu (and its error) open.
        if (logout.isPending) return;
        if (!event.currentTarget.contains(event.relatedTarget as Node | null)) setOpen(false);
      }}
    >
      <button
        ref={triggerRef}
        type="button"
        onClick={() => setOpen((prev) => !prev)}
        aria-label="Account menu"
        aria-expanded={open}
        aria-controls={panelId}
        className={`flex h-10 w-10 items-center justify-center rounded-full transition ${
          open || isSettings
            ? 'ring-2 ring-white/80 ring-offset-2 ring-offset-black/40'
            : 'hover:ring-2 hover:ring-white/30'
        }`}
      >
        <Avatar username={username} className="h-10 w-10 text-[15px]" />
      </button>

      {open && (
        <div
          id={panelId}
          className="absolute top-[56px] right-0 flex w-[260px] flex-col rounded-[18px] border border-white/10 bg-[#18181A]/[0.96] p-2 shadow-[0_28px_70px_rgba(0,0,0,0.7)] backdrop-blur-[30px]"
        >
          <div className="flex items-center gap-3 px-2.5 pt-2.5 pb-3">
            <Avatar username={username} className="h-10 w-10 text-[15px]" />
            <div className="flex min-w-0 flex-col gap-0.5">
              <span className="truncate text-[14px] font-semibold text-white">{username}</span>
              <span className="truncate text-[12px] text-white/45">
                {host ? `${roleLabel} · ${host}` : roleLabel}
              </span>
            </div>
          </div>

          <div className="mx-1.5 mb-1.5 h-px bg-white/[0.07]" />

          <Link
            to="/settings"
            className="flex h-[38px] items-center gap-3 rounded-[10px] px-2.5 text-[14px] font-medium text-white/85 transition hover:bg-white/[0.08] hover:text-white"
          >
            <Settings className="h-[17px] w-[17px] text-white/60" strokeWidth={2} />
            <span>Settings</span>
          </Link>

          <Link
            to="/settings"
            search={{ tab: 'account' }}
            hash="quick-connect"
            state={() => ({ quickConnectAt: Date.now() })}
            onClick={() => setOpen(false)}
            className="flex h-[38px] items-center gap-3 rounded-[10px] px-2.5 text-[14px] font-medium text-white/85 transition hover:bg-white/[0.08] hover:text-white"
          >
            <Tv className="h-[17px] w-[17px] text-white/60" strokeWidth={2} />
            <span>Quick Connect</span>
          </Link>

          <div className="m-1.5 h-px bg-white/[0.07]" />

          <button
            type="button"
            onClick={() => void handleSignOut()}
            disabled={logout.isPending}
            className="flex h-[38px] items-center gap-3 rounded-[10px] px-2.5 text-left text-[14px] font-medium text-[#E5735C] transition hover:bg-[#E5735C]/[0.1] disabled:opacity-60"
          >
            <LogOut className="h-[17px] w-[17px]" strokeWidth={2} />
            <span>{logout.isPending ? 'Signing Out…' : 'Sign Out'}</span>
          </button>
          {signOutError && (
            <p role="alert" className="px-2.5 pt-1 pb-1.5 text-[12px] leading-[17px] text-[#FF6B5E]">
              {signOutError}
            </p>
          )}
        </div>
      )}
    </div>
  );
}
