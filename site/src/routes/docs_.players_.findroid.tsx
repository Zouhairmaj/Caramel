import { createFileRoute } from "@tanstack/react-router";
import { B, Code } from "../components/docs/Docs";
import { CHAPTERS_FAQ, PlayerGuide, QUICK_CONNECT_FAQ, playerJsonLd, type PlayerStep } from "../components/docs/PlayerGuide";
import { docPage } from "../lib/docs";
import { seo } from "../lib/seo";

// Screen labels from jarnedemeulemeester/findroid, setup/src/main/res/values/strings.xml
// (Welcome to Findroid, Continue, Server address, Connect, Username, Password,
// Login). Not tested on a device: status from the calls read in Findroid's code
// (tools/jellyfin-compat/client-calls.json).

const PATH = "/docs/players/findroid";
const page = docPage(PATH);

const STEPS: PlayerStep[] = [
  {
    title: "Start",
    text: "On Welcome to Findroid, tap Continue.",
    body: (
      <>
        On <B>Welcome to Findroid</B>, tap <B>Continue</B>.
      </>
    ),
  },
  {
    title: "Add the server",
    text: "Type Caramel's address in Server address, for example http://192.168.1.20:8098, then tap Connect.",
    body: (
      <>
        Type Caramel's address in <B>Server address</B>, for example <Code>http://192.168.1.20:8098</Code>, then tap <B>Connect</B>.
      </>
    ),
  },
  {
    title: "Log in",
    text: "Enter your Caramel username and password, then tap Login.",
    body: (
      <>
        Enter your Caramel <B>Username</B> and <B>Password</B>, then tap <B>Login</B>. Or tap <B>Quick Connect</B> and approve the code in Caramel (account menu, Quick Connect).
      </>
    ),
  },
];

const FAQ = [
  {
    question: "Does Findroid work with Caramel?",
    answer: "It should. Caramel answers the Jellyfin calls we read in Findroid's code, but we have not tested it on a device yet.",
  },
  QUICK_CONNECT_FAQ,
  CHAPTERS_FAQ,
];

export const Route = createFileRoute("/docs_/players_/findroid")({
  head: () =>
    seo({
      title: page.title,
      description: page.description,
      path: PATH,
      jsonLd: playerJsonLd(PATH, "Connect Findroid to Caramel", STEPS, FAQ),
    }),
  component: FindroidPage,
});

function FindroidPage() {
  return (
    <PlayerGuide
      path={PATH}
      heading="Connect Findroid to Caramel"
      status="Should work"
      devices={["Android phone", "Android tablet"]}
      lead="Findroid is a free Jellyfin app for Android phones and tablets. We have not tested it on a device yet: these steps follow Findroid's own screens, and Caramel answers the calls we read in Findroid's code."
      steps={STEPS}
      untested
      faq={FAQ}
    />
  );
}
