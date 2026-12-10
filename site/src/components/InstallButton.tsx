import { Link } from "@tanstack/react-router";

// « Install Caramel → » to the install guide. Replaces the command line on the
// home page and the /alternative pages (choice of Zouhair, 10/12): the
// command and the OS tabs live in /docs/install.

function Arrow() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true" className="h-[18px] w-[18px] fill-none stroke-current stroke-[2.25] [stroke-linecap:round] [stroke-linejoin:round]">
      <path d="M5 12h14M12 5l7 7-7 7" />
    </svg>
  );
}

export function InstallButton({ label = "Install Caramel", dark = false }: { label?: string; dark?: boolean }) {
  return (
    <Link
      to="/docs/install"
      className={`inline-flex items-center gap-2.5 rounded-xl px-7 py-4 text-[17px] font-bold text-white transition-colors ${
        dark ? "bg-ink hover:bg-black" : "bg-caramel hover:bg-caramel-strong"
      }`}
    >
      {label}
      <Arrow />
    </Link>
  );
}
