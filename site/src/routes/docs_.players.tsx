import { Link, createFileRoute } from "@tanstack/react-router";
import { B, Code, DocLink, DocsLayout, Questions, ExtLink, H1, H2, Lead, P, Step, Steps, docJsonLd } from "../components/docs/Docs";
import { StatusPill, type PlayerStatus } from "../components/docs/PlayerGuide";
import { docPage } from "../lib/docs";
import { seo } from "../lib/seo";
import { ISSUES_URL } from "../lib/site";

// Statuses: manual tests (Infuse, Jellyfin for
// Android TV, Wholphin) and tools/jellyfin-compat/client-calls.json (calls read
// in the code of Swiftfin, Findroid, Streamyfin). LG app: loads /web from the
// server, which Caramel does not serve. Samsung app (jellyfin-tizen): carries
// its own copy of jellyfin-web (its README build steps), so it does not need
// /web; nobody has tried it with Caramel. TV cards use Caramel's own TV icon:
// LG and Samsung logos are their trademarks, not ours to use. Emby apps: Caramel speaks the Jellyfin API only.

const PATH = "/docs/players";
const page = docPage(PATH);

const APPS: { name: string; icon: string; text: string; status: PlayerStatus; to: string; muted?: boolean }[] = [
  { name: "Infuse", icon: "infuse", status: "Tested", to: "/docs/players/infuse", text: "Apple TV, iPhone, iPad and Mac. Add Caramel as a Jellyfin media server." },
  { name: "Jellyfin for Android TV", icon: "jellyfin", status: "Tested", to: "/docs/players/android-tv", text: "The official Jellyfin app on Android TV and Google TV." },
  { name: "Wholphin", icon: "wholphin", status: "Tested", to: "/docs/players/wholphin", text: "An open-source Jellyfin app for Android TV." },
  { name: "Web app", icon: "web-app", status: "Built in", to: "/docs/first-launch", text: "Caramel itself, in any browser. Nothing to install." },
  { name: "Swiftfin", icon: "swiftfin", status: "Should work", to: "/docs/players/swiftfin", text: "The official Jellyfin app for iPhone, iPad and Apple TV." },
  { name: "Findroid", icon: "findroid", status: "Should work", to: "/docs/players/findroid", text: "A Jellyfin app for Android phones and tablets." },
  { name: "Streamyfin", icon: "streamyfin", status: "Should work", to: "/docs/players/streamyfin", text: "A Jellyfin app for iPhone, iPad and Android." },
  { name: "Kodi", icon: "kodi", status: "Should work", to: "/docs/players/kodi", text: "Fire TV, Android TV and PC, with the JellyCon or Jellyfin for Kodi add-on." },
  { name: "Samsung TVs", icon: "tv", status: "Not tested", to: "/docs/players/samsung", text: "The Jellyfin app for Samsung Tizen TVs, not tried with Caramel yet." },
  { name: "LG TVs", icon: "tv", status: "Doesn't work", to: "/docs/players/lg", muted: true, text: "The Jellyfin app for LG webOS can't open Caramel yet. What to use instead." },
];

const faq = [
  {
    question: "Does Caramel work with Infuse?",
    answer: "Yes, tested on Apple TV. In Infuse, add a share, pick Jellyfin and type Caramel's address, then sign in with your Caramel account.",
  },
  {
    question: "Can I use the Jellyfin apps with Caramel?",
    answer:
      "Yes. Caramel shows up as a Jellyfin server. Jellyfin for Android TV and Wholphin are tested; Swiftfin, Findroid and Streamyfin should work.",
  },
  {
    question: "Do Emby apps work with Caramel?",
    answer: "No. Caramel speaks the Jellyfin API only.",
  },
];

export const Route = createFileRoute("/docs_/players")({
  head: () =>
    seo({
      title: page.title,
      description: page.description,
      path: PATH,
      jsonLd: docJsonLd({
        path: PATH,
        faq,
        howTo: {
          name: "Connect Infuse or a Jellyfin app to Caramel",
          steps: [
            { name: "Find Caramel's address", text: "http://<NAS address>:8098 on Synology, http://<Mac address>:8096 on a Mac." },
            { name: "Add it as a Jellyfin server", text: "In Infuse, add a share and pick Jellyfin. In Jellyfin apps, add a server: at home Caramel shows up in the app's list of servers found on the network, otherwise type the address." },
            { name: "Sign in", text: "With your Caramel username and password." },
          ],
        },
      }),
    }),
  component: PlayersPage,
});

const toc = [
  { id: "which-apps-work", label: "Which apps work" },
  { id: "connect-an-app", label: "Connect an app" },
  { id: "infuse", label: "Infuse" },
  { id: "samsung-tvs", label: "Samsung TVs" },
  { id: "lg-tvs", label: "LG TVs" },
  { id: "questions", label: "Questions" },
];

function PlayersPage() {
  return (
    <DocsLayout path={PATH} toc={toc}>
      <H1>Players</H1>
      <Lead>Use the app you already like. Caramel shows up in it as a Jellyfin server.</Lead>

      <H2 id="which-apps-work">Which apps work</H2>
      <ul className="mt-5 grid gap-3 sm:grid-cols-2">
        {APPS.map((a) => (
          <li key={a.name}>
            <Link
              to={a.to}
              className="flex h-full items-start gap-4 rounded-[16px] border border-line-2 bg-white p-4 transition-colors hover:border-dot sm:p-5"
            >
              <picture className="shrink-0">
                <source type="image/avif" srcSet={`/img/apps/${a.icon}.avif`} />
                <img
                  src={`/img/apps/${a.icon}.webp`}
                  width={48}
                  height={48}
                  alt=""
                  loading="lazy"
                  decoding="async"
                  className={`h-12 w-12 rounded-[12px] shadow-[0_4px_10px_rgba(20,17,16,0.10)] ${a.muted ? "opacity-70 grayscale" : ""}`}
                />
              </picture>
              <span className="flex min-w-0 flex-col gap-1">
                <span className="flex flex-wrap items-center gap-x-2 gap-y-1">
                  <span className="text-base font-bold text-ink">{a.name}</span>
                  <StatusPill status={a.status} tiny />
                </span>
                <span className="text-sm leading-[1.55] text-body">{a.text}</span>
              </span>
            </Link>
          </li>
        ))}
      </ul>
      <P>
        <B>Should work</B>: Caramel answers every call the app makes, read in the app's own code, but nobody has watched a film with it yet.{" "}
        <ExtLink href={ISSUES_URL}>Tell us on GitHub</ExtLink> if it works for you. Which formats each app gets is in{" "}
        <DocLink to="/docs/formats">Formats and codecs</DocLink>. Emby apps don't work: Caramel speaks the Jellyfin API only.
      </P>

      <H2 id="connect-an-app">Connect an app</H2>
      <Steps>
        <Step n={1} title="Find Caramel's address">
          At home: <Code>http://&lt;NAS address&gt;:8098</Code> on Synology, <Code>http://&lt;Mac address&gt;:8096</Code> on a Mac. The Mac
          menu shows its local address. Away from home, see <DocLink to="/docs/remote-access">Remote access</DocLink>.
        </Step>
        <Step n={2} title="Add it as a Jellyfin server">
          In the app, add a Jellyfin server. At home, most Jellyfin apps list Caramel among the servers they find on the network: pick
          it. Otherwise type Caramel's address. Infuse adds a share by address. Each app has its own page above, with its exact screens.
        </Step>
        <Step n={3} title="Sign in">
          With your Caramel username and password. Each person uses their own <DocLink to="/docs/accounts">profile</DocLink>.
        </Step>
      </Steps>

      <H2 id="infuse">Infuse</H2>
      <P>
        In Direct mode, Infuse doesn't fill Up Next and the Apple TV Top Shelf with recently added titles. Details in{" "}
        <DocLink to="/docs/players/infuse" hash="library-mode">
          Connect Infuse to Caramel
        </DocLink>
        .
      </P>

      <H2 id="samsung-tvs">Samsung TVs</H2>
      <P>
        The Jellyfin app for Samsung TVs carries its own screens, so it doesn't need the Jellyfin web interface that stops the LG app.
        Nobody has tried it with Caramel yet: see <DocLink to="/docs/players/samsung">Caramel on Samsung TVs</DocLink>.
      </P>

      <H2 id="lg-tvs">LG TVs</H2>
      <P>
        The Jellyfin app from the LG Content Store loads the Jellyfin web interface from the server, which Caramel doesn't serve, so it can't
        connect. Use the web app or a streaming box for now: see <DocLink to="/docs/players/lg">Caramel on LG TVs</DocLink>.
      </P>

      <H2 id="kodi">Kodi</H2>
      <P>
        Kodi needs a Jellyfin add-on. Setup and limits are in <DocLink to="/docs/players/kodi">Kodi with Caramel</DocLink>.
      </P>
      <Questions items={faq} />
    </DocsLayout>
  );
}
