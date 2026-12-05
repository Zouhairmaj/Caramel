import { Link, useNavigate, useRouterState } from '@tanstack/react-router';
import { LogOut, Settings } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { useLogout, useServerStatus, useSession } from '@/api/queries';

/** Kite 6.1 Account Menu — v0.1 (DRAFT page): account header, Settings, Sign Out. */
export function AccountMenu() {
  const navigate = useNavigate();
  const pathname = useRouterState({ select: (state) => state.location.pathname });
  const { data: status } = useServerStatus();
  const { data: user } = useSession();
  const logout = useLogout();
  const [open, setOpen] = useState(false);
  const containerRef = useRef<HTMLDivElement>(null);

  const isSettings = pathname.startsWith('/settings');
  const username = user?.username ?? status?.account.username ?? '';
  const initial = (username.trim().charAt(0) || 'C').toUpperCase();
  const roleLabel = user?.role === 'member' ? 'Member' : 'Admin';
  const host = typeof window !== 'undefined' ? window.location.hostname : '';

  useEffect(() => {
    setOpen(false);
  }, [pathname]);

  useEffect(() => {
    if (!open) return;
    const onPointerDown = (event: PointerEvent) => {
      if (!containerRef.current?.contains(event.target as Node)) setOpen(false);
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') setOpen(false);
    };
    window.addEventListener('pointerdown', onPointerDown);
    window.addEventListener('keydown', onKeyDown);
    return () => {
      window.removeEventListener('pointerdown', onPointerDown);
      window.removeEventListener('keydown', onKeyDown);
    };
  }, [open]);

  const handleSignOut = async () => {
    try {
      await logout.mutateAsync();
    } catch {
      // The local session is cleared either way; the server cookie expires on its own.
    }
    setOpen(false);
    void navigate({ to: '/login', replace: true });
  };

  return (
    <div ref={containerRef} className="relative">
      <button
        type="button"
        onClick={() => setOpen((prev) => !prev)}
        aria-label="Account menu"
        aria-haspopup="menu"
        aria-expanded={open}
        className={`flex h-10 w-10 items-center justify-center rounded-full text-[14px] font-semibold transition ${
          open || isSettings
            ? 'border-[1.5px] border-[#F0A04B] bg-[#F0A04B]/[0.12] text-white'
            : 'kite-glass-nav text-white/90 hover:bg-white/[0.14] hover:text-white'
        }`}
      >
        {initial}
      </button>

      {open && (
        <div
          role="menu"
          aria-label="Account"
          className="absolute top-[56px] right-0 flex w-[260px] flex-col rounded-[18px] border border-white/10 bg-[#18181A]/[0.96] p-2 shadow-[0_28px_70px_rgba(0,0,0,0.7)] backdrop-blur-[30px]"
        >
          <div className="flex items-center gap-3 px-2.5 pt-2.5 pb-3">
            <div className="flex h-10 w-10 shrink-0 items-center justify-center rounded-full border-[1.5px] border-[#F0A04B] bg-[#F0A04B]/[0.12] text-[15px] font-semibold text-white">
              {initial}
            </div>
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
            role="menuitem"
            className="flex h-[38px] items-center gap-3 rounded-[10px] px-2.5 text-[14px] font-medium text-white/85 transition hover:bg-white/[0.08] hover:text-white"
          >
            <Settings className="h-[17px] w-[17px] text-white/60" strokeWidth={2} />
            <span>Settings</span>
          </Link>

          <div className="m-1.5 h-px bg-white/[0.07]" />

          <button
            type="button"
            role="menuitem"
            onClick={() => void handleSignOut()}
            disabled={logout.isPending}
            className="flex h-[38px] items-center gap-3 rounded-[10px] px-2.5 text-left text-[14px] font-medium text-[#E5735C] transition hover:bg-[#E5735C]/[0.1] disabled:opacity-60"
          >
            <LogOut className="h-[17px] w-[17px]" strokeWidth={2} />
            <span>{logout.isPending ? 'Signing Out…' : 'Sign Out'}</span>
          </button>
        </div>
      )}
    </div>
  );
}
