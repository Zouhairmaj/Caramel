import { createFileRoute } from "@tanstack/react-router";
import { B, Callout, Code, H2 } from "../components/docs/Docs";
import { CHAPTERS_FAQ, PlayerGuide, QUICK_CONNECT_FAQ, discoveryFaq, playerJsonLd, type PlayerStep } from "../components/docs/PlayerGuide";
import { docPage } from "../lib/docs";
import { seo } from "../lib/seo";

// Screen labels from jellyfin/jellyfin-androidtv, app/src/main/res/values/strings.xml
// (Discovered servers, Enter server address, Connect, Please sign in, Username,
// Password, Sign in, Use Quick Connect, Unable to connect to server, Invalid
// username and/or password). Tested by Zouhair on an Android TV.

const PATH = "/docs/players/android-tv";
const page = docPage(PATH);

const STEPS: PlayerStep[] = [
  {
    title: "Install Jellyfin",
    text: "On the TV, install Jellyfin from the Google Play Store and open it.",
    body: (
      <>
        On the TV, install <B>Jellyfin</B> from the Google Play Store and open it.
      </>
    ),
  },
  {
    title: "Pick Caramel or enter its address",
    text: "At home, Caramel is listed under Discovered servers: pick it. Otherwise choose Enter server address, type http://192.168.1.20:8098, then Connect.",
    body: (
      <>
        At home, Caramel is listed under <B>Discovered servers</B>: pick it. Otherwise choose <B>Enter server address</B>, type{" "}
        <Code>http://192.168.1.20:8098</Code>, then <B>Connect</B>.
      </>
    ),
  },
  {
    title: "Sign in",
    text: "On Please sign in, enter your Caramel username and password, then Sign in.",
    body: (
      <>
        On <B>Please sign in</B>, enter your Caramel <B>Username</B> and <B>Password</B>, then <B>Sign in</B>. Or choose{" "}
        <B>Use Quick Connect</B> and approve the code in Caramel on your phone (account menu, Quick Connect).
      </>
    ),
  },
];

const FAQ = [
  {
    question: "Does the Jellyfin Android TV app work with Caramel?",
    answer: "Yes. Caramel speaks the Jellyfin API. We test this app on an Android TV.",
  },
  discoveryFaq("Discovered servers"),
  QUICK_CONNECT_FAQ,
  CHAPTERS_FAQ,
];

export const Route = createFileRoute("/docs_/players_/android-tv")({
  head: () =>
    seo({
      title: page.title,
      description: page.description,
      path: PATH,
      jsonLd: playerJsonLd(PATH, "Connect Jellyfin for Android TV to Caramel", STEPS, FAQ),
    }),
  component: AndroidTvPage,
});

function AndroidTvPage() {
  return (
    <PlayerGuide
      path={PATH}
      heading="Connect Jellyfin for Android TV to Caramel"
      status="Tested"
      devices={["Android TV", "Google TV"]}
      lead="The official Jellyfin app for Android TV works with Caramel. Install it from Google Play on the TV, type Caramel's address and sign in with your Caramel account."
      steps={STEPS}
      extraToc={[{ id: "troubleshooting", label: "If it does not connect" }]}
      faq={FAQ}
    >
      <H2 id="troubleshooting">If it does not connect</H2>
      <Callout title="Unable to connect to server">
        Check the address and the port, and that the TV is on the same network as Caramel. Open the same address in a browser on your
        computer: you should see Caramel.
      </Callout>
      <Callout title="Invalid username and/or password">Use a Caramel account, the one you sign in with in the Caramel web app.</Callout>
    </PlayerGuide>
  );
}
