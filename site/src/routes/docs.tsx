import { Link, createFileRoute } from "@tanstack/react-router";
import { Callout, DocLink, DocsLayout, ExtLink, H1, H2, Lead, Step, Steps, docJsonLd } from "../components/docs/Docs";
import { docPage } from "../lib/docs";
import { seo } from "../lib/seo";
import { ISSUES_URL } from "../lib/site";

// caramel.video/docs: the home of the documentation (CAR-218), Kite frame
// « Docs — accueil ».

const PATH = "/docs";
const page = docPage(PATH);

export const Route = createFileRoute("/docs")({
  head: () => seo({ title: page.title, description: page.description, path: PATH, jsonLd: docJsonLd({ path: PATH }) }),
  component: DocsHome,
});

const ENTRIES: { id: string; title: string; text: string; links: { label: string; to: string; hash?: string }[] }[] = [
  {
    id: "install",
    title: "Install",
    text: "macOS and Synology today. Linux and Windows are coming.",
    links: [
      { label: "macOS", to: "/docs/install/macos" },
      { label: "Synology NAS", to: "/docs/install/synology" },
      { label: "From source", to: "/docs/install/source" },
    ],
  },
  {
    id: "set-up",
    title: "Set up",
    text: "Folders, file names, posters and accounts.",
    links: [
      { label: "Libraries and file names", to: "/docs/libraries" },
      { label: "Accounts for family and friends", to: "/docs/accounts" },
      { label: "Remote access", to: "/docs/remote-access" },
    ],
  },
  {
    id: "players",
    title: "Players",
    text: "Caramel speaks the Jellyfin API. Use the app you already have.",
    links: [
      { label: "Infuse", to: "/docs/players", hash: "infuse" },
      { label: "Jellyfin for Android TV and Wholphin", to: "/docs/players", hash: "which-apps-work" },
      { label: "Kodi", to: "/docs/players/kodi" },
    ],
  },
  {
    id: "reference",
    title: "Reference",
    text: "What Caramel plays as is, what it converts, and what it can't read yet.",
    links: [
      { label: "Formats and codecs", to: "/docs/formats" },
      { label: "Dolby Vision and HDR", to: "/docs/formats", hash: "hdr" },
      { label: "Dolby Atmos, TrueHD and DTS", to: "/docs/formats", hash: "sound" },
    ],
  },
];

const toc = [{ id: "start-here", label: "Start here" }, ...ENTRIES.map((e) => ({ id: e.id, label: e.title }))];

function DocsHome() {
  return (
    <DocsLayout path={PATH} toc={toc}>
      <H1>Caramel documentation</H1>
      <Lead>How to install Caramel, set it up for your household, and watch from the apps you already use.</Lead>

      <H2 id="start-here">Start here</H2>
      <Steps>
        <Step n={1} title="Install Caramel">
          On a Mac, one line in Terminal. On a Synology NAS, a package source in Package Center.{" "}
          <DocLink to="/docs/install">Install guide</DocLink>.
        </Step>
        <Step n={2} title="Create the admin account and pick your folders">
          The <DocLink to="/docs/first-launch">first launch</DocLink> has three steps: account, media folders, scan.
        </Step>
        <Step n={3} title="Watch">
          In the web app, or in Infuse or a <DocLink to="/docs/players">Jellyfin app</DocLink> on your TV, signed in with your Caramel
          account.
        </Step>
      </Steps>

      <div className="mt-14 grid gap-8 sm:grid-cols-2">
        {ENTRIES.map((e) => (
          <section key={e.id} aria-labelledby={e.id} className="flex flex-col gap-2 border-t-2 border-ink pt-[18px]">
            <h2 id={e.id} className="scroll-mt-6 text-lg font-extrabold text-ink">
              {e.title}
            </h2>
            <p className="text-[15px] leading-[1.6] text-body">{e.text}</p>
            <ul className="flex flex-col gap-2">
              {e.links.map((l) => (
                <li key={l.label}>
                  <Link to={l.to} hash={l.hash} className="text-[15px] font-semibold text-caramel-text hover:underline">
                    {l.label}
                  </Link>
                </li>
              ))}
            </ul>
          </section>
        ))}
      </div>

      <Callout title="Something missing or wrong?">
        <ExtLink href={ISSUES_URL}>Open an issue on GitHub</ExtLink>. These pages are written from Caramel's code and release notes; when a
        step changes, the page changes with it.
      </Callout>
    </DocsLayout>
  );
}
