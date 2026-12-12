import { avatarColor } from '@/lib/avatar';

/**
 * Account avatar (CAR-206, Kite « Avatar » option 2): a solid circle in the account's own
 * colour with its initial in bold white. `className` sets the size and font size.
 */
export function Avatar({
  username,
  name,
  className = '',
}: {
  /** Login name: picks the colour, same as the menu bar and the Windows panel. */
  username: string;
  /** Name whose first letter is shown (display name); the username when left out. */
  name?: string;
  className?: string;
}) {
  const letter = ((name || username).trim().charAt(0) || 'C').toUpperCase();
  return (
    <span
      aria-hidden="true"
      className={`flex shrink-0 items-center justify-center rounded-full font-bold text-white ${className}`}
      style={{ backgroundColor: avatarColor(username) }}
    >
      {letter}
    </span>
  );
}
