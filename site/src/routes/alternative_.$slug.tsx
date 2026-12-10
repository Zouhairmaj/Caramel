import { createFileRoute, notFound } from "@tanstack/react-router";
import { OsProvider } from "../components/Installer";
import { AltHero, AlsoCompared, CompareTable, Fit, Steps, breadcrumbJsonLd, faqJsonLd } from "../components/Comparison";
import { FaqSection, FinalCall, Players } from "../components/Sections";
import { COMPARED_ON, COMPETITORS, type Competitor } from "../lib/alternatives";
import { seo } from "../lib/seo";
import { SITE_URL } from "../lib/site";

// /alternative/plex, /alternative/jellyfin and /alternative/emby (CAR-215).

function pageJsonLd(c: Competitor) {
  const path = `/alternative/${c.slug}`;
  return {
    "@context": "https://schema.org",
    "@graph": [
      {
        "@type": "WebPage",
        "@id": `${SITE_URL}${path}#webpage`,
        url: `${SITE_URL}${path}`,
        name: c.title,
        description: c.description,
        inLanguage: "en",
        dateModified: COMPARED_ON,
        isPartOf: { "@id": `${SITE_URL}/#website` },
        about: { "@id": `${SITE_URL}/#software` },
        breadcrumb: { "@id": `${SITE_URL}${path}#breadcrumb` },
      },
      breadcrumbJsonLd(path, [
        { name: "Home", path: "/" },
        { name: "Alternatives", path: "/alternative" },
        { name: c.name, path },
      ]),
      faqJsonLd(path, c.faq),
    ],
  };
}

export const Route = createFileRoute("/alternative_/$slug")({
  loader: ({ params }) => {
    const c = COMPETITORS.find((x) => x.slug === params.slug);
    if (!c) throw notFound();
    return c.slug;
  },
  head: ({ loaderData }) => {
    const c = COMPETITORS.find((x) => x.slug === loaderData);
    if (!c) return {};
    return seo({ title: c.title, description: c.description, path: `/alternative/${c.slug}`, jsonLd: pageJsonLd(c) });
  },
  component: ComparisonPage,
});

function ComparisonPage() {
  const slug = Route.useLoaderData();
  const c = COMPETITORS.find((x) => x.slug === slug)!;
  return (
    <OsProvider>
      <main id="main">
        <AltHero crumb={c.name} pill={`Caramel vs ${c.name}`} h1={c.h1}>
          {c.intro} <strong className="font-bold text-ink">Under 30 MB of RAM at rest.</strong>
        </AltHero>
        <Fit c={c} />
        {c.showPlayers && <Players />}
        <CompareTable c={c} />
        <Steps
          eyebrow="Switching"
          title={c.switchTitle}
          lead={`Caramel only reads your files. ${c.name} keeps working while you decide.`}
          steps={c.steps}
        />
        <FaqSection id="faq" title={c.faqTitle} items={c.faq} />
        <AlsoCompared current={c.slug} />
        <FinalCall />
      </main>
    </OsProvider>
  );
}
