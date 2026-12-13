import { Link } from "@tanstack/react-router";
import type { ReactNode } from "react";
import { InstallButton } from "./InstallButton";
import { SectionHead } from "./Sections";
import { BENCH, COMPARED_LABEL, COMPARED_ON, COMPETITORS, SERVER_NAMES, type Competitor, type Metric, type Server, type Source } from "../lib/alternatives";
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
          <MeasuredRows c={c} />
        </table>
      </div>
      <Sources items={c.sources} note={c.sourcesNote} />
      <p className="mt-3 w-full max-w-[1100px] text-[13px] leading-[1.65] text-muted">
        <BenchConditions servers={["caramel", c.slug]} /> The better result is in bold. Transcoding, a NAS as the server and real TV apps were not measured.
      </p>
    </section>
  );
}

/** "Measured on the same iMac" rows at the end of a comparison table, faster value in bold. */
function MeasuredRows({ c }: { c: Competitor }) {
  return (
    <tbody>
      <tr>
        <th colSpan={3} scope="colgroup" className="px-5 pt-[30px] pb-2.5 font-mono text-xs font-semibold tracking-[0.8px] text-muted uppercase sm:px-8">
          Measured on the same iMac
        </th>
      </tr>
      {BENCH.metrics.map((m) => {
        const mine = m.values.caramel;
        const theirs = m.values[c.slug];
        const best = Math.min(mine, theirs);
        const unit = m.suffix ?? "";
        const again = (s: Server) => {
          const v = m.rerun?.[s];
          return m.rerun?.caramel !== undefined && m.rerun[c.slug] !== undefined && v !== undefined ? `. ${m.format(v)} when run again.` : "";
        };
        return (
          <tr key={m.title} className="grid grid-cols-2 gap-x-4 gap-y-1.5 border-t border-line px-5 py-4 align-top sm:table-row sm:px-0">
            <th scope="row" className="col-span-2 font-semibold sm:w-[280px] sm:py-[15px] sm:pr-6 sm:pl-8 sm:align-top">
              {m.rowLabel ?? m.title}
            </th>
            <td className={`sm:py-[15px] sm:pr-6 sm:align-top ${mine === best ? "font-bold" : ""}`}>
              {m.format(mine)}
              {unit}
              {again("caramel")}
            </td>
            <td className={`text-body sm:py-[15px] sm:pr-8 sm:align-top ${theirs === best ? "font-bold text-ink" : ""}`}>
              {m.format(theirs)}
              {unit}
              {again(c.slug)}
            </td>
          </tr>
        );
      })}
    </tbody>
  );
}

function listNames(names: string[]) {
  return names.length < 3 ? names.join(" and ") : `${names.slice(0, -1).join(", ")} and ${names[names.length - 1]}`;
}

/** Where and how the numbers were measured, in one sentence or two. */
export function BenchConditions({ servers }: { servers: Server[] }) {
  return (
    <>
      Measured on <time dateTime={BENCH.measuredOn}>{BENCH.measuredLabel}</time> on {BENCH.machine}: {listNames(servers.map((s) => BENCH.versions[s]))}. {BENCH.method}
    </>
  );
}

/** "Run again with the file cached, Caramel and Plex both took 42 ms." when a second run exists. */
function rerunNote(m: Metric, servers: Server[]) {
  const shown = servers.filter((s) => m.rerun?.[s] !== undefined);
  if (shown.length < 2 || !shown.includes("caramel")) return "";
  const values = shown.map((s) => m.rerun?.[s] ?? 0);
  const names = listNames(shown.map((s) => SERVER_NAMES[s]));
  return values.every((v) => v === values[0])
    ? ` Run again with the file cached, ${names} both took ${m.format(values[0])}.`
    : ` Run again with the file cached: ${shown.map((s, i) => `${SERVER_NAMES[s]} ${m.format(values[i])}`).join(", ")}.`;
}

function BenchCard({ m, servers }: { m: Metric; servers: Server[] }) {
  const max = Math.max(...servers.map((s) => m.values[s]));
  const best = Math.min(...servers.map((s) => m.values[s]));
  const ahead = servers.filter((s) => s !== "caramel" && m.values[s] < m.values.caramel);
  return (
    <figure className="rounded-[20px] border border-line-2 bg-white px-5 py-[22px] sm:px-7 sm:py-7">
      <figcaption className="flex flex-col gap-1 sm:flex-row sm:items-baseline sm:justify-between sm:gap-4">
        <span className="text-[17px] font-bold tracking-[-0.2px] text-ink">{m.title}</span>
        <span className="font-mono text-[11px] tracking-[0.6px] text-muted uppercase">Lower is better · {m.unit}</span>
      </figcaption>
      <dl className="mt-4 flex flex-col gap-2.5">
        {servers.map((s) => {
          const v = m.values[s];
          return (
            <div key={s} className="grid grid-cols-[64px_1fr] items-center gap-3 text-[14px]">
              <dt className="text-body">{SERVER_NAMES[s]}</dt>
              <dd className="flex min-w-0 items-center gap-2.5">
                <span
                  aria-hidden="true"
                  className={`h-3 shrink-0 rounded-[3px] ${s === "caramel" ? "bg-caramel" : "bg-[#b3a79e]"}`}
                  style={{ width: `max(4px, ${((v / max) * 62).toFixed(2)}%)` }}
                />
                <span className={`whitespace-nowrap tabular-nums ${v === best ? "font-bold text-ink" : "text-body"}`}>{m.format(v)}</span>
              </dd>
            </div>
          );
        })}
      </dl>
      {ahead.length > 0 && (
        <p className="mt-3.5 text-[13px] leading-normal text-muted">
          {listNames(ahead.map((s) => SERVER_NAMES[s]))} {ahead.length > 1 ? "are" : "is"} ahead here.
          {rerunNote(m, servers)}
        </p>
      )}
    </figure>
  );
}

/** Bar charts of the side-by-side measurements, from the Kite mock-ups (CAR-263). */
export function BenchCharts({ servers, compact }: { servers: Server[]; compact?: boolean }) {
  return (
    <div className={`${compact ? "mt-9" : "mt-12 sm:mt-14"} grid w-full max-w-[1100px] gap-3.5 md:grid-cols-2 md:gap-6`}>
      {BENCH.metrics.map((m) => (
        <BenchCard key={m.title} m={m} servers={servers} />
      ))}
    </div>
  );
}

/** A "Measured" section: title, lead, the charts and how they were measured. */
export function BenchSection({ title, lead, servers, footer }: { title: string; lead: string; servers: Server[]; footer: string }) {
  return (
    <section aria-labelledby="measured" className="flex flex-col items-center border-t border-line px-5 py-20 sm:px-10 sm:py-24 xl:px-[120px]">
      <SectionHead id="measured" eyebrow="Measured" title={title}>
        Each server ran alone on the same iMac, with the same 3,000 titles and the same 4K film. Shorter bars are better. {lead}
      </SectionHead>
      <BenchCharts servers={servers} />
      <p className="mt-[22px] w-full max-w-[1100px] text-[13px] leading-[1.65] text-muted">
        <BenchConditions servers={servers} /> {footer}
      </p>
    </section>
  );
}

/** The measured section of /alternative/{plex,jellyfin,emby}. */
export function CompetitorBench({ c }: { c: Competitor }) {
  return (
    <BenchSection
      title={`Caramel and ${c.name} on the same Mac.`}
      lead={c.benchLead}
      servers={["caramel", c.slug]}
      footer="The under 30 MB figure above is from a Synology DS223j, a smaller machine. Every number is also in the table below."
    />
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
