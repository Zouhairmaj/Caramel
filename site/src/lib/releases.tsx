import type { ReactNode } from "react";
import data from "../data/releases.json";
import { GITHUB_URL } from "./site";

export interface Release {
  version: string;
  tag: string;
  prerelease: boolean;
  date: string;
  url: string;
  title: string;
  intro: string[];
  sections: { heading: string; items: string[] }[];
}

export const RELEASES = data as Release[];

const DATE_FORMAT = new Intl.DateTimeFormat("en-US", {
  month: "short",
  day: "numeric",
  year: "numeric",
  timeZone: "UTC",
});

export function formatDate(iso: string): string {
  return DATE_FORMAT.format(new Date(iso));
}

const TOKEN = /(`[^`]+`)|(\*\*[^*]+\*\*)|(\[[^\]]+\]\([^)\s]+\))|(\(#\d+(?:,\s*#\d+)*\))/g;

/**
 * Renders the little Markdown the release notes use: `code`, **bold**, [links](url)
 * and the pull request references at the end of a line, "(#123, #124)".
 */
export function Inline({ text }: { text: string }) {
  const out: ReactNode[] = [];
  let last = 0;
  let key = 0;
  for (const match of text.matchAll(TOKEN)) {
    const start = match.index ?? 0;
    if (start > last) out.push(text.slice(last, start));
    const [token, code, bold, link, refs] = match;
    if (code) {
      out.push(
        <code key={key++} className="rounded bg-chip px-1 py-0.5 font-mono text-[0.9em]">
          {code.slice(1, -1)}
        </code>,
      );
    } else if (bold) {
      out.push(<strong key={key++}>{bold.slice(2, -2)}</strong>);
    } else if (link) {
      const m = /^\[([^\]]+)\]\(([^)\s]+)\)$/.exec(link);
      const href = m?.[2] ?? "";
      out.push(
        /^https?:\/\//.test(href) ? (
          <a key={key++} href={href} className="underline decoration-dot underline-offset-2 hover:decoration-ink">
            {m?.[1]}
          </a>
        ) : (
          m?.[1]
        ),
      );
    } else if (refs) {
      const numbers = refs.match(/\d+/g) ?? [];
      out.push(
        <span key={key++} className="text-muted">
          (
          {numbers.map((n, i) => (
            <span key={n}>
              {i > 0 && ", "}
              <a href={`${GITHUB_URL}/pull/${n}`} className="underline decoration-dot underline-offset-2 hover:text-ink">
                #{n}
              </a>
            </span>
          ))}
          )
        </span>,
      );
    } else {
      out.push(token);
    }
    last = start + token.length;
  }
  if (last < text.length) out.push(text.slice(last));
  return <>{out}</>;
}
