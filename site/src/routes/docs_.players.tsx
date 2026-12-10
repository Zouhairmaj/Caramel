import { createFileRoute } from "@tanstack/react-router";
import { B, Code, DocLink, DocsLayout, Questions, ExtLink, H1, H2, Lead, P, Step, Steps, docJsonLd } from "../components/docs/Docs";
import { StatusPill, type PlayerStatus } from "../components/docs/PlayerGuide";
import { docPage } from "../lib/docs";
import { seo } from "../lib/seo";
import { ISSUES_URL } from "../lib/site";

// Statuses: memory of the project (tested by Zouhair: Infuse, Jellyfin for
// Android TV, Wholphin) and tools/jellyfin-compat/client-calls.json (calls read
// in the code of Swiftfin, Findroid, Streamyfin). LG app: loads /web from the
// server, which Caramel does not serve. Emby apps: Caramel speaks the Jellyfin API only.

const PATH = "/docs/players";
const page = docPage(PATH);

const APPS: { name: string; platforms: string; status: PlayerStatus; to?: string }[] = [
  { name: "Infuse", platforms: "Apple TV, iPhone, iPad, Mac", status: "Tested", to: "/docs/players/infuse" },
  { name: "Jellyfin for Android TV", platforms: "Android TV, Google TV", status: "Tested", to: "/docs/players/android-tv" },
  { name: "Wholphin", platforms: "Android TV", status: "Tested", to: "/docs/players/wholphin" },
  { name: "Web app", platforms: "Any browser", status: "Built in" },
  { name: "Swiftfin", platforms: "iPhone, iPad, Apple TV", status: "Should work", to: "/docs/players/swiftfin" },
  { name: "Findroid", platforms: "Android", status: "Should work", to: "/docs/players/findroid" },
  { name: "Streamyfin", platforms: "iPhone, Android", status: "Should work", to: "/docs/players/streamyfin" },
  { name: "Kodi", platforms: "Fire TV, Android TV, PC", status: "Should work", to: "/docs/players/kodi" },
  { name: "Jellyfin for LG TVs", platforms: "LG webOS", status: "Doesn't work", to: "/docs/players/lg" },
  { name: "Emby apps", platforms: "All", status: "Doesn't work" },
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
            { name: "Add it as a Jellyfin server", text: "In Infuse, add a share and pick Jellyfin. In Jellyfin apps, add a server and type the address." },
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
  { id: "lg-tvs", label: "LG TVs" },
  { id: "questions", label: "Questions" },
];

function PlayersPage() {
  return (
    <DocsLayout path={PATH} toc={toc}>
      <H1>Players</H1>
      <Lead>Use the app you already like. Caramel shows up in it as a Jellyfin server.</Lead>

      <H2 id="which-apps-work">Which apps work</H2>
      <table className="mt-3 block w-full">
        <caption className="sr-only">Apps and their status with Caramel</caption>
        <thead className="sr-only">
          <tr>
            <th scope="col">App</th>
            <th scope="col">Devices</th>
            <th scope="col">Status</th>
          </tr>
        </thead>
        <tbody className="block">
          {APPS.map((a) => (
            <tr
              key={a.name}
              className="grid grid-cols-[1fr_auto] items-center gap-x-4 gap-y-0.5 border-b border-line py-3.5 sm:grid-cols-[220px_1fr_110px] sm:gap-x-5"
            >
              <th scope="row" className="text-left text-[15px] font-bold text-ink">
                {a.to ? <DocLink to={a.to}>{a.name}</DocLink> : a.name}
              </th>
              <td className="order-3 col-span-2 text-[15px] leading-[1.6] text-body sm:order-none sm:col-span-1">{a.platforms}</td>
              <td className="flex justify-end">
                <StatusPill status={a.status} small />
              </td>
            </tr>
          ))}
        </tbody>
      </table>
      <P>
        <B>Should work</B>: Caramel answers every call the app makes, read in the app's own code, but nobody has watched a film with it yet.{" "}
        <ExtLink href={ISSUES_URL}>Tell us on GitHub</ExtLink> if it works for you. Which formats each app gets is in{" "}
        <DocLink to="/docs/formats">Formats and codecs</DocLink>.
      </P>

      <H2 id="connect-an-app">Connect an app</H2>
      <Steps>
        <Step n={1} title="Find Caramel's address">
          At home: <Code>http://&lt;NAS address&gt;:8098</Code> on Synology, <Code>http://&lt;Mac address&gt;:8096</Code> on a Mac. The Mac
          menu shows its local address. Away from home, see <DocLink to="/docs/remote-access">Remote access</DocLink>.
        </Step>
        <Step n={2} title="Add it as a Jellyfin server">
          In the app, add a Jellyfin server and type Caramel's address. Apps don't find Caramel on the network by themselves yet. Each app
          has its own page above, with its exact screens.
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
