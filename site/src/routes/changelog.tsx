import { createFileRoute } from "@tanstack/react-router";
import { useState } from "react";
import { Inline, RELEASES, formatDate, type Release } from "../lib/releases";
import LATEST from "../data/latest.json";
import { seo } from "../lib/seo";
import { SITE_URL } from "../lib/site";

// Release notes as published on GitHub (English part), fetched at build time by
// scripts/build-data.mjs. The newest four are shown in full, the others as rows.

const TITLE = "Changelog: what's new in Caramel";
const DESCRIPTION =
  "Every Caramel release, newest first, with the notes published on GitHub: new features, fixes and what to know before updating your media server.";
const FULL_COUNT = 4;

const jsonLd = {
  "@context": "https://schema.org",
  "@graph": [
    {
      "@type": "WebPage",
      "@id": `${SITE_URL}/changelog#webpage`,
      url: `${SITE_URL}/changelog`,
      name: TITLE,
      description: DESCRIPTION,
      inLanguage: "en",
      isPartOf: { "@id": `${SITE_URL}/#website` },
      about: { "@id": `${SITE_URL}/#software` },
      dateModified: LATEST.updated ?? undefined,
    },
    {
      "@type": "BreadcrumbList",
      itemListElement: [
        { "@type": "ListItem", position: 1, name: "Caramel", item: `${SITE_URL}/` },
        { "@type": "ListItem", position: 2, name: "Changelog", item: `${SITE_URL}/changelog` },
      ],
    },
  ],
};

export const Route = createFileRoute("/changelog")({
  head: () => seo({ title: TITLE, description: DESCRIPTION, path: "/changelog", jsonLd }),
  component: ChangelogPage,
});

type Filter = "all" | "stable" | "beta";
const FILTERS: { id: Filter; label: string }[] = [
  { id: "all", label: "All" },
  { id: "stable", label: "Stable" },
  { id: "beta", label: "Beta" },
];

function ChangelogPage() {
  const [filter, setFilter] = useState<Filter>("all");
  const shown = RELEASES.filter((r) => filter === "all" || (filter === "beta" ? r.prerelease : !r.prerelease));
  const full = shown.slice(0, FULL_COUNT);
  const rest = shown.slice(FULL_COUNT);

  return (
    <main id="main" className="flex flex-col items-center px-5 sm:px-10">
      <div className="flex flex-col items-center pt-16 pb-10 sm:pt-24">
        <p className="eyebrow">Changelog</p>
        <h1 className="mt-[14px] text-center text-[44px] leading-[1.05] font-extrabold tracking-[-1.6px] text-balance sm:text-[64px] sm:tracking-[-2.4px]">
          What's new in Caramel.
        </h1>
        <p className="mt-5 max-w-[600px] text-center text-[17px] leading-relaxed text-body text-pretty sm:text-[19px]">
          Every release, newest first, with the notes published on GitHub. Each stable release gathers what its betas brought.
        </p>
        <div role="group" aria-label="Show releases" className="mt-8 flex gap-0.5 rounded-full bg-pill p-1">
          {FILTERS.map((f) => (
            <button
              key={f.id}
              type="button"
              aria-pressed={filter === f.id}
              onClick={() => setFilter(f.id)}
              className={`cursor-pointer rounded-full px-[18px] py-2 text-[15px] transition-colors ${
                filter === f.id ? "bg-ink font-bold text-white" : "font-semibold text-tab hover:text-ink"
              }`}
            >
              {f.label}
            </button>
          ))}
        </div>
      </div>

      <div className="w-full max-w-[760px]">
        {full.map((r) => (
          <ReleaseEntry key={r.tag} release={r} />
        ))}
      </div>

      {rest.length > 0 && (
        <section aria-labelledby="earlier" className="mb-24 w-full max-w-[760px] border-t border-line-2 pt-14">
          <h2 id="earlier" className="text-[26px] font-extrabold tracking-[-0.6px]">
            Earlier releases
          </h2>
          <ul className="mt-6">
            {rest.map((r) => (
              <li key={r.tag} className="border-t border-line-2 first:border-t-0">
                <a
                  href={r.url}
                  className="grid grid-cols-[1fr_auto] items-baseline gap-x-4 gap-y-1 py-3.5 hover:bg-soft sm:grid-cols-[150px_64px_1fr_100px] sm:items-center"
                >
                  <span className="font-mono text-sm font-semibold">{r.version}</span>
                  <span className="justify-self-end sm:justify-self-start">
                    {!r.prerelease && <Badge stable />}
                  </span>
                  <span className="col-span-2 text-[15px] text-text sm:col-span-1">{r.title}</span>
                  <time dateTime={r.date} className="col-span-2 text-[13px] text-muted sm:col-span-1 sm:text-right">
                    {formatDate(r.date)}
                  </time>
                </a>
              </li>
            ))}
          </ul>
        </section>
      )}
    </main>
  );
}

function Badge({ stable }: { stable: boolean }) {
  return (
    <span
      className={`rounded-full px-2.5 py-[3px] text-xs font-bold whitespace-nowrap ${stable ? "bg-ok-bg text-ok" : "bg-chip text-tab"}`}
    >
      {stable ? "Stable" : "Beta"}
    </span>
  );
}

function ReleaseEntry({ release: r }: { release: Release }) {
  const id = `v${r.version.replace(/\./g, "-")}`;
  return (
    <article id={id} aria-labelledby={`${id}-title`} className="flex flex-col border-t border-line-2 py-14">
      <div className="flex flex-wrap items-center gap-3">
        <a href={r.url} className="font-mono text-[15px] font-semibold hover:underline">
          {r.version}
        </a>
        <Badge stable={!r.prerelease} />
        <time dateTime={r.date} className="text-sm text-muted">
          {formatDate(r.date)}
        </time>
      </div>
      <h2 id={`${id}-title`} className="mt-4 text-[24px] leading-[1.2] font-extrabold tracking-[-0.6px] text-balance sm:text-[30px] sm:tracking-[-0.8px]">
        {r.title}
      </h2>
      {r.intro.map((p) => (
        <p key={p} className="mt-3.5 text-[17px] leading-[1.65] text-body">
          <Inline text={p} />
        </p>
      ))}
      {r.sections.map((s) => (
        <section key={s.heading} className="mt-7">
          <h3 className="text-sm font-bold text-caramel-text">{s.heading}</h3>
          <ul className="mt-2.5 flex flex-col gap-2.5">
            {s.items.map((item) => (
              <li key={item} className="flex gap-3 text-base leading-[1.65] text-text">
                <span aria-hidden="true" className="mt-[11px] h-[5px] w-[5px] shrink-0 rounded-full bg-dot" />
                <span className="min-w-0 flex-1">
                  <Inline text={item} />
                </span>
              </li>
            ))}
          </ul>
        </section>
      ))}
    </article>
  );
}
