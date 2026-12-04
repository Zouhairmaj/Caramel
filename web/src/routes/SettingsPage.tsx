import { Link } from '@tanstack/react-router';
import {
  CheckCircle2,
  Cpu,
  Film,
  FolderOpen,
  Plus,
  RefreshCw,
  Server,
  ShieldCheck,
  Trash2,
  Tv,
  User,
} from 'lucide-react';
import { useState, type FormEvent } from 'react';
import { caramelApi } from '@/api/client';
import {
  useAddLibrary,
  useLibraries,
  useRemoveLibrary,
  useScanLibrary,
  useServerStatus,
} from '@/api/queries';
import type { MediaType } from '@/api/types';

type SettingsTab = 'libraries' | 'server' | 'account';

export function SettingsPage() {
  const [activeTab, setActiveTab] = useState<SettingsTab>('libraries');
  const { data: libraries = [] } = useLibraries();
  const { data: status } = useServerStatus();

  const { mutateAsync: addLibrary, isPending: isAdding } = useAddLibrary();
  const { mutateAsync: scanLibrary } = useScanLibrary();
  const { mutateAsync: removeLibrary } = useRemoveLibrary();

  const [scanningIds, setScanningIds] = useState<Set<string>>(() => new Set());
  const [showAddForm, setShowAddForm] = useState(false);
  const [newName, setNewName] = useState('');
  const [newType, setNewType] = useState<MediaType>('movie');
  const [newPath, setNewPath] = useState('');

  const [passwordStatus, setPasswordStatus] = useState<'idle' | 'saving' | 'saved' | 'error'>(
    'idle',
  );
  const [passwordMessage, setPasswordMessage] = useState('');
  const [currentPassword, setCurrentPassword] = useState('');
  const [nextPassword, setNextPassword] = useState('');

  const handleAddLibrary = async (e: FormEvent) => {
    e.preventDefault();
    if (!newName.trim() || !newPath.trim()) return;
    await addLibrary({ name: newName, type: newType, path: newPath });
    setNewName('');
    setNewPath('');
    setShowAddForm(false);
  };

  const handleScan = async (id: string) => {
    setScanningIds((prev) => {
      const next = new Set(prev);
      next.add(id);
      return next;
    });
    try {
      await scanLibrary(id);
    } finally {
      setScanningIds((prev) => {
        const next = new Set(prev);
        next.delete(id);
        return next;
      });
    }
  };

  const handlePasswordUpdate = async (e: FormEvent) => {
    e.preventDefault();
    if (!status?.apiConnected || nextPassword.length < 8) return;

    setPasswordStatus('saving');
    setPasswordMessage('');
    try {
      await caramelApi.updatePassword(currentPassword, nextPassword);
      setCurrentPassword('');
      setNextPassword('');
      setPasswordStatus('saved');
      setPasswordMessage('Password updated.');
    } catch (err) {
      setPasswordStatus('error');
      setPasswordMessage(
        err instanceof Error ? err.message : 'Unable to update password on server.',
      );
    }
  };

  return (
    <div className="min-h-screen bg-[#0A0A0B] pt-24 pb-24">
      <div className="mx-auto max-w-5xl px-6 sm:px-10">
        <div className="flex flex-col justify-between gap-4 sm:flex-row sm:items-end">
          <div>
            <h1 className="text-3xl font-semibold tracking-tight text-white">Settings</h1>
            <p className="mt-1 text-sm text-white/50">
              Manage your local media folders, server status, and administrator account.
            </p>
          </div>

          <Link
            to="/onboarding"
            className="self-start rounded-full border border-white/10 bg-white/[0.05] px-4 py-1.5 text-xs font-medium text-white/75 transition hover:border-white/20 hover:text-white sm:self-auto"
          >
            Setup Wizard
          </Link>
        </div>

        {/* Segmented Tabs */}
        <div className="mt-8 inline-flex items-center gap-1 rounded-full border border-white/10 bg-[#141416] p-1">
          {[
            { id: 'libraries' as const, label: 'Libraries', icon: FolderOpen },
            { id: 'server' as const, label: 'Server', icon: Server },
            { id: 'account' as const, label: 'Account', icon: User },
          ].map((tab) => {
            const Icon = tab.icon;
            const active = activeTab === tab.id;
            return (
              <button
                key={tab.id}
                type="button"
                onClick={() => setActiveTab(tab.id)}
                className={`inline-flex items-center gap-2 rounded-full px-4 py-2 text-xs font-medium transition ${
                  active
                    ? 'bg-white text-[#0A0A0B] shadow-sm'
                    : 'text-white/65 hover:text-white'
                }`}
              >
                <Icon className="h-3.5 w-3.5" />
                {tab.label}
              </button>
            );
          })}
        </div>

        {/* TAB 1: LIBRARIES */}
        {activeTab === 'libraries' && (
          <section className="mt-8 space-y-5">
            <div className="flex items-center justify-between">
              <div>
                <h2 className="text-lg font-semibold text-white">Media Libraries</h2>
                <p className="mt-0.5 text-xs text-white/50">
                  Local drives or mounted NAS shares indexed by caramel-probe.
                </p>
              </div>
              <button
                type="button"
                onClick={() => setShowAddForm((prev) => !prev)}
                className="inline-flex items-center gap-2 rounded-full bg-white px-4 py-2 text-xs font-semibold text-[#0A0A0B] transition hover:bg-white/90"
              >
                <Plus className="h-3.5 w-3.5" />
                Add Folder
              </button>
            </div>

            {showAddForm && (
              <form
                onSubmit={handleAddLibrary}
                className="rounded-2xl border border-white/12 bg-[#141416] p-5 space-y-4"
              >
                <div className="grid grid-cols-1 gap-4 sm:grid-cols-3">
                  <div>
                    <label
                      htmlFor="add-lib-name"
                      className="mb-1.5 block text-xs font-medium text-white/70"
                    >
                      Name
                    </label>
                    <input
                      id="add-lib-name"
                      type="text"
                      required
                      value={newName}
                      onChange={(e) => setNewName(e.target.value)}
                      placeholder="4K Remux"
                      className="w-full rounded-xl border border-white/10 bg-[#0A0A0B] px-3.5 py-2 text-sm text-white placeholder:text-white/30"
                    />
                  </div>

                  <div>
                    <span className="mb-1.5 block text-xs font-medium text-white/70">Type</span>
                    <div className="grid grid-cols-2 gap-2">
                      <button
                        type="button"
                        onClick={() => setNewType('movie')}
                        className={`rounded-xl border py-2 text-xs font-medium transition ${
                          newType === 'movie'
                            ? 'border-[#F0A04B]/45 bg-[#F0A04B]/12 text-white'
                            : 'border-white/10 bg-[#0A0A0B] text-white/60'
                        }`}
                      >
                        Movies
                      </button>
                      <button
                        type="button"
                        onClick={() => setNewType('show')}
                        className={`rounded-xl border py-2 text-xs font-medium transition ${
                          newType === 'show'
                            ? 'border-[#F0A04B]/45 bg-[#F0A04B]/12 text-white'
                            : 'border-white/10 bg-[#0A0A0B] text-white/60'
                        }`}
                      >
                        TV Shows
                      </button>
                    </div>
                  </div>

                  <div>
                    <label
                      htmlFor="add-lib-path"
                      className="mb-1.5 block text-xs font-medium text-white/70"
                    >
                      Folder Path
                    </label>
                    <input
                      id="add-lib-path"
                      type="text"
                      required
                      value={newPath}
                      onChange={(e) => setNewPath(e.target.value)}
                      placeholder="/Volumes/NAS/Movies"
                      className="w-full rounded-xl border border-white/10 bg-[#0A0A0B] px-3.5 py-2 font-mono text-xs text-white placeholder:text-white/30"
                    />
                  </div>
                </div>

                <div className="flex justify-end gap-2">
                  <button
                    type="button"
                    onClick={() => setShowAddForm(false)}
                    className="rounded-full border border-white/12 px-4 py-1.5 text-xs font-medium text-white/70 transition hover:text-white"
                  >
                    Cancel
                  </button>
                  <button
                    type="submit"
                    disabled={isAdding}
                    className="rounded-full bg-[#F0A04B] px-5 py-1.5 text-xs font-semibold text-[#0A0A0B] transition hover:bg-[#F0A04B]/90 disabled:opacity-60"
                  >
                    {isAdding ? 'Adding...' : 'Save Library'}
                  </button>
                </div>
              </form>
            )}

            <div className="space-y-3">
              {libraries.map((lib) => {
                const isScanning = scanningIds.has(lib.id);
                return (
                  <div
                    key={lib.id}
                    className="flex flex-col justify-between gap-4 rounded-2xl border border-white/[0.08] bg-[#141416] p-5 sm:flex-row sm:items-center"
                  >
                    <div className="flex items-start gap-4">
                      <div className="flex h-11 w-11 shrink-0 items-center justify-center rounded-xl border border-white/10 bg-white/[0.04] text-[#F0A04B]">
                        {lib.type === 'movie' ? (
                          <Film className="h-5 w-5" />
                        ) : (
                          <Tv className="h-5 w-5" />
                        )}
                      </div>
                      <div className="min-w-0">
                        <div className="flex items-center gap-2">
                          <h3 className="text-sm font-semibold text-white">{lib.name}</h3>
                          <span className="rounded-md bg-white/[0.06] px-2 py-0.5 text-[11px] font-medium text-white/65">
                            {lib.type === 'movie' ? 'Movies' : 'TV Shows'}
                          </span>
                        </div>
                        <p className="mt-1 truncate font-mono text-xs text-white/50">{lib.path}</p>
                        <p className="mt-1 text-xs text-white/40">
                          {lib.itemCount} items · Last scanned {lib.lastScannedAt}
                        </p>
                      </div>
                    </div>

                    <div className="flex items-center gap-2 self-end sm:self-auto">
                      <button
                        type="button"
                        onClick={() => void handleScan(lib.id)}
                        disabled={isScanning}
                        className="inline-flex items-center gap-1.5 rounded-full border border-white/12 bg-white/[0.05] px-3.5 py-1.5 text-xs font-medium text-white/85 transition hover:border-white/25 hover:bg-white/10 disabled:opacity-60"
                      >
                        <RefreshCw className={`h-3.5 w-3.5 ${isScanning ? 'animate-spin' : ''}`} />
                        {isScanning ? 'Scanning...' : 'Scan'}
                      </button>

                      <button
                        type="button"
                        onClick={() => void removeLibrary(lib.id)}
                        aria-label={`Remove ${lib.name}`}
                        className="flex h-8 w-8 items-center justify-center rounded-full border border-white/10 bg-white/[0.03] text-white/55 transition hover:border-red-500/35 hover:bg-red-500/10 hover:text-red-300"
                      >
                        <Trash2 className="h-3.5 w-3.5" />
                      </button>
                    </div>
                  </div>
                );
              })}

              {libraries.length === 0 && (
                <div className="rounded-2xl border border-white/[0.08] bg-[#141416] p-10 text-center">
                  <p className="text-sm font-medium text-white/80">No media folders configured</p>
                  <p className="mt-1 text-xs text-white/45">
                    Add a local or NAS folder to start indexing your cinema collection.
                  </p>
                </div>
              )}
            </div>
          </section>
        )}

        {/* TAB 2: SERVER */}
        {activeTab === 'server' && (
          <section className="mt-8 space-y-5">
            <div>
              <h2 className="text-lg font-semibold text-white">Server &amp; Engine</h2>
              <p className="mt-0.5 text-xs text-white/50">
                Single-binary Rust runtime with embedded static web UI.
              </p>
            </div>

            <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
              <div className="rounded-2xl border border-white/[0.08] bg-[#141416] p-5">
                <div className="flex items-center justify-between">
                  <span className="text-xs font-medium text-white/50">Version</span>
                  <span className="rounded-full border border-white/10 bg-white/[0.05] px-2.5 py-0.5 font-mono text-xs text-white/85">
                    v{status?.version ?? '0.1.0-alpha'}
                  </span>
                </div>
                <p className="mt-3 text-sm font-medium text-white">Caramel Media Server</p>
                <p className="mt-1 text-xs text-white/45">
                  {status?.apiConnected
                    ? `Connected to local API · Uptime ${status.uptime}`
                    : 'Standalone preview mode · Waiting for caramel-server API'}
                </p>
              </div>

              <div className="rounded-2xl border border-white/[0.08] bg-[#141416] p-5">
                <div className="flex items-center justify-between">
                  <span className="text-xs font-medium text-white/50">Telemetry</span>
                  <span className="inline-flex items-center gap-1 rounded-full border border-[#5BC883]/30 bg-[#5BC883]/12 px-2.5 py-0.5 text-xs font-medium text-[#5BC883]">
                    <ShieldCheck className="h-3.5 w-3.5" />
                    Zero Telemetry
                  </span>
                </div>
                <p className="mt-3 text-sm font-medium text-white">Private by Architecture</p>
                <p className="mt-1 text-xs text-white/45">
                  No analytics, crash reports, or cloud sign-ins are ever sent from your server.
                </p>
              </div>

              <div className="rounded-2xl border border-white/[0.08] bg-[#141416] p-5">
                <div className="flex items-center justify-between">
                  <span className="text-xs font-medium text-white/50">Playback Engine</span>
                  <span className="inline-flex items-center gap-1 rounded-full border border-[#5BC883]/30 bg-[#5BC883]/12 px-2.5 py-0.5 text-xs font-medium text-[#5BC883]">
                    <CheckCircle2 className="h-3.5 w-3.5" />
                    Direct Play Ready
                  </span>
                </div>
                <p className="mt-3 text-sm font-medium text-white">
                  {status?.probeEngine ?? 'caramel-probe (native Rust MKV/MP4 parser)'}
                </p>
                <p className="mt-1 text-xs text-white/45">
                  Zero ffprobe overhead during library scans. Preserves Dolby Vision &amp; Atmos.
                </p>
              </div>

              <div className="rounded-2xl border border-white/[0.08] bg-[#141416] p-5">
                <div className="flex items-center justify-between">
                  <span className="text-xs font-medium text-white/50">Memory Footprint</span>
                  <span className="inline-flex items-center gap-1 font-mono text-xs text-white/80">
                    <Cpu className="h-3.5 w-3.5 text-[#F0A04B]" />
                    {status?.ramUsageMb ?? 18.4} MB
                  </span>
                </div>
                <p className="mt-3 text-sm font-medium text-white">Idle Budget &lt; 30 MB</p>
                <p className="mt-1 text-xs text-white/45">
                  Static SPA embedded via rust-embed — zero Node.js process at runtime.
                </p>
              </div>
            </div>
          </section>
        )}

        {/* TAB 3: ACCOUNT */}
        {activeTab === 'account' && (
          <section className="mt-8 space-y-5">
            <div>
              <h2 className="text-lg font-semibold text-white">Administrator Account</h2>
              <p className="mt-0.5 text-xs text-white/50">
                Local credentials stored strictly on this Caramel server.
              </p>
            </div>

            <div className="rounded-2xl border border-white/[0.08] bg-[#141416] p-6">
              <div className="flex items-center gap-4">
                <div className="flex h-12 w-12 items-center justify-center rounded-full border border-white/15 bg-white/[0.06] text-base font-semibold text-white uppercase">
                  {(status?.account.username ?? 'admin').slice(0, 2)}
                </div>
                <div>
                  <p className="text-sm font-semibold text-white">
                    {status?.account.username ?? 'admin'}
                  </p>
                  <p className="text-xs text-white/50">
                    {status?.account.role ?? 'Administrator'} · Local Account
                  </p>
                </div>
              </div>

              <form
                onSubmit={(e) => void handlePasswordUpdate(e)}
                className="mt-6 max-w-md space-y-4 border-t border-white/[0.08] pt-6"
              >
                <div className="flex items-center justify-between gap-2">
                  <p className="text-xs font-semibold tracking-wide text-white/70 uppercase">
                    Update Password
                  </p>
                  {!status?.apiConnected && (
                    <span className="rounded-full border border-white/10 bg-white/[0.04] px-2.5 py-0.5 text-[11px] text-white/50">
                      Requires live server
                    </span>
                  )}
                </div>

                {!status?.apiConnected && (
                  <p className="text-xs text-white/45">
                    Password changes are disabled in offline preview mode and will be enabled once
                    connected to your local caramel-server backend.
                  </p>
                )}

                <div>
                  <label
                    htmlFor="acc-current-pw"
                    className="mb-1.5 block text-xs text-white/60"
                  >
                    Current Password
                  </label>
                  <input
                    id="acc-current-pw"
                    type="password"
                    required
                    disabled={!status?.apiConnected}
                    value={currentPassword}
                    onChange={(e) => setCurrentPassword(e.target.value)}
                    className="w-full rounded-xl border border-white/10 bg-[#0A0A0B] px-3.5 py-2 text-sm text-white disabled:cursor-not-allowed disabled:opacity-45"
                  />
                </div>

                <div>
                  <label htmlFor="acc-new-pw" className="mb-1.5 block text-xs text-white/60">
                    New Password
                  </label>
                  <input
                    id="acc-new-pw"
                    type="password"
                    required
                    minLength={8}
                    disabled={!status?.apiConnected}
                    value={nextPassword}
                    onChange={(e) => setNextPassword(e.target.value)}
                    placeholder="Minimum 8 characters"
                    className="w-full rounded-xl border border-white/10 bg-[#0A0A0B] px-3.5 py-2 text-sm text-white placeholder:text-white/30 disabled:cursor-not-allowed disabled:opacity-45"
                  />
                </div>

                <div className="flex items-center gap-3">
                  <button
                    type="submit"
                    disabled={!status?.apiConnected || passwordStatus === 'saving'}
                    className="rounded-full bg-white px-5 py-2 text-xs font-semibold text-[#0A0A0B] transition hover:bg-white/90 disabled:cursor-not-allowed disabled:opacity-45"
                  >
                    {passwordStatus === 'saving' ? 'Saving...' : 'Save Password'}
                  </button>
                  {passwordStatus === 'saved' && (
                    <span className="text-xs font-medium text-[#5BC883]">{passwordMessage}</span>
                  )}
                  {passwordStatus === 'error' && (
                    <span className="text-xs font-medium text-red-300">{passwordMessage}</span>
                  )}
                </div>
              </form>
            </div>
          </section>
        )}
      </div>
    </div>
  );
}
