import type { ReactNode } from "react";
import { B, DocLink, DocsLayout, ExtLink, H1, H2, Lead, P, Questions, Step, Steps, Callout, docJsonLd } from "./Docs";
import { ISSUES_URL, SITE_URL } from "../../lib/site";

// One page per player app, all built the same way: status, devices, what you
// need, the steps with the app's own screen labels, then questions.
//
// Facts shared by every page, checked in Caramel's code:
// - Caramel answers Jellyfin's network search ("who is JellyfinServer?" on UDP
//   7359, crates/caramel-server/src/discovery.rs, CAR-223), the one used by the
//   Jellyfin SDKs (Kotlin, Swift) and Streamyfin. Only on the same home network:
//   not through a VPN, another subnet or a Docker bridge.
// - Quick Connect works (jellyfin/quick_connect.rs, CAR-128): 6-digit code,
//   valid 10 minutes, approved from another Jellyfin app already signed in
//   (Swiftfin LocalUserSettingsView › Quick Connect, Streamyfin settings
//   « Authorize Quick Connect »), or from Caramel's web app: Settings › Account ›
//   Quick Connect, also in the account menu (routes/quick_connect.rs, CAR-228).
// - Chapters and trickplay thumbnails are sent in the Jellyfin item
//   (jellyfin/trickplay.rs, CAR-226), checked against Jellyfin 12.4 in CI.
//   Not tested in each app on a device.
// - Ports: 8096 on a Mac, 8098 on a Synology NAS (packaging/synology/build-spk.sh).

export type PlayerStatus = "Tested" | "Built in" | "Should work" | "Not tested" | "Doesn't work";

const PILL: Record<PlayerStatus, string> = {
  Tested: "bg-[#e7f3eb] text-ok",
  "Built in": "bg-[#e7f3eb] text-ok",
  "Should work": "bg-pill text-tab",
  "Not tested": "bg-pill text-tab",
  "Doesn't work": "bg-[#fce6e3] text-[#b3261e]",
};

export function StatusPill({ status, small = false, tiny = false }: { status: PlayerStatus; small?: boolean; tiny?: boolean }) {
  const size = tiny ? "px-2 py-0.5 text-[11px] font-semibold" : small ? "px-2.5 py-1 text-xs font-bold" : "px-[11px] py-[5px] text-[13px] font-bold";
  return (
    <span className={`rounded-full whitespace-nowrap ${size} ${PILL[status]}`}>
      {status}
    </span>
  );
}

export interface PlayerStep {
  title: string;
  /** Plain text, for the HowTo data in <head>. */
  text: string;
  /** What the page shows; the plain text when left out. */
  body?: ReactNode;
}

export interface PlayerFaq {
  question: string;
  answer: string;
}

/** JSON-LD for a player page: breadcrumb, HowTo and FAQ. */
export function playerJsonLd(path: string, howToName: string, steps: PlayerStep[], faq: PlayerFaq[]) {
  return docJsonLd({
    path,
    // Steps share one list, so each step points at the "Connect" heading.
    howTo: { name: howToName, steps: steps.map((s) => ({ name: s.title, text: s.text, url: `${SITE_URL}${path}#connect` })) },
    faq,
  });
}

export const QUICK_CONNECT_FAQ: PlayerFaq = {
  question: "Can I sign in with Quick Connect?",
  answer:
    "Yes. The app shows a 6-digit code. Within 10 minutes, open Caramel in a browser (your phone works), choose Quick Connect in the account menu, enter the code, check the device name and approve it. A Jellyfin app already signed in to Caramel can approve it too: in Swiftfin, Settings, your user, Quick Connect; in Streamyfin, Settings, Authorize Quick Connect.",
};

export const CHAPTERS_FAQ: PlayerFaq = {
  question: "Do I get chapters and preview thumbnails?",
  answer:
    "Yes, in apps that show them. Caramel sends a film's chapters and the small pictures shown above the seek bar. The pictures are made the first time the film is opened, so on a small NAS they can take a while to appear.",
};

export function discoveryFaq(listName: string): PlayerFaq {
  return {
    question: `Why isn't Caramel under ${listName}?`,
    answer:
      "Caramel answers the app's search only on the same home network. Through a VPN, from another network, or when the app and Caramel are on different subnets, the search cannot reach it: type its address instead.",
  };
}

export function PlayerGuide({
  path,
  heading,
  status,
  devices,
  lead,
  steps,
  untested = false,
  children,
  extraToc = [],
  faq,
}: {
  path: string;
  heading: string;
  status: PlayerStatus;
  devices: string[];
  lead: ReactNode;
  steps: PlayerStep[];
  /** "Should work" apps: ask people to tell us how it goes. */
  untested?: boolean;
  /** Extra sections after the steps. */
  children?: ReactNode;
  /** Table of contents entries for the extra sections. */
  extraToc?: { id: string; label: string }[];
  faq: PlayerFaq[];
}) {
  const extra = extraToc;
  const toc = [
    { id: "before-you-start", label: "Before you start" },
    { id: "connect", label: "Connect" },
    ...extra,
    { id: "questions", label: "Questions" },
  ];
  return (
    <DocsLayout path={path} toc={toc}>
      <H1>{heading}</H1>
      <ul className="mt-4 flex flex-wrap gap-2" aria-label="Status and devices">
        <li>
          <StatusPill status={status} />
        </li>
        {devices.map((d) => (
          <li key={d} className="rounded-full bg-pill px-[11px] py-[5px] text-[13px] whitespace-nowrap text-body">
            {d}
          </li>
        ))}
      </ul>
      <Lead>{lead}</Lead>

      <H2 id="before-you-start">Before you start</H2>
      <P>
        You need the address of the machine that runs Caramel, with its port (<B>8096</B> on a Mac, <B>8098</B> on a Synology NAS), and a
        Caramel username and password. To give each person their own, see{" "}
        <DocLink to="/docs/accounts">Accounts for family and friends</DocLink>. Away from home, see{" "}
        <DocLink to="/docs/remote-access">Remote access</DocLink>.
      </P>

      <H2 id="connect">Connect</H2>
      <Steps>
        {steps.map((s, i) => (
          <Step key={s.title} n={i + 1} title={s.title}>
            {s.body ?? s.text}
          </Step>
        ))}
      </Steps>
      {untested && (
        <Callout title="Tell us how it goes">
          If it works, or does not, <ExtLink href={ISSUES_URL}>open an issue on GitHub</ExtLink>. It moves the app to Tested, or tells us
          what to fix.
        </Callout>
      )}

      {children}

      <Questions items={faq} />
    </DocsLayout>
  );
}
