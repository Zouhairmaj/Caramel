import { AlertCircle, Plus, X } from 'lucide-react';
import { useEffect, useId, useRef, useState } from 'react';
import { apiErrorMessage } from '@/api/client';
import {
  useCreateUser,
  useDeleteUser,
  useResetUserPassword,
  useUpdatePassword,
  useUsers,
} from '@/api/queries';
import type { SessionUser } from '@/api/types';

/** Same minimum as the server (`MIN_PASSWORD_LEN`). */
export const MIN_PASSWORD_LENGTH = 8;

const AVATAR_TONES = [
  'border-[#F0A04B]/60 bg-[#F0A04B]/12 text-white',
  'border-[#5BC883]/50 bg-[#5BC883]/12 text-[#5BC883]',
  'border-[#7AA7FF]/50 bg-[#7AA7FF]/12 text-[#9CBDFF]',
  'border-[#E58FD0]/50 bg-[#E58FD0]/12 text-[#E58FD0]',
];

function initial(user: SessionUser): string {
  return (user.display_name || user.username).charAt(0).toUpperCase();
}

function since(user: SessionUser): string {
  return user.created_at.slice(0, 10);
}

const inputClass =
  'mt-1.5 h-[44px] w-full rounded-[12px] border border-white/10 bg-white/[0.06] px-4 text-[14px] text-white placeholder:text-white/30';

function ErrorLine({ message }: { message: string | null }) {
  if (!message) return null;
  return (
    <p role="alert" className="flex items-center gap-1.5 text-[12.5px] text-[#FF6B5E]">
      <AlertCircle className="h-3.5 w-3.5 shrink-0" />
      {message}
    </p>
  );
}

function Modal({
  title,
  onClose,
  children,
}: {
  title: React.ReactNode;
  onClose: () => void;
  children: React.ReactNode;
}) {
  const titleId = useId();
  const dialogRef = useRef<HTMLDivElement>(null);
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;
  // Read during the first render, before an autoFocus field inside takes focus.
  const [opener] = useState(() =>
    document.activeElement instanceof HTMLElement ? document.activeElement : null,
  );

  // Keep keyboard focus inside the dialog, close on Escape, give focus back on close.
  useEffect(() => {
    const dialog = dialogRef.current;
    if (!dialog) return;
    const focusables = () =>
      Array.from(
        dialog.querySelectorAll<HTMLElement>(
          'button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [href], [tabindex]:not([tabindex="-1"])',
        ),
      );
    // Start on the field marked data-autofocus (React's autoFocus leaves no attribute),
    // else on the first control.
    if (!dialog.contains(document.activeElement)) {
      const preferred = dialog.querySelector<HTMLElement>('[data-autofocus]');
      (preferred ?? focusables()[0] ?? dialog).focus();
    }

    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.stopPropagation();
        onCloseRef.current();
        return;
      }
      if (event.key !== 'Tab') return;
      const items = focusables();
      if (items.length === 0) {
        event.preventDefault();
        return;
      }
      const first = items[0];
      const last = items[items.length - 1];
      const active = document.activeElement;
      if (event.shiftKey && (active === first || !dialog.contains(active))) {
        event.preventDefault();
        last.focus();
      } else if (!event.shiftKey && (active === last || !dialog.contains(active))) {
        event.preventDefault();
        first.focus();
      }
    };
    document.addEventListener('keydown', onKeyDown, true);
    return () => {
      document.removeEventListener('keydown', onKeyDown, true);
      opener?.focus();
    };
  }, [opener]);

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-[#0A0A0B]/75 px-4 backdrop-blur-md"
      onClick={onClose}
    >
      <div
        ref={dialogRef}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        tabIndex={-1}
        className="kite-glass-modal w-full max-w-[460px] rounded-[22px] p-6 outline-none"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-start justify-between gap-4">
          <div id={titleId} className="min-w-0">
            {title}
          </div>
          <button
            type="button"
            aria-label="Close"
            onClick={onClose}
            className="flex h-8 w-8 shrink-0 items-center justify-center rounded-full text-white/55 hover:bg-white/10 hover:text-white"
          >
            <X className="h-4 w-4" />
          </button>
        </div>
        {children}
      </div>
    </div>
  );
}

/** Kite 8.1b Add Profile (DRAFT). */
function AddProfileModal({ onClose }: { onClose: () => void }) {
  const createUser = useCreateUser();
  const [displayName, setDisplayName] = useState('');
  const [username, setUsername] = useState('');
  const [usernameTouched, setUsernameTouched] = useState(false);
  const [password, setPassword] = useState('');
  const [role, setRole] = useState<'member' | 'admin'>('member');
  const [error, setError] = useState<string | null>(null);

  const onNameChange = (value: string) => {
    setDisplayName(value);
    // Suggest a username from the name until the admin types their own.
    if (!usernameTouched) {
      setUsername(
        value
          .normalize('NFD')
          .replace(/[̀-ͯ]/g, '')
          .toLowerCase()
          .replace(/[^a-z0-9._-]+/g, ''),
      );
    }
  };

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    setError(null);
    if (!username.trim()) {
      setError('Choose a username.');
      return;
    }
    if (password.length < MIN_PASSWORD_LENGTH) {
      setError(`The password needs at least ${MIN_PASSWORD_LENGTH} characters.`);
      return;
    }
    try {
      await createUser.mutateAsync({
        username: username.trim(),
        displayName: displayName.trim(),
        password,
        role,
      });
      onClose();
    } catch (err) {
      setError(apiErrorMessage(err, 'The profile could not be created. Try again.'));
    }
  };

  return (
    <Modal
      onClose={onClose}
      title={
        <div>
          <h2 className="text-[18px] font-semibold text-white">Add Profile</h2>
          <p className="mt-1 text-[13px] leading-[19px] text-white/50">
            Each profile has its own watch history, resume points and watched marks, in the
            browser and in Infuse.
          </p>
        </div>
      }
    >
      <form onSubmit={handleSubmit} className="mt-5 space-y-4">
        <div>
          <label htmlFor="new-profile-name" className="block text-[12px] font-medium text-white/52">
            Name
          </label>
          <input
            id="new-profile-name"
            type="text"
            autoFocus
            data-autofocus
            value={displayName}
            onChange={(e) => onNameChange(e.target.value)}
            placeholder="Maman"
            className={inputClass}
          />
        </div>
        <div>
          <label
            htmlFor="new-profile-username"
            className="block text-[12px] font-medium text-white/52"
          >
            Username
          </label>
          <input
            id="new-profile-username"
            type="text"
            autoCapitalize="none"
            autoCorrect="off"
            spellCheck={false}
            value={username}
            onChange={(e) => {
              setUsernameTouched(true);
              setUsername(e.target.value);
            }}
            placeholder="maman"
            className={inputClass}
          />
          <p className="mt-1.5 text-[12px] text-white/42">
            Used to sign in, here and in Infuse. Letters, digits, . - _
          </p>
        </div>
        <div>
          <label
            htmlFor="new-profile-password"
            className="block text-[12px] font-medium text-white/52"
          >
            Password
          </label>
          <input
            id="new-profile-password"
            type="password"
            autoComplete="new-password"
            value={password}
            onChange={(e) => setPassword(e.target.value)}
            placeholder={`At least ${MIN_PASSWORD_LENGTH} characters`}
            className={inputClass}
          />
        </div>
        <div>
          <span className="block text-[12px] font-medium text-white/52">Role</span>
          <div className="mt-1.5 grid grid-cols-2 gap-2">
            {(['member', 'admin'] as const).map((r) => (
              <button
                key={r}
                type="button"
                aria-pressed={role === r}
                onClick={() => setRole(r)}
                className={`h-10 rounded-[10px] border text-[13px] font-medium transition ${
                  role === r
                    ? 'border-[#F0A04B] bg-[#F0A04B]/15 text-white'
                    : 'border-white/10 bg-white/[0.04] text-white/65'
                }`}
              >
                {r === 'member' ? 'Member' : 'Admin'}
              </button>
            ))}
          </div>
          <p className="mt-1.5 text-[12px] text-white/42">
            Members watch. Admins also manage libraries, settings and profiles.
          </p>
        </div>

        <ErrorLine message={error} />

        <div className="flex justify-end gap-2.5 pt-2">
          <button
            type="button"
            onClick={onClose}
            className="h-10 rounded-full border border-white/12 px-4 text-[13px] font-medium text-white/80 hover:bg-white/10"
          >
            Cancel
          </button>
          <button
            type="submit"
            disabled={createUser.isPending}
            className="h-10 rounded-full bg-white px-5 text-[13px] font-semibold text-[#0A0A0B] hover:bg-white/90 disabled:opacity-60"
          >
            {createUser.isPending ? 'Adding…' : 'Add Profile'}
          </button>
        </div>
      </form>
    </Modal>
  );
}

/** Kite 8.1c Edit Profile (DRAFT): new password, or remove the profile. */
function EditProfileModal({
  user,
  tone,
  onClose,
}: {
  user: SessionUser;
  tone: string;
  onClose: () => void;
}) {
  const resetPassword = useResetUserPassword();
  const deleteUser = useDeleteUser();
  const [password, setPassword] = useState('');
  const [confirmRemove, setConfirmRemove] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [done, setDone] = useState(false);
  const name = user.display_name || user.username;

  const handleReset = async (e: React.FormEvent) => {
    e.preventDefault();
    setError(null);
    if (password.length < MIN_PASSWORD_LENGTH) {
      setError(`The password needs at least ${MIN_PASSWORD_LENGTH} characters.`);
      return;
    }
    try {
      await resetPassword.mutateAsync({ id: user.id, password });
      setPassword('');
      setDone(true);
    } catch (err) {
      setError(apiErrorMessage(err, 'The password could not be changed. Try again.'));
    }
  };

  const handleRemove = async () => {
    setError(null);
    if (!confirmRemove) {
      setConfirmRemove(true);
      return;
    }
    try {
      await deleteUser.mutateAsync(user.id);
      onClose();
    } catch (err) {
      setError(apiErrorMessage(err, 'The profile could not be removed. Try again.'));
    }
  };

  return (
    <Modal
      onClose={onClose}
      title={
        <div className="flex items-center gap-3.5">
          <div
            className={`flex h-11 w-11 items-center justify-center rounded-full border text-[16px] font-semibold ${tone}`}
          >
            {initial(user)}
          </div>
          <div>
            <h2 className="text-[18px] font-semibold text-white">{name}</h2>
            <p className="text-[13px] text-white/50">
              {user.username} · {user.role === 'admin' ? 'Admin' : 'Member'} · Since{' '}
              {since(user)}
            </p>
          </div>
        </div>
      }
    >
      <form onSubmit={handleReset} className="mt-5 space-y-4">
        <div>
          <label
            htmlFor="reset-profile-password"
            className="block text-[12px] font-medium text-white/52"
          >
            New password
          </label>
          <input
            id="reset-profile-password"
            type="password"
            autoComplete="new-password"
            value={password}
            onChange={(e) => {
              setDone(false);
              setPassword(e.target.value);
            }}
            placeholder={`At least ${MIN_PASSWORD_LENGTH} characters`}
            className={inputClass}
          />
          <p className="mt-1.5 text-[12px] text-white/42">
            {done
              ? `Password changed. ${name} is signed out everywhere until they use the new one.`
              : `Signs ${name} out everywhere (browser, Infuse). Share the new password with them.`}
          </p>
        </div>

        <ErrorLine message={error} />

        <div className="flex flex-wrap items-center justify-between gap-2.5 pt-2">
          <button
            type="button"
            onClick={handleRemove}
            disabled={deleteUser.isPending}
            className="h-10 rounded-full border border-[#FF6B5E]/30 bg-[#E5735C]/12 px-4 text-[13px] font-semibold whitespace-nowrap text-[#FF6B5E] hover:bg-[#E5735C]/20 disabled:opacity-60"
          >
            {confirmRemove ? 'Click again to remove' : 'Remove Profile'}
          </button>
          <div className="flex gap-2.5">
            <button
              type="button"
              onClick={onClose}
              className="h-10 rounded-full border border-white/12 px-4 text-[13px] font-medium text-white/80 hover:bg-white/10"
            >
              {done ? 'Done' : 'Cancel'}
            </button>
            <button
              type="submit"
              disabled={resetPassword.isPending}
              className="h-10 rounded-full bg-white px-5 text-[13px] font-semibold whitespace-nowrap text-[#0A0A0B] hover:bg-white/90 disabled:opacity-60"
            >
              Set Password
            </button>
          </div>
        </div>
      </form>
    </Modal>
  );
}

/** Kite 8.1 Settings — Users & Family (v1: local profiles, no invite links or permissions yet). */
export function UsersPanel({ currentUserId }: { currentUserId: string | undefined }) {
  const { data: users = [], isLoading, error } = useUsers(true);
  const [adding, setAdding] = useState(false);
  const [editing, setEditing] = useState<{ user: SessionUser; tone: string } | null>(null);

  return (
    <div className="space-y-5">
      <div className="flex flex-wrap items-center justify-between gap-4">
        <div>
          <h2 className="text-[22px] font-semibold tracking-[-0.3px] text-white">
            Users &amp; Family
          </h2>
          <p className="mt-1 text-[13px] text-white/50">
            One profile per person: separate watch history, resume points and watched marks.
          </p>
        </div>
        <button
          type="button"
          onClick={() => setAdding(true)}
          className="flex h-10 items-center gap-2 rounded-full bg-white px-4 text-[13px] font-semibold text-[#0A0A0B] hover:bg-white/90"
        >
          <Plus className="h-4 w-4" />
          Add Profile
        </button>
      </div>

      <div className="kite-settings-card divide-y divide-white/[0.07]">
        {isLoading && <p className="px-5 py-4 text-[13px] text-white/50">Loading profiles…</p>}
        {error && (
          <p className="px-5 py-4 text-[13px] text-[#FF6B5E]">
            {apiErrorMessage(error, 'Profiles could not be loaded.')}
          </p>
        )}
        {users.map((user, index) => {
          const tone = AVATAR_TONES[index % AVATAR_TONES.length];
          const isSelf = user.id === currentUserId;
          return (
            <div key={user.id} className="flex items-center justify-between gap-4 px-5 py-4">
              <div className="flex min-w-0 items-center gap-4">
                <div
                  className={`flex h-10 w-10 shrink-0 items-center justify-center rounded-full border text-[15px] font-semibold ${tone}`}
                >
                  {initial(user)}
                </div>
                <div className="min-w-0">
                  <p className="truncate text-[15px] font-medium text-white">
                    {user.display_name || user.username}
                    {user.role === 'admin' && (
                      <span className="text-[12px] font-semibold text-[#F0A04B]"> · Admin</span>
                    )}
                    {isSelf && <span className="text-[12px] text-white/45"> · You</span>}
                  </p>
                  <p className="truncate text-[12.5px] text-white/45">
                    {user.username} · Separate watch history · Since {since(user)}
                  </p>
                </div>
              </div>
              {isSelf ? (
                // Your own password changes in Account (it asks for the current one).
                <span className="w-[58px] shrink-0" />
              ) : (
                <button
                  type="button"
                  onClick={() => setEditing({ user, tone })}
                  className="h-8 w-[58px] shrink-0 rounded-full border border-white/12 bg-white/[0.04] text-[12.5px] font-medium text-white hover:bg-white/10"
                >
                  Edit
                </button>
              )}
            </div>
          );
        })}
      </div>

      {adding && <AddProfileModal onClose={() => setAdding(false)} />}
      {editing && (
        <EditProfileModal
          user={editing.user}
          tone={editing.tone}
          onClose={() => setEditing(null)}
        />
      )}
    </div>
  );
}

/** Settings › Account: change your own password (other sessions are signed out). */
export function ChangePasswordCard() {
  const updatePassword = useUpdatePassword();
  const [current, setCurrent] = useState('');
  const [next, setNext] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [saved, setSaved] = useState(false);

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    setError(null);
    setSaved(false);
    if (next.length < MIN_PASSWORD_LENGTH) {
      setError(`The new password needs at least ${MIN_PASSWORD_LENGTH} characters.`);
      return;
    }
    try {
      await updatePassword.mutateAsync({ current, next });
      setCurrent('');
      setNext('');
      setSaved(true);
    } catch (err) {
      setError(apiErrorMessage(err, 'The password could not be changed. Try again.'));
    }
  };

  return (
    <form onSubmit={handleSubmit} className="kite-settings-card space-y-4 p-5">
      <div>
        <p className="text-[14px] font-medium text-white">Change password</p>
        <p className="mt-0.5 text-[12.5px] text-white/45">
          You stay signed in here; other browsers and Infuse will ask for the new password.
        </p>
      </div>
      <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
        <div>
          <label htmlFor="current-password" className="block text-[12px] font-medium text-white/52">
            Current password
          </label>
          <input
            id="current-password"
            type="password"
            autoComplete="current-password"
            value={current}
            onChange={(e) => setCurrent(e.target.value)}
            className={inputClass}
          />
        </div>
        <div>
          <label htmlFor="next-password" className="block text-[12px] font-medium text-white/52">
            New password
          </label>
          <input
            id="next-password"
            type="password"
            autoComplete="new-password"
            value={next}
            onChange={(e) => setNext(e.target.value)}
            placeholder={`At least ${MIN_PASSWORD_LENGTH} characters`}
            className={inputClass}
          />
        </div>
      </div>
      <ErrorLine message={error} />
      {saved && <p className="text-[12.5px] text-[#5BC883]">Password changed.</p>}
      <div className="flex justify-end">
        <button
          type="submit"
          disabled={updatePassword.isPending || !current || !next}
          className="h-10 rounded-full bg-white px-5 text-[13px] font-semibold text-[#0A0A0B] hover:bg-white/90 disabled:opacity-50"
        >
          Change Password
        </button>
      </div>
    </form>
  );
}
