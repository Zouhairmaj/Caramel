import { createFileRoute } from "@tanstack/react-router";
import { DocLink, DocsLayout, ExtLink, H1, H2, Lead, P, Questions, Step, Steps, docJsonLd } from "../components/docs/Docs";
import { StatusPill } from "../components/docs/PlayerGuide";
import { docPage } from "../lib/docs";
import { seo } from "../lib/seo";
import { ISSUES_URL } from "../lib/site";

// jellyfin-tizen packs its own build of jellyfin-web into the .wgt (README,
// "Build Jellyfin Web" then "Prepare Interface", checked 12/12/2026), so unlike
// jellyfin-webos it does not load /web from the server. It then makes the same
// API calls as jellyfin-web. In Samsung's store since early 2026, on some
// models only (Jellyfin developer, quoted by linuxiac.com, 1/2/2026).
// Nobody has tried it with Caramel: status stays "Not tested" until someone does.

const PATH = "/docs/players/samsung";
const page = docPage(PATH);

const FAQ = [
  {
    question: "Does the Jellyfin app for Samsung TVs work with Caramel?",
    answer:
      "We don't know yet: nobody has tried it. Unlike the LG app, it carries its own screens, so the reason the LG app fails does not apply to it.",
  },
];

export const Route = createFileRoute("/docs_/players_/samsung")({
  head: () => seo({ title: page.title, description: page.description, path: PATH, jsonLd: docJsonLd({ path: PATH, faq: FAQ }) }),
  component: SamsungPage,
});

const toc = [
  { id: "what-we-know", label: "What we know" },
  { id: "today", label: "What to use today" },
  { id: "questions", label: "Questions" },
];

function SamsungPage() {
  return (
    <DocsLayout path={PATH} toc={toc}>
      <H1>Caramel on Samsung TVs</H1>
      <ul className="mt-4 flex flex-wrap gap-2" aria-label="Status and devices">
        <li>
          <StatusPill status="Not tested" />
        </li>
        <li className="rounded-full bg-pill px-[11px] py-[5px] text-[13px] whitespace-nowrap text-body">Samsung Tizen</li>
      </ul>
      <Lead>Nobody has tried the Jellyfin app for Samsung TVs with Caramel yet. Here is what we know.</Lead>

      <H2 id="what-we-know">What we know</H2>
      <P>
        The Jellyfin app is in Samsung's app store, on some recent models only. It carries its own copy of the Jellyfin screens, so it
        doesn't need the Jellyfin web interface from the server, which is what stops <DocLink to="/docs/players/lg">the LG app</DocLink>.
        Whether Caramel answers everything it asks for, nobody has checked on a TV yet.
      </P>
      <P>
        Tried it? <ExtLink href={ISSUES_URL}>Tell us on GitHub</ExtLink> whether it connects and plays, with your TV model.
      </P>

      <H2 id="today">What to use today</H2>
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
