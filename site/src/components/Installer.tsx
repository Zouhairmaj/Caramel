import { createContext, useContext, useEffect, useId, useState, type ReactNode } from "react";
import { INSTALL_TARGETS, type OsId } from "../lib/site";

// One line to copy per system (no download button, choice of Zouhair, 9/12).
// The three installers of the home page share the selected tab; the tab matching
// the visitor's system is picked once the page is loaded.

const OsContext = createContext<{ os: OsId; setOs: (os: OsId) => void }>({
  os: "macos",
  setOs: () => {},
});

function detectOs(): OsId | null {
  const nav = navigator as Navigator & { userAgentData?: { platform?: string } };
  const platform = `${nav.userAgentData?.platform ?? ""} ${navigator.platform ?? ""} ${navigator.userAgent}`.toLowerCase();
  if (/android|iphone|ipad|ipod/.test(platform)) return null;
  if (platform.includes("win")) return "windows";
  if (platform.includes("mac")) return "macos";
  if (/linux|x11|cros/.test(platform)) return "linux";
  return null;
}

export function OsProvider({ children }: { children: ReactNode }) {
  const [os, setOs] = useState<OsId>("macos");
  useEffect(() => {
    const detected = detectOs();
    if (detected) setOs(detected);
  }, []);
  return <OsContext.Provider value={{ os, setOs }}>{children}</OsContext.Provider>;
}

function CopyIcon() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true" className="h-[15px] w-[15px] fill-none stroke-current stroke-2 [stroke-linecap:round] [stroke-linejoin:round]">
      <rect width="14" height="14" x="8" y="8" rx="2" ry="2" />
      <path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2" />
    </svg>
  );
}

function CheckIcon() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true" className="h-[15px] w-[15px] fill-none stroke-current stroke-[2.5] [stroke-linecap:round] [stroke-linejoin:round]">
      <path d="M20 6 9 17l-5-5" />
    </svg>
  );
}

function CopyButton({ text, variant }: { text: string; variant: "dark" | "light" }) {
  const [copied, setCopied] = useState(false);
  useEffect(() => {
    if (!copied) return;
    const t = setTimeout(() => setCopied(false), 1800);
    return () => clearTimeout(t);
  }, [copied]);

  async function copy() {
    try {
      await navigator.clipboard.writeText(text);
      setCopied(true);
    } catch {
      // Clipboard refused (old browser, no HTTPS): the line stays selectable.
    }
  }

  const look =
    variant === "dark"
      ? "rounded-[10px] bg-caramel-strong px-3 py-3 sm:px-4 sm:py-[11px] text-sm hover:bg-[#ad450c]"
      : "rounded-lg bg-ink px-3 py-2 text-[13px] hover:bg-black";
  return (
    <button
      type="button"
      onClick={copy}
      className={`inline-flex shrink-0 cursor-pointer items-center gap-2 font-sans font-bold text-white transition-colors ${look}`}
      aria-label={copied ? "Copied" : `Copy: ${text}`}
    >
      {copied ? <CheckIcon /> : <CopyIcon />}
      <span className="hidden sm:inline" aria-hidden="true">
        {copied ? "Copied" : "Copy"}
      </span>
      <span className="sr-only" aria-live="polite">
        {copied ? "Copied to the clipboard" : ""}
      </span>
    </button>
  );
}

/**
 * OS tabs and the command line for the selected system.
 * `dark`: hero and final call. `light`: Install section, with the help line.
 */
export function Installer({ variant, showNote = false }: { variant: "dark" | "light"; showNote?: boolean }) {
  const { os, setOs } = useContext(OsContext);
  const id = useId();
  const target = INSTALL_TARGETS.find((t) => t.id === os) ?? INSTALL_TARGETS[0];

  function onKeyDown(event: React.KeyboardEvent<HTMLDivElement>) {
    const index = INSTALL_TARGETS.findIndex((t) => t.id === os);
    let next = index;
    if (event.key === "ArrowRight") next = (index + 1) % INSTALL_TARGETS.length;
    else if (event.key === "ArrowLeft") next = (index - 1 + INSTALL_TARGETS.length) % INSTALL_TARGETS.length;
    else if (event.key === "Home") next = 0;
    else if (event.key === "End") next = INSTALL_TARGETS.length - 1;
    else return;
    event.preventDefault();
    const nextId = INSTALL_TARGETS[next].id;
    setOs(nextId);
    document.getElementById(`${id}-tab-${nextId}`)?.focus();
  }

  const box =
    variant === "dark"
      ? "rounded-[14px] bg-ink py-2 pr-2 pl-4 sm:pl-[22px] text-cream"
      : "rounded-[14px] border border-line-2 bg-white py-2.5 pr-2.5 pl-4 sm:py-[14px] sm:pr-[14px] sm:pl-5 text-ink";

  return (
    // data-installer: scripts/build-agent-files.mjs lists every system here in
    // the Markdown copy of the page, instead of the selected tab only.
    <div data-installer="" className="flex w-full flex-col items-center gap-[14px]">
      <div
        role="tablist"
        aria-label="Your system"
        onKeyDown={onKeyDown}
        className="flex max-w-full flex-nowrap gap-0.5 overflow-x-auto rounded-full bg-pill p-1 [scrollbar-width:none]"
      >
        {INSTALL_TARGETS.map((t) => {
          const selected = t.id === os;
          return (
            <button
              key={t.id}
              type="button"
              role="tab"
              id={`${id}-tab-${t.id}`}
              aria-selected={selected}
              aria-controls={`${id}-panel`}
              tabIndex={selected ? 0 : -1}
              onClick={() => setOs(t.id)}
              className={`cursor-pointer whitespace-nowrap shrink-0 rounded-full px-2.5 py-2 text-[13px] min-[380px]:px-3 sm:px-4 sm:text-[15px] transition-colors ${
                selected ? "bg-ink font-bold text-white" : "font-semibold text-tab hover:text-ink"
              }`}
            >
              {t.label}
            </button>
          );
        })}
      </div>

      <div
        id={`${id}-panel`}
        role="tabpanel"
        aria-labelledby={`${id}-tab-${target.id}`}
        className={`flex w-full max-w-[600px] items-center gap-2 font-mono text-[11px] min-[380px]:gap-3 min-[380px]:text-xs sm:gap-[14px] sm:text-[15px] ${box}`}
      >
        <span aria-hidden="true" className={`shrink-0 select-none ${variant === "dark" ? "text-[#9C9088]" : "text-muted"}`}>
          {target.prompt}
        </span>
        <code className="min-w-0 flex-1 overflow-x-auto py-1 leading-relaxed [overflow-wrap:normal] [scrollbar-width:none] sm:whitespace-nowrap">
          {target.command}
        </code>
        <CopyButton key={target.command} text={target.command} variant={variant} />
      </div>

      {(showNote || target.comingSoon) && (
        <p className="max-w-[600px] text-center text-sm leading-relaxed text-muted">
          {showNote && target.note}
          {showNote && target.comingSoon && " "}
          {target.comingSoon && <span className="font-semibold text-tab">{target.comingSoon}</span>}
        </p>
      )}
    </div>
  );
}
