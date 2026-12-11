import { Link } from "@tanstack/react-router";
import type { ReactNode } from "react";
import { InstallButton } from "./InstallButton";
import { SectionHead } from "./Sections";
import { COMPARED_LABEL, COMPARED_ON, COMPETITORS, type Competitor, type Source } from "../lib/alternatives";
import { SITE_URL } from "../lib/site";

// Building blocks of the /alternative pages (CAR-215), from the Kite mock-ups.

/** Verdict words shown in bold at the start of a table cell, as in Kite. */
const VERDICT = /^(Yes, free:|Yes[.,]|No\.|Not yet\.|Not built in yet\.|Not built in\.|Free\.|Under 30 MB)/;

export function Cell({ text }: { text: string }) {
  const m = VERDICT.exec(text);
  if (!m) return <>{text}</>;
  return (
    <>
      <strong className="font-bold">{m[1]}</strong>
      {text.slice(m[1].length)}
    </>
  );
}

export function AltHero({ crumb, pill, h1, children }: { crumb?: string; pill: string; h1: [string, string]; children: ReactNode }) {
  return (
    <section aria-labelledby="hero-title" className="flex flex-col items-center px-5 pb-20 sm:px-10 sm:pb-24">
      {crumb && (
        <nav aria-label="Breadcrumb" className="mt-9 text-sm text-muted">
          <ol className="flex items-center gap-2">
            <li>
              <Link to="/alternative" className="hover:text-ink">
                Alternatives
              </Link>
            </li>
            <li aria-hidden="true">/</li>
            <li aria-current="page" className="font-semibold text-ink">
              {crumb}
            </li>
          </ol>
        </nav>
      )}
      <p
        className={`${crumb ? "mt-[22px]" : "mt-9"} flex items-center gap-2 rounded-full border border-line-2 text-center bg-soft px-[14px] py-1.5 text-[12px] font-medium text-nav sm:text-[13px]`}
      >
        <span aria-hidden="true" className="h-[7px] w-[7px] rounded-full bg-caramel" />
        <span>
          {pill} · Updated <time dateTime={COMPARED_ON}>{COMPARED_LABEL}</time>
        </span>
      </p>
      <h1
        id="hero-title"
        className="mt-7 max-w-[1040px] text-center text-[40px] leading-[1.04] font-extrabold tracking-[-1.3px] text-balance sm:text-[60px] sm:tracking-[-2px] lg:text-[72px] lg:tracking-[-2.4px]"
      >
        {h1[0]}
        <span className="text-caramel">{h1[1]}</span>
      </h1>
      <p className="mt-7 max-w-[700px] text-center text-[17px] leading-relaxed text-body text-pretty sm:text-xl">{children}</p>
      <div className="mt-10">
        <InstallButton />
      </div>
    </section>
  );
}

function Bullet({ accent }: { accent?: boolean }) {
  return <span aria-hidden="true" className={`mt-[9px] h-[7px] w-[7px] shrink-0 rounded-full ${accent ? "bg-caramel" : "bg-dot"}`} />;
}

export function Fit({ c }: { c: Competitor }) {
  const cols = [
    { title: "Pick Caramel if", items: c.pickCaramel, accent: true },
    { title: `Stay with ${c.name} if`, items: c.stay, accent: false },
  ];
  return (
    <section aria-labelledby="fit" className="flex flex-col items-center border-t border-line bg-soft px-5 py-20 sm:px-10 sm:py-24 xl:px-[120px]">
      <SectionHead id="fit" eyebrow="In short" title="Which one fits you.">
        {c.fitLead}
      </SectionHead>
      <div className="mt-12 grid w-full max-w-[1100px] gap-4 sm:mt-14 md:grid-cols-2 md:gap-6">
        {cols.map((col) => (
          <div key={col.title} className="rounded-[20px] border border-line-2 bg-white px-6 pt-7 pb-4 sm:px-9 sm:pt-9 sm:pb-5">
            <h3 className="mb-3.5 text-[22px] font-extrabold tracking-[-0.4px]">{col.title}</h3>
            <ul>
              {col.items.map((item) => (
                <li key={item} className="flex gap-3.5 border-t border-line py-3.5 text-base leading-[1.55] text-body">
                  <Bullet accent={col.accent} />
                  {item}
                </li>
              ))}
            </ul>
          </div>
        ))}
      </div>
    </section>
  );
}

export function Sources({ items, note }: { items: Source[]; note?: string }) {
  return (
    <p className="mt-[22px] w-full max-w-[1100px] text-[13px] leading-[1.65] text-muted">
      Sources:{" "}
      {items.map((s, i) => (
        <span key={s.url}>
          <a href={s.url} rel="noopener" className="underline decoration-dot underline-offset-2 hover:text-ink">
            {s.label}
          </a>
          {i < items.length - 1 ? ", " : ". "}
        </span>
      ))}
      {note ? `${note} ` : ""}Checked on <time dateTime={COMPARED_ON}>10 December 2026</time>.
    </p>
  );
}

export function CompareTable({ c }: { c: Competitor }) {
  return (
    <section aria-labelledby="compare" className="flex flex-col items-center border-t border-line px-5 py-20 sm:px-10 sm:py-24 xl:px-[120px]">
      <SectionHead id="compare" eyebrow="Side by side" title={`Caramel vs ${c.name}, line by line.`}>
        {c.tableLead}
      </SectionHead>
      <div className="mt-12 w-full max-w-[1100px] overflow-hidden rounded-[20px] border border-line-2 bg-white sm:mt-14">
        <table className="w-full border-collapse text-left text-[15px] leading-normal">
          <caption className="sr-only">Caramel compared with {c.name}</caption>
          <thead className="bg-soft">
            <tr className="grid grid-cols-2 gap-x-4 border-b border-line-2 px-5 py-4 sm:table-row sm:px-0">
              <td className="hidden sm:table-cell sm:w-[280px] sm:py-[18px] sm:pl-8" />
              <th scope="col" className="text-base font-extrabold text-caramel-text sm:py-[18px] sm:pr-6">
                Caramel
              </th>
              <th scope="col" className="text-base font-extrabold sm:py-[18px] sm:pr-8">
                {c.name}
              </th>
            </tr>
          </thead>
          {c.groups.map((g) => (
            <tbody key={g.title}>
              <tr>
                <th colSpan={3} scope="colgroup" className="px-5 pt-[30px] pb-2.5 font-mono text-xs font-semibold tracking-[0.8px] text-muted uppercase sm:px-8">
                  {g.title}
                </th>
              </tr>
              {g.rows.map((r) => (
                <tr key={r.label} className="grid grid-cols-2 gap-x-4 gap-y-1.5 border-t border-line px-5 py-4 align-top sm:table-row sm:px-0">
                  <th scope="row" className="col-span-2 font-semibold sm:w-[280px] sm:py-[15px] sm:pr-6 sm:pl-8 sm:align-top">
                    {r.label}
                  </th>
                  <td className="sm:py-[15px] sm:pr-6 sm:align-top">
                    <Cell text={r.caramel} />
                  </td>
                  <td className="text-body sm:py-[15px] sm:pr-8 sm:align-top">
                    <Cell text={r.other} />
                  </td>
                </tr>
              ))}
            </tbody>
          ))}
        </table>
      </div>
      <Sources items={c.sources} note={c.sourcesNote} />
    </section>
  );
}

export function Steps({ title, eyebrow, lead, steps }: { title: string; eyebrow: string; lead: string; steps: { title: string; text: string; link?: { label: string; to: string } }[] }) {
  return (
    <section aria-labelledby="switch" className="flex flex-col items-center border-t border-line bg-soft px-5 py-20 sm:px-10 sm:py-24 xl:px-[120px]">
      <SectionHead id="switch" eyebrow={eyebrow} title={title}>
        {lead}
      </SectionHead>
      <ol className="mt-12 w-full max-w-[760px] border-b border-line-2">
        {steps.map((s, i) => (
          <li key={s.title} className="flex gap-[22px] border-t border-line-2 py-[26px]">
            <span aria-hidden="true" className="w-[30px] shrink-0 pt-0.5 font-mono text-[15px] font-semibold text-caramel-text">
              {String(i + 1).padStart(2, "0")}
            </span>
            <div className="flex flex-col gap-1.5">
              <h3 className="text-[19px] font-bold tracking-[-0.3px]">{s.title}</h3>
              <p className="text-base leading-[1.65] text-body">
                {s.text}
                {s.link && (
                  <>
                    {" "}
                    <Link to={s.link.to} className="font-semibold text-caramel-text underline underline-offset-2">
                      {s.link.label}
                    </Link>
                  </>
                )}
              </p>
            </div>
          </li>
        ))}
      </ol>
    </section>
  );
}

export function AlsoCompared({ current }: { current: Competitor["slug"] }) {
  return (
    <nav aria-label="Other comparisons" className="border-t border-line px-5 py-7">
      <ul className="flex flex-wrap items-center justify-center gap-x-7 gap-y-2 text-[15px] text-body">
        <li>Also compared:</li>
        {COMPETITORS.filter((c) => c.slug !== current).map((c) => (
          <li key={c.slug}>
            <Link to="/alternative/$slug" params={{ slug: c.slug }} className="font-semibold text-ink hover:text-caramel-text">
              Caramel vs {c.name}
            </Link>
          </li>
        ))}
        <li>
          <Link to="/alternative" className="font-semibold text-ink hover:text-caramel-text">
            All alternatives
          </Link>
        </li>
      </ul>
    </nav>
  );
}

export function faqJsonLd(path: string, items: { question: string; answer: string }[]) {
  return {
    "@type": "FAQPage",
    "@id": `${SITE_URL}${path}#faq`,
    mainEntity: items.map((f) => ({
      "@type": "Question",
      name: f.question,
      acceptedAnswer: { "@type": "Answer", text: f.answer },
    })),
  };
}

export function breadcrumbJsonLd(path: string, trail: { name: string; path: string }[]) {
  return {
    "@type": "BreadcrumbList",
    "@id": `${SITE_URL}${path}#breadcrumb`,
    itemListElement: trail.map((t, i) => ({
      "@type": "ListItem",
      position: i + 1,
      name: t.name,
      item: `${SITE_URL}${t.path}`,
    })),
  };
}
