import { createFileRoute } from "@tanstack/react-router";
import { B, Code } from "../components/docs/Docs";
import { CHAPTERS_FAQ, PlayerGuide, QUICK_CONNECT_FAQ, discoveryFaq, playerJsonLd, type PlayerStep } from "../components/docs/PlayerGuide";
import { docPage } from "../lib/docs";
import { seo } from "../lib/seo";

// Screen labels from damontecres/Wholphin, app/src/main/res/values/strings.xml
// (Add Server, Discovered Servers, Enter Server IP or URL, Use username/password,
// Username, Password, Login). Tested by Zouhair on an Android TV (10/12).

const PATH = "/docs/players/wholphin";
const page = docPage(PATH);

const STEPS: PlayerStep[] = [
  {
    title: "Add the server",
    text: "Open Wholphin and choose Add Server. At home, pick Caramel under Discovered Servers. Otherwise type its address in Enter Server IP or URL, for example http://192.168.1.20:8098.",
    body: (
      <>
        Open Wholphin and choose <B>Add Server</B>. At home, pick Caramel under <B>Discovered Servers</B>. Otherwise type its address in{" "}
        <B>Enter Server IP or URL</B>, for example <Code>http://192.168.1.20:8098</Code>.
      </>
    ),
  },
  {
    title: "Sign in with your password",
    text: "Choose Use username/password, enter your Caramel username and password, then Login.",
    body: (
      <>
        Choose <B>Use username/password</B>, enter your Caramel <B>Username</B> and <B>Password</B>, then <B>Login</B>. Quick Connect also
        works: approve its code in Caramel (account menu, Quick Connect).
      </>
    ),
  },
];

const FAQ = [
  { question: "Does Wholphin work with Caramel?", answer: "Yes. We test it on an Android TV." },
  discoveryFaq("Discovered Servers"),
  QUICK_CONNECT_FAQ,
  CHAPTERS_FAQ,
];

export const Route = createFileRoute("/docs_/players_/wholphin")({
  head: () =>
    seo({
      title: page.title,
      description: page.description,
      path: PATH,
      jsonLd: playerJsonLd(PATH, "Connect Wholphin to Caramel", STEPS, FAQ),
    }),
  component: WholphinPage,
});

function WholphinPage() {
  return (
    <PlayerGuide
      path={PATH}
      heading="Connect Wholphin to Caramel"
      status="Tested"
      devices={["Android TV"]}
      lead="Wholphin is a free, open-source Jellyfin app for Android TV. It works with Caramel: add the server by its address and sign in with your Caramel account."
      steps={STEPS}
      faq={FAQ}
    />
  );
}
