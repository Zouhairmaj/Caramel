import { createFileRoute } from "@tanstack/react-router";
import { B, Code } from "../components/docs/Docs";
import { CHAPTERS_FAQ, PlayerGuide, QUICK_CONNECT_FAQ, playerJsonLd, type PlayerStep } from "../components/docs/PlayerGuide";
import { docPage } from "../lib/docs";
import { seo } from "../lib/seo";

// Screen labels from streamyfin/streamyfin, translations/en.json (Enter the URL
// to your Jellyfin server, Connect, Search for local servers, Log in, Username,
// Password, Quick Connect, Log in with SSO, Authorize Quick Connect). Not tested on a device: status from
// the calls read in Streamyfin's code (tools/jellyfin-compat/client-calls.json).

const PATH = "/docs/players/streamyfin";
const page = docPage(PATH);

const STEPS: PlayerStep[] = [
  {
    title: "Enter the server URL",
    text: "On Enter the URL to your Jellyfin server, type Caramel's address, for example http://192.168.1.20:8098, then tap Connect.",
    body: (
      <>
        On <B>Enter the URL to your Jellyfin server</B>, type Caramel's address, for example <Code>http://192.168.1.20:8098</Code>, then
        tap <B>Connect</B>. At home, <B>Search for local servers</B> also finds Caramel.
      </>
    ),
  },
  {
    title: "Log in",
    text: "Enter your Caramel username and password, then tap Log in.",
    body: (
      <>
        Enter your Caramel <B>Username</B> and <B>Password</B>, then tap <B>Log in</B>. Or use <B>Quick Connect</B> and approve the code in Caramel (account menu, Quick Connect). SSO does not work with Caramel.
      </>
    ),
  },
];

const FAQ = [
  {
    question: "Does Streamyfin work with Caramel?",
    answer: "It should. Caramel answers the Jellyfin calls we read in Streamyfin's code, but we have not tested it on a device yet.",
  },
  QUICK_CONNECT_FAQ,
  CHAPTERS_FAQ,
];

export const Route = createFileRoute("/docs_/players_/streamyfin")({
  head: () =>
    seo({
      title: page.title,
      description: page.description,
      path: PATH,
      jsonLd: playerJsonLd(PATH, "Connect Streamyfin to Caramel", STEPS, FAQ),
    }),
  component: StreamyfinPage,
});

function StreamyfinPage() {
  return (
    <PlayerGuide
      path={PATH}
      heading="Connect Streamyfin to Caramel"
      status="Should work"
      devices={["iPhone", "iPad", "Android"]}
      lead="Streamyfin is a free Jellyfin app for iPhone, iPad and Android. We have not tested it on a device yet: these steps follow Streamyfin's own screens, and Caramel answers the calls we read in Streamyfin's code."
      steps={STEPS}
      untested
      faq={FAQ}
    />
  );
}
