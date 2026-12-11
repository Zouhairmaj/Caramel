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

// Lucide « sparkles » and « layers » (ISC), as in Kite.
function SparklesIcon() {
  return (
    <svg aria-hidden="true" viewBox="0 0 24 24" className="mt-0.5 h-[22px] w-[22px] shrink-0 fill-none stroke-caramel" strokeWidth={2} strokeLinecap="round" strokeLinejoin="round">
      <path d="M11.017 2.814a1 1 0 0 1 1.966 0l1.051 5.558a2 2 0 0 0 1.594 1.594l5.558 1.051a1 1 0 0 1 0 1.966l-5.558 1.051a2 2 0 0 0-1.594 1.594l-1.051 5.558a1 1 0 0 1-1.966 0l-1.051-5.558a2 2 0 0 0-1.594-1.594l-5.558-1.051a1 1 0 0 1 0-1.966l5.558-1.051a2 2 0 0 0 1.594-1.594zM20 2v4m2-2h-4" />
      <circle cx="4" cy="20" r="2" />
    </svg>
  );
}

function LayersIcon() {
  return (
    <svg aria-hidden="true" viewBox="0 0 24 24" className="mt-0.5 h-[22px] w-[22px] shrink-0 fill-none stroke-caramel" strokeWidth={2} strokeLinecap="round" strokeLinejoin="round">
      <path d="M12.83 2.18a2 2 0 0 0-1.66 0L2.6 6.08a1 1 0 0 0 0 1.83l8.58 3.91a2 2 0 0 0 1.66 0l8.58-3.9a1 1 0 0 0 0-1.83z" />
      <path d="M2 12a1 1 0 0 0 .58.91l8.6 3.91a2 2 0 0 0 1.65 0l8.58-3.9A1 1 0 0 0 22 12" />
      <path d="M2 17a1 1 0 0 0 .58.91l8.6 3.91a2 2 0 0 0 1.65 0l8.58-3.9A1 1 0 0 0 22 17" />
    </svg>
  );
}

const INTRO = [
  { to: "/docs/about", title: "What is Caramel", text: "Why it exists, who it is for, what it does and doesn't do yet.", Icon: SparklesIcon },
  { to: "/docs/architecture", title: "How Caramel is built", text: "One Rust binary, its parts, and what happens when you press Play.", Icon: LayersIcon },
];

const ENTRIES: { id: string; title: string; text: string; links: { label: string; to: string; hash?: string }[] }[] = [
  {
    id: "install",
    title: "Install",
    text: "macOS and Synology. Linux and Docker in beta. Windows is coming.",
    links: [
      { label: "macOS", to: "/docs/install/macos" },
      { label: "Synology NAS", to: "/docs/install/synology" },
      { label: "Linux", to: "/docs/install/linux" },
      { label: "Docker", to: "/docs/install/docker" },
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

      <ul className="mt-7 grid gap-3 sm:grid-cols-2">
        {INTRO.map((c) => (
          <li key={c.to}>
            <Link
              to={c.to}
              className="flex h-full items-start gap-3.5 rounded-[16px] border border-line-2 bg-white px-5 py-[18px] transition-colors hover:border-dot"
            >
              <c.Icon />
              <span className="flex min-w-0 flex-col gap-1">
                <span className="text-base font-bold text-ink">{c.title}</span>
                <span className="text-sm leading-[1.55] text-body">{c.text}</span>
              </span>
            </Link>
          </li>
        ))}
      </ul>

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
