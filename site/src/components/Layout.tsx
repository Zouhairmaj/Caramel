import { Link, useRouterState } from "@tanstack/react-router";
import { useEffect, useId, useState } from "react";
import { CaramelLogo } from "./BrandMarks";
import { GITHUB_URL, ISSUES_URL } from "../lib/site";

// Header and footer of every page (CAR-218), the Kite components « En-tête
// site » (site header) and « Pied de page site » (site footer): What it does · Install · Docs · Changelog,
// and a white GitHub button with a grey outline. On a phone, the GitHub icon
// and a menu button.

const GITHUB_PATH =
  "M12 .297c-6.63 0-12 5.373-12 12 0 5.303 3.438 9.8 8.205 11.385.6.113.82-.258.82-.577 0-.285-.01-1.04-.015-2.04-3.338.724-4.042-1.61-4.042-1.61C4.422 18.07 3.633 17.7 3.633 17.7c-1.087-.744.084-.729.084-.729 1.205.084 1.838 1.236 1.838 1.236 1.07 1.835 2.809 1.305 3.495.998.108-.776.417-1.305.76-1.605-2.665-.3-5.466-1.332-5.466-5.93 0-1.31.465-2.38 1.235-3.22-.135-.303-.54-1.523.105-3.176 0 0 1.005-.322 3.3 1.23.96-.267 1.98-.399 3-.405 1.02.006 2.04.138 3 .405 2.28-1.552 3.285-1.23 3.285-1.23.645 1.653.24 2.873.12 3.176.765.84 1.23 1.91 1.23 3.22 0 4.61-2.805 5.625-5.475 5.92.42.36.81 1.096.81 2.22 0 1.606-.015 2.896-.015 3.286 0 .315.21.69.825.57C20.565 22.092 24 17.592 24 12.297c0-6.627-5.373-12-12-12";

function GitHubMark({ className = "h-4 w-4" }: { className?: string }) {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true" className={`${className} fill-ink`}>
      <path d={GITHUB_PATH} />
    </svg>
  );
}

const NAV: { label: string; to: string; hash?: string; section?: string }[] = [
  { label: "What it does", to: "/", hash: "features" },
  { label: "Install", to: "/docs/install" },
  { label: "Docs", to: "/docs", section: "/docs" },
  { label: "Changelog", to: "/changelog", section: "/changelog" },
];

function useCurrentSection(): string {
  const pathname = useRouterState({ select: (s) => s.location.pathname });
  if (pathname === "/docs/install" || pathname.startsWith("/docs/install/")) return "/docs/install";
  if (pathname.startsWith("/docs")) return "/docs";
  if (pathname.startsWith("/changelog")) return "/changelog";
  return "";
}

export function SiteNav() {
  const [open, setOpen] = useState(false);
  const menuId = useId();
  const pathname = useRouterState({ select: (s) => s.location.pathname });
  const current = useCurrentSection();

  // Close the phone menu after a click on one of its links.
  useEffect(() => setOpen(false), [pathname]);

  const isCurrent = (item: (typeof NAV)[number]) => (item.section ?? item.to) === current && !item.hash;

  return (
    <header className="border-b border-line">
      <nav
        aria-label="Main"
        className="mx-auto flex max-w-[1440px] items-center justify-between gap-6 px-5 py-3.5 sm:px-10 sm:py-[22px] xl:px-[120px]"
      >
        <Link to="/" aria-label="Caramel, home" className="shrink-0">
          <CaramelLogo title="Caramel" className="h-auto w-[112px] sm:w-[136px]" />
        </Link>
        <ul className="hidden items-center gap-[34px] text-[15px] font-medium text-nav md:flex">
          {NAV.map((item) => (
            <li key={item.label}>
              <Link
                to={item.to}
                hash={item.hash}
                aria-current={isCurrent(item) ? "page" : undefined}
                className={`hover:text-ink ${isCurrent(item) ? "font-bold text-ink" : ""}`}
              >
                {item.label}
              </Link>
            </li>
          ))}
        </ul>
        <div className="flex items-center gap-2.5">
          <a
            href={GITHUB_URL}
            className="inline-flex h-10 items-center gap-2 rounded-[10px] border border-[#e3dbd2] bg-white px-[11px] text-sm font-bold text-ink hover:border-dot sm:h-auto sm:px-[15px] sm:py-[9px]"
          >
            <GitHubMark />
            <span className="sr-only sm:not-sr-only">GitHub</span>
          </a>
          <button
            type="button"
            aria-expanded={open}
            aria-controls={menuId}
            onClick={() => setOpen((o) => !o)}
            className="inline-flex h-10 w-10 cursor-pointer items-center justify-center rounded-[10px] border border-line-2 bg-white md:hidden"
          >
            <span className="sr-only">{open ? "Close the menu" : "Open the menu"}</span>
            <svg viewBox="0 0 24 24" aria-hidden="true" className="h-[18px] w-[18px] fill-none stroke-ink stroke-2 [stroke-linecap:round]">
              {open ? <path d="M18 6 6 18M6 6l12 12" /> : <path d="M4 5h16M4 12h16M4 19h16" />}
            </svg>
          </button>
        </div>
      </nav>
      <div id={menuId} hidden={!open} className="border-t border-line md:hidden">
        <ul className="flex flex-col px-5 py-2 sm:px-10">
          {NAV.map((item) => (
            <li key={item.label} className="border-b border-line last:border-b-0">
              <Link
                to={item.to}
                hash={item.hash}
                onClick={() => setOpen(false)}
                aria-current={isCurrent(item) ? "page" : undefined}
                className={`block py-3.5 text-base ${isCurrent(item) ? "font-bold text-ink" : "font-medium text-nav"}`}
              >
                {item.label}
              </Link>
            </li>
          ))}
        </ul>
      </div>
    </header>
  );
}

export function SiteFooter() {
  return (
    <footer className="border-t border-line">
      <div className="mx-auto flex max-w-[1440px] flex-col gap-6 px-5 py-10 sm:flex-row sm:items-center sm:justify-between sm:px-10 xl:px-[120px]">
        <div className="flex items-center gap-6">
          <Link to="/" aria-label="Caramel, home" className="shrink-0">
            <CaramelLogo title="Caramel" className="h-auto w-[96px]" />
          </Link>
          <p className="text-sm text-muted">Free and open source. MIT licence.</p>
        </div>
        <ul className="flex flex-wrap gap-x-8 gap-y-2 text-sm font-medium text-nav">
          <li>
            <a href={GITHUB_URL} className="hover:text-ink">
              GitHub
            </a>
          </li>
          <li>
            <Link to="/changelog" className="hover:text-ink">
              Changelog
            </Link>
          </li>
          <li>
            <Link to="/docs" className="hover:text-ink">
              Docs
            </Link>
          </li>
          <li>
            <Link to="/alternative" className="hover:text-ink">
              Alternatives
            </Link>
          </li>
          <li>
            <a href={ISSUES_URL} className="hover:text-ink">
              Report a bug
            </a>
          </li>
        </ul>
      </div>
    </footer>
  );
}
