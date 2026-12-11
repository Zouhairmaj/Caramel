import { Link } from "@tanstack/react-router";
import type { ReactNode } from "react";
import { CopyButton } from "../CopyButton";
import { DOCS, DOCS_CHECKED_ON, DOCS_CHECKED_VERSION, docPage, docSection, neighbours } from "../../lib/docs";
import { GITHUB_URL, SITE_URL } from "../../lib/site";

// Layout and building blocks of the documentation (CAR-218), from the Kite
// frames « Docs — … »: sidebar on the left, the page in a 720 px column, « On
// this page » on the right. On a phone the sidebar folds into a menu bar.

export interface TocItem {
  id: string;
  label: string;
}

function Sidebar({ path }: { path: string }) {
  return (
    <nav aria-label="Documentation">
      {DOCS.map((section) => (
        <div key={section.title} className="mt-[22px] first:mt-0">
          <p className="mb-1.5 pl-3 font-mono text-[11px] font-semibold tracking-[0.8px] text-muted uppercase">
            {section.title}
          </p>
          <ul>
            {section.pages.map((p) => {
              const current = p.path === path;
              return (
                <li key={p.path}>
                  <Link
                    to={p.path}
                    aria-current={current ? "page" : undefined}
                    className={`block rounded-lg px-3 py-1.5 text-sm ${
                      current ? "bg-[#f6f1ea] font-bold text-ink" : "text-body hover:text-ink"
                    }`}
                  >
                    {p.nav}
                  </Link>
                </li>
              );
            })}
          </ul>
        </div>
      ))}
    </nav>
  );
}

function MenuIcon() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true" className="h-[18px] w-[18px] fill-none stroke-ink stroke-2 [stroke-linecap:round]">
      <path d="M4 5h16M4 12h16M4 19h16" />
    </svg>
  );
}

function Chevron() {
  return (
    <svg
      viewBox="0 0 24 24"
      aria-hidden="true"
      className="ml-auto h-4 w-4 fill-none stroke-tab stroke-2 [stroke-linecap:round] [stroke-linejoin:round] transition-transform group-open:rotate-180"
    >
      <path d="m6 9 6 6 6-6" />
    </svg>
  );
}

/** "Docs / Set up" above the title, and the same trail for search engines. */
function Breadcrumb({ path }: { path: string }) {
  const section = docSection(path);
  const parent = docPage(path).parent;
  return (
    <nav aria-label="Breadcrumb" className="font-mono text-xs text-muted">
      <ol className="flex flex-wrap items-center gap-1.5">
        <li>
          <Link to="/docs" className="hover:text-ink">
            Docs
          </Link>
        </li>
        <li aria-hidden="true">/</li>
        <li>
          {parent ? (
            <Link to={parent} className="hover:text-ink">
              {section.title}
            </Link>
          ) : (
            section.title
          )}
        </li>
      </ol>
    </nav>
  );
}

export function DocsLayout({ path, toc, children }: { path: string; toc: TocItem[]; children: ReactNode }) {
  const page = docPage(path);
  const { prev, next } = neighbours(path);
  const editUrl = `${GITHUB_URL}/edit/alpha/site/src/routes/${routeFile(path)}`;
  return (
    <>
      {/* Phone and tablet: the sidebar folds into this bar. */}
      <details className="group border-b border-line bg-soft lg:hidden">
        <summary className="flex cursor-pointer list-none items-center gap-2.5 px-5 py-3.5 sm:px-10 [&::-webkit-details-marker]:hidden">
          <MenuIcon />
          <span className="text-[15px] font-bold text-ink">{page.nav}</span>
          <span className="sr-only">, open the documentation menu</span>
          <Chevron />
        </summary>
        <div className="border-t border-line px-2 pt-4 pb-6 sm:px-7">
          <Sidebar path={path} />
        </div>
      </details>

      <div className="mx-auto flex max-w-[1440px] gap-12 px-5 sm:px-10 lg:px-10 xl:px-20">
        <aside className="hidden w-[264px] shrink-0 border-r border-line pt-9 pr-6 pb-16 lg:block">
          <div className="sticky top-6">
            <Sidebar path={path} />
          </div>
        </aside>

        <main id="main" className="min-w-0 max-w-[720px] flex-1 pt-8 pb-20 sm:pt-12 sm:pb-24">
          <article>
            <Breadcrumb path={path} />
            {children}
          </article>

          {(prev || next) && (
            <nav aria-label="Previous and next page" className="mt-16 grid gap-3 sm:grid-cols-2 sm:gap-4">
              {prev ? (
                <Link to={prev.path} className="flex flex-col gap-1 rounded-[14px] border border-line-2 px-5 py-[18px] hover:border-dot">
                  <span className="text-[13px] text-muted">Previous</span>
                  <span className="text-base font-bold text-ink">{prev.nav}</span>
                </Link>
              ) : (
                <span className="hidden sm:block" />
              )}
              {next && (
                <Link
                  to={next.path}
                  className="flex flex-col gap-1 rounded-[14px] border border-line-2 px-5 py-[18px] hover:border-dot sm:items-end sm:text-right"
                >
                  <span className="text-[13px] text-muted">Next</span>
                  <span className="text-base font-bold text-ink">{next.nav}</span>
                </Link>
              )}
            </nav>
          )}

          <p className="mt-10 text-[13px] text-muted">
            Last checked against Caramel {DOCS_CHECKED_VERSION} on <time dateTime={DOCS_CHECKED_ON}>December 10, 2026</time> ·{" "}
            <a href={editUrl} className="underline decoration-dot underline-offset-2 hover:text-ink">
              Edit this page on GitHub
            </a>
          </p>
        </main>

        {toc.length > 0 && (
          <aside aria-label="On this page" className="hidden w-[180px] shrink-0 pt-14 xl:block">
            <div className="sticky top-6 flex flex-col gap-2.5">
              <p className="font-mono text-[11px] font-semibold tracking-[0.8px] text-muted uppercase">On this page</p>
              <ul className="flex flex-col gap-2.5">
                {toc.map((t) => (
                  <li key={t.id}>
                    <a href={`#${t.id}`} className="text-[13px] text-tab hover:text-caramel-text">
                      {t.label}
                    </a>
                  </li>
                ))}
              </ul>
            </div>
          </aside>
        )}
      </div>
    </>
  );
}

/** "/docs/players/kodi" -> "docs_.players_.kodi.tsx", for the Edit link. */
function routeFile(path: string): string {
  if (path === "/docs") return "docs.tsx";
  const parts = path.slice(1).split("/");
  return `${parts.map((p, i) => (i < parts.length - 1 ? `${p}_` : p)).join(".")}.tsx`;
}

// ---------------------------------------------------------------- Text blocks

export function H1({ children }: { children: ReactNode }) {
  return (
    <h1 className="mt-3.5 text-[34px] leading-[1.1] font-extrabold tracking-[-1px] text-balance text-ink sm:text-[44px] sm:tracking-[-1.4px]">
      {children}
    </h1>
  );
}

export function Lead({ children }: { children: ReactNode }) {
  return <p className="mt-3.5 text-[17px] leading-[1.6] text-body text-pretty sm:text-[19px]">{children}</p>;
}

export function P({ children }: { children: ReactNode }) {
  return <p className="mt-3 text-base leading-[1.7] text-text">{children}</p>;
}

/** Section title with an anchor link, so every part of a page can be linked to. */
export function H2({ id, children }: { id: string; children: ReactNode }) {
  return (
    <h2
      id={id}
      className="group mt-12 scroll-mt-6 text-[23px] leading-[1.2] font-extrabold tracking-[-0.5px] text-ink sm:mt-[52px] sm:text-[26px] sm:tracking-[-0.6px]"
    >
      {children}
      <a
        href={`#${id}`}
        className="ml-2 text-caramel-text no-underline opacity-0 group-hover:opacity-100 focus:opacity-100"
        aria-label="Link to this section"
        data-anchor=""
      >
        #
      </a>
    </h2>
  );
}

export function H3({ id, children }: { id: string; children: ReactNode }) {
  return (
    <h3 id={id} className="mt-7 scroll-mt-6 text-lg font-bold text-ink">
      {children}
    </h3>
  );
}

export function B({ children }: { children: ReactNode }) {
  return <strong className="font-bold text-ink">{children}</strong>;
}

export function Code({ children }: { children: ReactNode }) {
  return <code className="font-mono text-[14px] break-words text-ink">{children}</code>;
}

export function DocLink({ to, hash, children }: { to: string; hash?: string; children: ReactNode }) {
  return (
    <Link to={to} hash={hash} className="font-semibold text-caramel-text underline decoration-caramel/30 underline-offset-2 hover:decoration-caramel">
      {children}
    </Link>
  );
}

export function ExtLink({ href, children }: { href: string; children: ReactNode }) {
  return (
    <a href={href} className="font-semibold text-caramel-text underline decoration-caramel/30 underline-offset-2 hover:decoration-caramel">
      {children}
    </a>
  );
}

export function Steps({ children }: { children: ReactNode }) {
  return <ol className="mt-1">{children}</ol>;
}

export function Step({ n, title, children }: { n: number; title: string; children?: ReactNode }) {
  return (
    <li id={`step-${n}`} className="mt-[22px] flex scroll-mt-24 items-start gap-4">
      <span
        aria-hidden="true"
        className="flex h-7 w-7 shrink-0 items-center justify-center rounded-full bg-ink font-mono text-[13px] font-bold text-white"
      >
        {n}
      </span>
      <div className="flex min-w-0 flex-1 flex-col">
        <p className="text-base leading-7 font-bold text-ink">{title}</p>
        {children && <div className="mt-1.5 text-base leading-[1.7] text-text [&>*:first-child]:mt-0">{children}</div>}
      </div>
    </li>
  );
}

export function Callout({ title, children, warn = false }: { title: string; children: ReactNode; warn?: boolean }) {
  return (
    <aside
      className={`mt-[22px] flex flex-col gap-1.5 rounded-[14px] border px-5 py-[18px] ${
        warn ? "border-[#f6d9c7] bg-[#fff6f0]" : "border-line-2 bg-soft"
      }`}
    >
      <p className="text-sm font-bold text-ink">
        <strong>{title}</strong>
      </p>
      <div className="text-[15px] leading-[1.65] text-text">{children}</div>
    </aside>
  );
}

/**
 * A line to copy. `phone` is the same command cut with `\` for narrow
 * screens, as in Kite; the copy button always copies `command`.
 */
export function Command({ command, prompt = "$", phone }: { command: string; prompt?: string; phone?: string }) {
  // On a phone, a long line is shown broken with « \ » (`phone`): the copy button then sits
  // in the top-right corner, beside the short first line, so the longer lines get the whole width.
  return (
    <div
      className={`relative mt-3 flex items-center gap-3 rounded-[14px] border border-line-2 bg-white py-3 pr-3 pl-4 font-mono text-[12px] text-ink sm:gap-3.5 sm:py-4 sm:pr-[18px] sm:pl-[18px] sm:text-sm ${
        phone ? "max-sm:pr-4" : ""
      }`}
    >
      {prompt && (
        <span aria-hidden="true" className={`shrink-0 select-none text-[#a89b92] ${phone ? "max-sm:hidden" : ""}`}>
          {prompt}
        </span>
      )}
      {phone ? (
        <>
          <code className="hidden min-w-0 flex-1 overflow-x-auto whitespace-nowrap [scrollbar-width:none] sm:block">{command}</code>
          <code aria-hidden="true" className="min-w-0 flex-1 overflow-x-auto whitespace-pre text-[11.5px] leading-[1.75] [scrollbar-width:none] sm:hidden">
            {phone}
          </code>
          <span className="sr-only sm:hidden">{command}</span>
          <span className="max-sm:absolute max-sm:top-2 max-sm:right-2">
            <CopyButton text={command} variant="light" />
          </span>
        </>
      ) : (
        <>
          <code className="min-w-0 flex-1 overflow-x-auto whitespace-nowrap [scrollbar-width:none]">{command}</code>
          <CopyButton text={command} variant="light" />
        </>
      )}
    </div>
  );
}

/** Several lines, shown as they are (file names, build commands). */
export function CodeBlock({ lines, label }: { lines: string[]; label?: string }) {
  return (
    <pre
      aria-label={label}
      className="mt-3 overflow-x-auto rounded-[14px] border border-line-2 bg-soft px-4 py-4 font-mono text-[12.5px] leading-[1.75] text-ink [scrollbar-width:thin] sm:px-[18px] sm:text-sm"
    >
      <code>{lines.join("\n")}</code>
    </pre>
  );
}

/** A screenshot of the web app, with its caption. */
export function Figure({
  src,
  phoneSrc,
  alt,
  caption,
  width,
  height,
}: {
  src: string;
  phoneSrc?: string;
  alt: string;
  caption: string;
  width: number;
  height: number;
}) {
  return (
    <figure className="mt-5">
      <div className="overflow-hidden rounded-[14px] border border-line-2">
        <picture>
          {phoneSrc && <source media="(max-width: 639px)" srcSet={phoneSrc} />}
          <img src={src} alt={alt} width={width} height={height} loading="lazy" decoding="async" className="block h-auto w-full" />
        </picture>
      </div>
      <figcaption className="mt-2.5 text-[13px] text-muted">{caption}</figcaption>
    </figure>
  );
}

/** Two columns, name and meaning (install options, Kodi differences). */
export function Definitions({ items }: { items: { term: string; text: ReactNode; mono?: boolean }[] }) {
  return (
    <ul className="mt-2">
      {items.map((item) => (
        <li key={item.term} className="flex flex-col gap-1 border-b border-line py-3.5 sm:flex-row sm:gap-5">
          <strong className={`shrink-0 text-sm font-bold text-ink sm:w-[220px] ${item.mono ? "font-mono" : ""}`}>{item.term}</strong>{" "}
          <span className="min-w-0 flex-1 text-[15px] leading-[1.6] text-text">{item.text}</span>
        </li>
      ))}
    </ul>
  );
}

// ---------------------------------------------------------- Structured data

interface DocJsonLd {
  path: string;
  /** "TechArticle" for reference pages, "HowTo" adds the steps. */
  howTo?: { name: string; steps: { name: string; text: string; url?: string }[] };
  faq?: { question: string; answer: string }[];
}

/** WebPage + TechArticle (or HowTo) + BreadcrumbList (+ FAQPage) for a docs page. */
export function docJsonLd({ path, howTo, faq }: DocJsonLd) {
  const page = docPage(path);
  const section = docSection(path);
  const url = `${SITE_URL}${path}`;
  const trail =
    path === "/docs"
      ? [
          { name: "Home", item: `${SITE_URL}/` },
          { name: "Docs", item: url },
        ]
      : [
          { name: "Home", item: `${SITE_URL}/` },
          { name: "Docs", item: `${SITE_URL}/docs` },
          ...(page.parent ? [{ name: section.title, item: `${SITE_URL}${page.parent}` }] : []),
          { name: page.parent ? page.nav : page.nav === "Overview" ? section.title : page.nav, item: url },
        ];
  const graph: unknown[] = [
    {
      "@type": "TechArticle",
      "@id": `${url}#article`,
      headline: page.title.replace(/ · Caramel docs$/, ""),
      description: page.description,
      url,
      inLanguage: "en",
      dateModified: DOCS_CHECKED_ON,
      articleSection: section.title,
      isPartOf: { "@id": `${SITE_URL}/#website` },
      about: { "@id": `${SITE_URL}/#software` },
      publisher: { "@type": "Organization", name: "Caramel", url: `${SITE_URL}/` },
      breadcrumb: { "@id": `${url}#breadcrumb` },
    },
    {
      "@type": "BreadcrumbList",
      "@id": `${url}#breadcrumb`,
      itemListElement: trail.map((t, i) => ({ "@type": "ListItem", position: i + 1, name: t.name, item: t.item })),
    },
  ];
  if (howTo) {
    graph.push({
      "@type": "HowTo",
      "@id": `${url}#howto`,
      name: howTo.name,
      description: page.description,
      tool: [{ "@type": "HowToTool", name: "Caramel" }],
      step: howTo.steps.map((s, i) => ({
        "@type": "HowToStep",
        position: i + 1,
        name: s.name,
        text: s.text,
        url: s.url ?? `${url}#step-${i + 1}`,
      })),
    });
  }
  if (faq?.length) {
    graph.push({
      "@type": "FAQPage",
      "@id": `${url}#faq`,
      mainEntity: faq.map((f) => ({ "@type": "Question", name: f.question, acceptedAnswer: { "@type": "Answer", text: f.answer } })),
    });
  }
  return { "@context": "https://schema.org", "@graph": graph };
}

/** Questions shown on the page, the same as the FAQPage data in <head>. */
export function Questions({ items }: { items: { question: string; answer: string }[] }) {
  return (
    <>
      <H2 id="questions">Questions</H2>
      <div className="mt-2">
        {items.map((f) => (
          <div key={f.question} className="border-b border-line py-4">
            <h3 className="text-base font-bold text-ink">{f.question}</h3>
            <p className="mt-1.5 text-[15px] leading-[1.65] text-text">{f.answer}</p>
          </div>
        ))}
      </div>
    </>
  );
}
