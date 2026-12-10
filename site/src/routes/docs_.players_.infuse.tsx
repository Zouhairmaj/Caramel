import { createFileRoute } from "@tanstack/react-router";
import { B, Code, H2, P } from "../components/docs/Docs";
import { PlayerGuide, playerJsonLd, type PlayerStep } from "../components/docs/PlayerGuide";
import { docPage } from "../lib/docs";
import { seo } from "../lib/seo";

// Screen labels from Firecore's guide « Adding Jellyfin, Emby and Plex servers »
// (support.firecore.com, article 360006462093): Settings › Shares › Add Media
// Server on Apple TV, the gear › Add Files on iPhone and iPad, Library Mode in the
// Advanced tab. Tested by Zouhair on an Apple TV in Direct mode (user agent
// Infuse-Direct). Direct mode and Up Next: Firecore staff, forum topic 60165.
// Library Mode was never tried with Caramel.

const PATH = "/docs/players/infuse";
const page = docPage(PATH);

const STEPS: PlayerStep[] = [
  {
    title: "Open the share settings",
    text: "On Apple TV, open Settings › Shares. On iPhone or iPad, tap the gear at the lower right, then Add Files.",
    body: (
      <>
        On Apple TV, open <B>Settings › Shares</B>. On iPhone or iPad, tap the gear at the lower right, then <B>Add Files</B>.
      </>
    ),
  },
  {
    title: "Add a media server",
    text: "Choose Add Media Server, then Jellyfin.",
    body: (
      <>
        Choose <B>Add Media Server</B>, then <B>Jellyfin</B>.
      </>
    ),
  },
  {
    title: "Type Caramel's address",
    text: "Enter the address and the port of the machine that runs Caramel, for example 192.168.1.20 and 8098.",
    body: (
      <>
        Enter the address and the port, for example <Code>192.168.1.20</Code> and <Code>8098</Code>.
      </>
    ),
  },
  {
    title: "Sign in",
    text: "Enter your Caramel username and password, then save. Caramel appears in your shares.",
  },
];

const FAQ = [
  { question: "Does Infuse work with Caramel?", answer: "Yes. Add Caramel as a Jellyfin media server in Infuse. We test it on an Apple TV." },
  {
    question: "Why don't new films show in Up Next?",
    answer:
      "In Direct mode, Infuse does not add recently added titles to Up Next or the Apple TV top shelf. Library Mode does, but we have not tested it with Caramel yet.",
  },
  {
    question: "Can I sign in with Quick Connect?",
    answer:
      "Sign in with your Caramel username and password. Caramel now offers Quick Connect to Jellyfin apps, but we have not checked whether Infuse uses it.",
  },
];

export const Route = createFileRoute("/docs_/players_/infuse")({
  head: () =>
    seo({
      title: page.title,
      description: page.description,
      path: PATH,
      jsonLd: playerJsonLd(PATH, "Connect Infuse to Caramel", STEPS, FAQ),
    }),
  component: InfusePage,
});

function InfusePage() {
  return (
    <PlayerGuide
      path={PATH}
      heading="Connect Infuse to Caramel"
      status="Tested"
      devices={["Apple TV", "iPhone", "iPad", "Mac"]}
      lead="Infuse talks to Caramel the way it talks to a Jellyfin server. Add Caramel as a Jellyfin media server, sign in with your Caramel account, and your films and series appear in Infuse."
      steps={STEPS}
      extraToc={[{ id: "library-mode", label: "Direct mode and Library Mode" }]}
      faq={FAQ}
    >
      <H2 id="library-mode">Direct mode and Library Mode</H2>
      <P>
        Infuse opens a Jellyfin server in Direct mode: it browses Caramel's own library. This is the mode we tested. In Direct mode, Infuse
        does not put recently added titles in Up Next, so they are not on the Apple TV top shelf either.
      </P>
      <P>
        Library Mode is a switch in the <B>Advanced</B> tab when you add or edit the share. We have not tested Library Mode with Caramel
        yet.
      </P>
    </PlayerGuide>
  );
}
