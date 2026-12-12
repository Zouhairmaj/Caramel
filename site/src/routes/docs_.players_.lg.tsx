import { createFileRoute } from "@tanstack/react-router";
import { DocLink, DocsLayout, H1, H2, Lead, P, Questions, Step, Steps, docJsonLd } from "../components/docs/Docs";
import { StatusPill } from "../components/docs/PlayerGuide";
import { docPage } from "../lib/docs";
import { seo } from "../lib/seo";

// jellyfin-webos (LG Content Store) reads /System/Info/Public, then
// /web/manifest.json, and loads the server's web interface. Caramel answers
// /web/manifest.json with its own index.html, so the app fails (checked 6/12).

const PATH = "/docs/players/lg";
const page = docPage(PATH);

const FAQ = [
  {
    question: "Does the Jellyfin app for LG TVs work with Caramel?",
    answer: "Not yet. It loads the Jellyfin web interface from the server, which Caramel does not serve.",
  },
];

export const Route = createFileRoute("/docs_/players_/lg")({
  head: () => seo({ title: page.title, description: page.description, path: PATH, jsonLd: docJsonLd({ path: PATH, faq: FAQ }) }),
  component: LgPage,
});

const toc = [
  { id: "why", label: "Why it does not work" },
  { id: "instead", label: "What to use instead" },
  { id: "questions", label: "Questions" },
];

function LgPage() {
  return (
    <DocsLayout path={PATH} toc={toc}>
      <H1>Caramel on LG TVs</H1>
      <ul className="mt-4 flex flex-wrap gap-2" aria-label="Status and devices">
        <li>
          <StatusPill status="Doesn't work" />
        </li>
        <li className="rounded-full bg-pill px-[11px] py-[5px] text-[13px] whitespace-nowrap text-body">LG webOS</li>
      </ul>
      <Lead>The Jellyfin app for LG TVs does not work with Caramel yet. Here is why, and what to use instead.</Lead>

      <H2 id="why">Why it does not work</H2>
      <P>
        The Jellyfin app in the LG Content Store does not carry its own screens. It opens the server and loads the Jellyfin web interface
        from it. Caramel serves its own web app, not Jellyfin's, so the LG app cannot open it and the connection fails.
      </P>

      <H2 id="instead">What to use instead</H2>
      <P>Plug a small player into the TV and use an app we tested:</P>
      <Steps>
        <Step n={1} title="Apple TV">
          With <DocLink to="/docs/players/infuse">Infuse</DocLink>.
        </Step>
        <Step n={2} title="An Android TV or Google TV box">
          With <DocLink to="/docs/players/android-tv">Jellyfin for Android TV</DocLink> or{" "}
          <DocLink to="/docs/players/wholphin">Wholphin</DocLink>.
        </Step>
      </Steps>

      <Questions items={FAQ} />
    </DocsLayout>
  );
}
