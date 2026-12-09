import { useQuery, useQueryClient } from '@tanstack/react-query';
import { ArrowUp, ChevronRight, Folder, FolderX, HardDrive, Loader2, X } from 'lucide-react';
import { useCallback, useEffect, useRef, useState } from 'react';
import { ApiHttpError, apiErrorMessage, caramelApi } from '@/api/client';
import { AlertCard } from '@/components/AlertCard';

interface FolderPickerProps {
  /** Folder to open first (the field's current value); falls back to the roots if missing. */
  initialPath?: string;
  onSelect: (path: string) => void;
  onClose: () => void;
}

/**
 * Browses the folders of the Caramel server (not of this browser: a web page cannot read a
 * real disk path, and the server is often a NAS) and returns the chosen absolute path.
 */
export function FolderPicker({ initialPath, onSelect, onClose }: FolderPickerProps) {
  const [path, setPath] = useState<string | null>(initialPath?.trim() || null);

  const listing = useQuery({
    queryKey: ['filesystem', 'directories', path ?? ''],
    queryFn: () => caramelApi.listDirectories(path ?? undefined),
    retry: false,
    staleTime: 10_000,
  });

  // A prefilled path that no longer exists (example value, unplugged disk): show the roots.
  // Only for the first load; later errors are shown.
  const [firstLoadDone, setFirstLoadDone] = useState(false);
  const fellBack = !firstLoadDone && Boolean(path) && listing.isError;
  useEffect(() => {
    if (firstLoadDone || listing.isPending) return;
    setFirstLoadDone(true);
    if (listing.isError) setPath(null);
  }, [firstLoadDone, listing.isPending, listing.isError]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.stopPropagation();
        onClose();
      }
    };
    window.addEventListener('keydown', onKey, true);
    return () => window.removeEventListener('keydown', onKey, true);
  }, [onClose]);

  const data = listing.data;
  const atRoots = path === null;
  const entries = data?.directories ?? [];

  return (
    <div
      className="fixed inset-0 z-[60] flex items-center justify-center bg-[#141110]/75 px-4 backdrop-blur-md"
      onClick={onClose}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-label="Choose a folder"
        className="kite-glass-modal flex max-h-[min(640px,88vh)] w-full max-w-[520px] flex-col rounded-[22px] p-6"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between">
          <h2 className="text-[18px] font-semibold text-white">Choose a folder</h2>
          <button
            type="button"
            aria-label="Close"
            onClick={onClose}
            className="flex h-8 w-8 items-center justify-center rounded-full text-white/55 hover:bg-white/10 hover:text-white"
          >
            <X className="h-4 w-4" />
          </button>
        </div>
        <p className="mt-1 text-[12px] text-white/48">Folders on the computer or NAS running Caramel.</p>

        <div className="mt-4 flex items-center gap-2">
          <button
            type="button"
            aria-label="Up one folder"
            title="Up one folder"
            disabled={atRoots}
            onClick={() => setPath(data?.parent ?? null)}
            className="flex h-9 w-9 shrink-0 items-center justify-center rounded-[10px] border border-white/10 bg-white/[0.04] text-white/70 transition hover:bg-white/10 hover:text-white disabled:opacity-35 disabled:hover:bg-white/[0.04]"
          >
            <ArrowUp className="h-4 w-4" />
          </button>
          <button
            type="button"
            onClick={() => setPath(null)}
            className={`h-9 shrink-0 rounded-[10px] border px-3 text-[12px] font-medium transition ${
              atRoots
                ? 'border-[#E25B13] bg-[#E25B13]/15 text-white'
                : 'border-white/10 bg-white/[0.04] text-white/70 hover:bg-white/10 hover:text-white'
            }`}
          >
            All locations
          </button>
          <div
            className={`min-w-0 flex-1 truncate rounded-[10px] border border-white/10 bg-white/[0.06] px-3 py-2 text-[12px] ${
              atRoots ? 'text-white/45' : 'font-mono text-white/85'
            }`}
            title={path ?? ''}
            dir={atRoots ? undefined : 'rtl'}
          >
            <bdi>{path ?? 'Choose a starting place'}</bdi>
          </div>
        </div>

        <div className="mt-3 min-h-[240px] flex-1 overflow-y-auto rounded-[14px] border border-white/[0.08] bg-black/20 p-1.5">
          {listing.isPending && (
            <div className="flex h-full min-h-[220px] items-center justify-center text-white/50">
              <Loader2 className="h-5 w-5 animate-spin" />
            </div>
          )}
          {listing.isError && !fellBack && (
            <AlertCard
              icon={FolderX}
              title="Can’t open this folder"
              subjects={path ? [{ name: path.split(/[\\/]/).filter(Boolean).pop() ?? path, path }] : []}
              className="m-1.5"
            >
              {apiErrorMessage(listing.error, 'Caramel has no access to it. Pick another folder.')}
            </AlertCard>
          )}
          {data && entries.length === 0 && (
            <p className="px-3 py-6 text-center text-[13px] text-white/45">No folders in here.</p>
          )}
          {data &&
            entries.map((entry) => (
              <button
                key={entry.path}
                type="button"
                onClick={() => setPath(entry.path)}
                className="group flex w-full items-center gap-2.5 rounded-[10px] px-3 py-2.5 text-left transition hover:bg-white/[0.07]"
              >
                {atRoots ? (
                  <HardDrive className="h-4 w-4 shrink-0 text-[#F0854C]" />
                ) : (
                  <Folder className="h-4 w-4 shrink-0 text-[#F0854C]" />
                )}
                <span className="min-w-0 flex-1 truncate text-[13px] text-white/90">{entry.name}</span>
                {atRoots && entry.name !== entry.path && (
                  <span className="hidden max-w-[45%] truncate font-mono text-[11px] text-white/35 sm:block">
                    {entry.path}
                  </span>
                )}
                <ChevronRight className="h-4 w-4 shrink-0 text-white/30 group-hover:text-white/60" />
              </button>
            ))}
          {data?.truncated && (
            <p className="px-3 py-2 text-[11px] text-white/40">
              Only the first {entries.length} folders are shown.
            </p>
          )}
        </div>

        <div className="mt-5 flex justify-end gap-2.5">
          <button
            type="button"
            onClick={onClose}
            className="h-10 rounded-full border border-white/12 px-4 text-[13px] font-medium text-white/80 hover:bg-white/10"
          >
            Cancel
          </button>
          <button
            type="button"
            disabled={atRoots || !data}
            onClick={() => {
              if (path) onSelect(path);
            }}
            className="h-10 rounded-full bg-[#E25B13] px-5 text-[13px] font-semibold text-white transition hover:bg-[#F0854C] disabled:cursor-not-allowed disabled:opacity-40 disabled:hover:bg-[#E25B13]"
          >
            Use this folder
          </button>
        </div>
      </div>
    </div>
  );
}

/**
 * "Browse…" behaviour: when the browser runs on the same computer as Caramel (Caramel.app on
 * a Mac, Windows), the server opens the system's own folder dialog (Finder, Explorer).
 * Elsewhere (phone, other PC, NAS), or if that dialog fails, Caramel's folder browser opens.
 */
const nativeQuery = {
  queryKey: ['filesystem', 'native-picker'],
  queryFn: () => caramelApi.nativeFolderPickerAvailable(),
  staleTime: Infinity,
  retry: false,
} as const;

export function useBrowseFolder(onPicked: (path: string) => void) {
  const queryClient = useQueryClient();
  const [pickerOpen, setPickerOpen] = useState(false);
  const [nativeOpen, setNativeOpen] = useState(false);
  // Asked in advance so the click opens the dialog at once.
  useQuery(nativeQuery);

  // A ref, not state: a double click must not send a second request before re-render.
  const busy = useRef(false);

  const browse = useCallback(async () => {
    if (busy.current) return;
    busy.current = true;
    try {
      // The cache may have been cleared since (sign-in, session check): ask again if so.
      const native = await queryClient.fetchQuery(nativeQuery);
      if (!native) {
        setPickerOpen(true);
        return;
      }
      setNativeOpen(true);
      try {
        const picked = await caramelApi.openNativeFolderPicker();
        if (picked) onPicked(picked);
      } catch (err) {
        // 409: a system dialog is already open (another tab); leave it be.
        if (!(err instanceof ApiHttpError && err.status === 409)) setPickerOpen(true);
      }
    } finally {
      busy.current = false;
      setNativeOpen(false);
    }
  }, [onPicked, queryClient]);

  return {
    browse,
    /** The system dialog is open on this computer: show it on the button. */
    waitingForNative: nativeOpen,
    pickerOpen,
    closePicker: () => setPickerOpen(false),
  };
}
