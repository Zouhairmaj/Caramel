import { useEffect, useState } from "react";

// Copy button of the command lines in the docs (CAR-213, CAR-218).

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

export function CopyButton({ text, variant }: { text: string; variant: "dark" | "light" }) {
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
