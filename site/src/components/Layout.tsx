import { Link } from "@tanstack/react-router";
import { CaramelLogo } from "./BrandMarks";
import { GITHUB_URL, ISSUES_URL } from "../lib/site";

export function SiteNav() {
  return (
    <header className="border-b border-line">
      <nav
        aria-label="Main"
        className="mx-auto flex max-w-[1440px] items-center justify-between gap-6 px-5 py-4 sm:px-10 sm:py-[22px] xl:px-[120px]"
      >
        <Link to="/" aria-label="Caramel, home" className="shrink-0">
          <CaramelLogo title="Caramel" className="h-auto w-[112px] sm:w-[136px]" />
        </Link>
        <ul className="hidden items-center gap-[34px] text-[15px] font-medium text-nav md:flex">
          <li>
            <Link to="/" hash="features" className="hover:text-ink">
              What it does
            </Link>
          </li>
          <li>
            <Link to="/" hash="install" className="hover:text-ink">
              Install
            </Link>
          </li>
          <li>
            <Link to="/changelog" className="hover:text-ink" activeProps={{ "aria-current": "page", className: "text-ink" }}>
              Changelog
            </Link>
          </li>
          <li>
            <a href={GITHUB_URL} className="hover:text-ink">
              GitHub
            </a>
          </li>
        </ul>
        <Link
          to="/"
          hash="install"
          className="whitespace-nowrap rounded-[10px] bg-ink px-[18px] py-2.5 text-sm font-bold text-white hover:bg-black"
        >
          Get Caramel
        </Link>
      </nav>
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
