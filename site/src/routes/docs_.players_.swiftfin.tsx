import { createFileRoute } from "@tanstack/react-router";
import { B, Code } from "../components/docs/Docs";
import { CHAPTERS_FAQ, PlayerGuide, QUICK_CONNECT_FAQ, discoveryFaq, playerJsonLd, type PlayerStep } from "../components/docs/PlayerGuide";
import { docPage } from "../lib/docs";
import { seo } from "../lib/seo";

// Screen labels from jellyfin/Swiftfin, Translations/en.lproj/Localizable.strings
// (Connect to server, Local servers, URL, Connect, Sign in to %s, Username,
// Password, Sign in). Not tested on a device: status from the calls read in
// Swiftfin's code (tools/jellyfin-compat/client-calls.json).

const PATH = "/docs/players/swiftfin";
const page = docPage(PATH);

const STEPS: PlayerStep[] = [
  {
    title: "Connect to the server",
    text: "Tap Connect to server. At home, pick Caramel under Local servers. Otherwise type its address in URL, for example http://192.168.1.20:8098, then tap Connect.",
    body: (
      <>
        Tap <B>Connect to server</B>. At home, pick Caramel under <B>Local servers</B>. Otherwise type its address in <B>URL</B>, for
        example <Code>http://192.168.1.20:8098</Code>, then tap <B>Connect</B>.
      </>
    ),
  },
  {
    title: "Sign in",
    text: "Enter your Caramel username and password, then tap Sign in.",
    body: (
      <>
        On the sign-in screen, enter your Caramel <B>Username</B> and <B>Password</B>, then tap <B>Sign in</B>. Or tap{" "}
        <B>Quick Connect</B> and approve the code in Caramel (account menu, Quick Connect).
      </>
    ),
  },
];

const FAQ = [
  {
    question: "Does Swiftfin work with Caramel?",
    answer: "It should. Caramel answers the Jellyfin calls we read in Swiftfin's code, but we have not tested it on a device yet.",
  },
  discoveryFaq("Local servers"),
  QUICK_CONNECT_FAQ,
  CHAPTERS_FAQ,
];

export const Route = createFileRoute("/docs_/players_/swiftfin")({
  head: () =>
    seo({
      title: page.title,
      description: page.description,
      path: PATH,
      jsonLd: playerJsonLd(PATH, "Connect Swiftfin to Caramel", STEPS, FAQ),
    }),
  component: SwiftfinPage,
});

function SwiftfinPage() {
  return (
    <PlayerGuide
      path={PATH}
      heading="Connect Swiftfin to Caramel"
      status="Should work"
      devices={["iPhone", "iPad", "Apple TV"]}
      lead="Swiftfin is the official Jellyfin app for Apple devices. We have not tested it on a device yet: these steps follow Swiftfin's own screens, and Caramel answers the calls we read in Swiftfin's code."
      steps={STEPS}
      untested
      faq={FAQ}
    />
  );
}
