import { Link, createFileRoute } from "@tanstack/react-router";
import { AltHero, BenchCharts, BenchConditions, Sources, breadcrumbJsonLd, faqJsonLd } from "../components/Comparison";
import { FaqSection, FinalCall, Footprint, Players, SectionHead } from "../components/Sections";
import { COMPARED_ON, COMPETITORS, HUB } from "../lib/alternatives";
import { seo } from "../lib/seo";
import { SITE_URL } from "../lib/site";

// /alternative: the three comparisons and an overview (CAR-215).

const PATH = "/alternative";

const jsonLd = {
  "@context": "https://schema.org",
  "@graph": [
    {
      "@type": "CollectionPage",
      "@id": `${SITE_URL}${PATH}#webpage`,
      url: `${SITE_URL}${PATH}`,
      name: HUB.title,
      description: HUB.description,
      inLanguage: "en",
      dateModified: COMPARED_ON,
      isPartOf: { "@id": `${SITE_URL}/#website` },
      about: { "@id": `${SITE_URL}/#software` },
      breadcrumb: { "@id": `${SITE_URL}${PATH}#breadcrumb` },
      hasPart: COMPETITORS.map((c) => ({ "@type": "WebPage", url: `${SITE_URL}/alternative/${c.slug}`, name: c.title })),
    },
    breadcrumbJsonLd(PATH, [
      { name: "Home", path: "/" },
      { name: "Alternatives", path: PATH },
    ]),
    faqJsonLd(PATH, HUB.faq),
  ],
};

export const Route = createFileRoute("/alternative")({
  head: () => seo({ title: HUB.title, description: HUB.description, path: PATH, jsonLd }),
  component: AlternativesPage,
});

function AlternativesPage() {
  return (
      <main id="main">
        <AltHero pill="Compared honestly" h1={["An alternative to ", "Plex, Jellyfin and Emby."]}>
          Caramel is a free, open-source media server for films and shows, built in Rust. Here is how it compares, including what the
          others do better.
        </AltHero>
        <Reasons />
        <Cards />
        <Different />
        <Overview />
        <Footprint />
        <Measured />
        <Players />
        <NotYet />
        <FaqSection id="faq" title="Questions people ask." items={HUB.faq} />
        <FinalCall />
      </main>
  );
}

function Measured() {
  return (
    <section aria-labelledby="measured" className="flex flex-col items-center border-t border-line px-5 py-20 sm:px-10 sm:py-24 xl:px-[120px]">
      <SectionHead id="measured" eyebrow="Measured" title="Four servers on the same Mac.">
        Each server ran alone on the same iMac, with the same 3,000 titles and the same 4K film. Shorter bars are better, and where another
        server is ahead, the chart says so.
      </SectionHead>
      <BenchCharts servers={["caramel", "plex", "jellyfin", "emby"]} />
      <p className="mt-[22px] w-full max-w-[1100px] text-[13px] leading-[1.65] text-muted">
        <BenchConditions servers={["caramel", "plex", "jellyfin", "emby"]} /> Transcoding was not measured. The under 30 MB figure above
        is from a Synology DS223j. Each comparison page has the full table.
      </p>
    </section>
  );
}

function Reasons() {
  return (
    <section aria-labelledby="why" className="flex flex-col items-center border-t border-line px-5 py-20 sm:px-10 sm:py-24 xl:px-[120px]">
      <SectionHead id="why" eyebrow="Why people switch" title="What changed in the last two years.">
        Each server is good at something. These are the reasons people give when they look elsewhere, taken from the makers' own pages.
      </SectionHead>
      <div className="mt-12 grid w-full max-w-[1200px] gap-10 sm:mt-14 md:grid-cols-3">
        {HUB.reasons.map((r) => (
          <div key={r.name} className="flex flex-col gap-3 border-t-2 border-ink pt-6">
            <h3 className="text-[22px] font-extrabold tracking-[-0.4px]">{r.name}</h3>
            <p className="text-base leading-[1.65] text-body">{r.text}</p>
            <p className="text-[13px] leading-normal text-muted">
              Source:{" "}
              <a href={r.source.url} rel="noopener" className="underline decoration-dot underline-offset-2 hover:text-ink">
                {r.source.label}
              </a>
            </p>
          </div>
        ))}
      </div>
    </section>
  );
}

function Cards() {
  return (
    <section aria-labelledby="pick" className="flex flex-col items-center border-t border-line bg-soft px-5 py-20 sm:px-10 sm:py-24 xl:px-[120px]">
      <SectionHead id="pick" eyebrow="Pick your server" title="Coming from one of these?" />
      <ul className="mt-12 grid w-full max-w-[1200px] gap-4 sm:mt-14 md:grid-cols-3 md:gap-6">
        {COMPETITORS.map((c) => (
          <li key={c.slug}>
            <Link
              to="/alternative/$slug"
              params={{ slug: c.slug }}
              className="group flex h-full flex-col gap-3 rounded-[20px] border border-line-2 bg-white p-7 hover:border-dot sm:p-[34px]"
            >
              <span className="font-mono text-xs font-semibold tracking-[0.8px] text-muted uppercase">Caramel vs {c.name}</span>
              <span className="text-2xl leading-[1.2] font-extrabold tracking-[-0.5px]">{c.card.title}</span>
              <span className="flex-1 text-base leading-relaxed text-body">{c.card.text}</span>
              <span className="mt-2 flex items-center gap-2 text-[15px] font-bold text-caramel-text">
                Read the comparison
                <svg viewBox="0 0 24 24" aria-hidden="true" className="h-4 w-4 fill-none stroke-current stroke-2 transition-transform group-hover:translate-x-0.5 [stroke-linecap:round] [stroke-linejoin:round]">
                  <path d="M5 12h14M12 5l7 7-7 7" />
                </svg>
              </span>
            </Link>
          </li>
        ))}
      </ul>
    </section>
  );
}

function Different() {
  return (
    <section aria-labelledby="different" className="flex flex-col items-center border-t border-line px-5 py-20 sm:px-10 sm:py-24 xl:px-[120px]">
      <SectionHead id="different" eyebrow="What Caramel does differently" title="Less to run, more care for the picture.">
        Caramel only handles films and shows. That narrow focus is what lets it stay small.
      </SectionHead>
      <ul className="mt-12 grid w-full max-w-[1176px] grid-cols-1 gap-4 sm:mt-14 md:grid-cols-2 md:gap-6 lg:grid-cols-3">
        {HUB.different.map((d) => (
          <li key={d.title} className="flex flex-col gap-2.5 rounded-2xl border border-line-2 bg-white p-6 sm:p-[30px]">
            <h3 className="text-[19px] font-bold tracking-[-0.3px]">{d.title}</h3>
            <p className="text-base leading-relaxed text-body">{d.text}</p>
          </li>
        ))}
      </ul>
    </section>
  );
}

function Overview() {
  const { columns, rows } = HUB.overview;
  return (
    <section aria-labelledby="glance" className="flex flex-col items-center border-t border-line px-5 py-20 sm:px-10 sm:py-24 xl:px-[120px]">
      <SectionHead id="glance" eyebrow="At a glance" title="Four media servers, one table.">
        The short version. Each comparison page has the full list and its sources.
      </SectionHead>
      <div className="mt-12 w-full max-w-[1200px] overflow-x-auto rounded-[20px] border border-line-2 bg-white sm:mt-14">
        <table className="w-full min-w-[720px] border-collapse text-left text-[14px] leading-normal sm:text-[15px]">
          <caption className="sr-only">Caramel, Plex, Jellyfin and Emby compared</caption>
          <thead className="bg-soft">
            <tr className="border-b border-line-2">
              <td className="w-[150px] py-[18px] pl-5 sm:w-[250px] sm:pl-8" />
              {columns.map((col, i) => (
                <th key={col} scope="col" className={`py-[18px] pr-5 text-base font-extrabold ${i === 0 ? "text-caramel-text" : ""}`}>
                  {col}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {rows.map(([label, ...cells]) => (
              <tr key={label} className="border-t border-line">
                <th scope="row" className="py-[15px] pr-5 pl-5 align-top font-semibold sm:pl-8">
                  {label}
                </th>
                {cells.map((cell, i) => (
                  <td key={columns[i]} className={`py-[15px] pr-5 align-top ${i === 0 ? "font-semibold" : "text-body"}`}>
                    {cell}
                  </td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      <Sources items={HUB.sources} note="Prices in US dollars." />
    </section>
  );
}

function NotYet() {
  return (
    <section aria-labelledby="not-yet" className="flex flex-col items-center border-t border-line bg-soft px-5 py-20 sm:px-10 sm:py-24 xl:px-[120px]">
      <SectionHead id="not-yet" eyebrow="Before you switch" title="What Caramel doesn't do yet.">
        If one of these matters to you, keep your current server for now.
      </SectionHead>
      <dl className="mt-12 w-full max-w-[860px] border-b border-line-2">
        {HUB.notYet.map(([k, v]) => (
          <div key={k} className="flex flex-col gap-1 border-t border-line-2 py-[18px] sm:flex-row sm:gap-5 sm:py-[22px]">
            <dt className="text-[17px] font-bold sm:w-[240px] sm:shrink-0">{k}</dt>
            <dd className="text-base leading-relaxed text-body">{v}</dd>
          </div>
        ))}
      </dl>
    </section>
  );
}
