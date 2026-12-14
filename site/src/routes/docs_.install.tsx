import { Link, createFileRoute } from "@tanstack/react-router";
import { Code, DocLink, DocsLayout, H1, H2, Lead, P, docJsonLd } from "../components/docs/Docs";
import { OsLogo, type OsLogoName } from "../components/docs/OsLogos";
import { docPage } from "../lib/docs";
import { seo } from "../lib/seo";

// caramel.video/docs/install: one card per system, each with its own page (CAR-218).
// More systems (QNAP, Unraid…) get a card and a page here as they ship. Linux and Docker
// are in the betas since v0.4.0-beta.5, not in a stable release yet (CAR-256).

const PATH = "/docs/install";
const page = docPage(PATH);

export const Route = createFileRoute("/docs_/install")({
  head: () => seo({ title: page.title, description: page.description, path: PATH, jsonLd: docJsonLd({ path: PATH }) }),
  component: InstallOverview,
});

type Status = "Ready" | "Beta" | "Coming soon" | "For developers";

const SYSTEMS: { to: string; name: string; logo: OsLogoName; tile: string; status: Status; text: string }[] = [
  {
    to: "/docs/install/macos",
    name: "macOS",
    logo: "apple",
    tile: "bg-ink text-white",
    status: "Ready",
    text: "One line in Terminal. macOS 12 or later, Apple Silicon or Intel.",
  },
  {
    to: "/docs/install/synology",
    name: "Synology NAS",
    logo: "synology",
    tile: "bg-[#eef0f3] text-[#1e1e1e]",
    status: "Ready",
    text: "A native package from Package Center, without Docker. DSM 7.",
  },
  {
    to: "/docs/install/linux",
    name: "Linux",
    logo: "linux",
    tile: "bg-[#fff6d6] text-[#1e1e1e]",
    status: "Beta",
    text: "One line in a terminal, with a systemd service. x86_64 and arm64.",
  },
  {
    to: "/docs/install/docker",
    name: "Docker",
    logo: "docker",
    tile: "bg-[#eef0ff] text-[#6172ff]",
    status: "Beta",
    text: "One small image for amd64 and arm64, with docker run or Compose.",
  },
  {
    to: "/docs/install/windows",
    name: "Windows",
    logo: "windows",
    tile: "bg-[#e6f2fb] text-[#0078d4]",
    status: "Beta",
    text: "One line in PowerShell, or the installer. Windows 10 and 11, no admin rights.",
  },
  {
    to: "/docs/install/source",
    name: "From source",
    logo: "rust",
    tile: "bg-[#fbeee6] text-[#b7410e]",
    status: "For developers",
    text: "Build it with Rust and Node.js on macOS, Linux or Windows.",
  },
];

const PILL: Record<Status, string> = {
  Ready: "bg-[#e7f5ea] text-[#1f7a3a]",
  Beta: "bg-[#fdf0e6] text-[#b4520f]",
  "Coming soon": "bg-[#f6f1ea] text-[#8a6d4d]",
  "For developers": "bg-[#eef0f3] text-[#4b5563]",
};

const toc = [
  { id: "pick-your-machine", label: "Pick your machine" },
  { id: "after-installing", label: "After installing" },
];

function InstallOverview() {
  return (
    <DocsLayout path={PATH} toc={toc}>
      <H1>Install Caramel</H1>
      <Lead>
        Caramel is one program with the web app inside. It runs on a Mac or a Synology NAS, on Linux or in Docker (in the betas for
        now), and from source anywhere Rust builds.
      </Lead>

      <H2 id="pick-your-machine">Pick your machine</H2>
      <ul className="mt-5 grid gap-3 sm:grid-cols-2">
        {SYSTEMS.map((s) => (
          <li key={s.to}>
            <Link
              to={s.to}
              className="flex h-full items-start gap-4 rounded-[16px] border border-line-2 bg-white p-4 transition-colors hover:border-dot sm:p-5"
            >
              <span className={`flex h-12 w-12 shrink-0 items-center justify-center rounded-[12px] ${s.tile}`}>
                <OsLogo name={s.logo} className={s.logo === "synology" ? "w-10" : "h-6 w-6"} />
              </span>
              <span className="flex min-w-0 flex-col gap-1">
                <span className="flex flex-wrap items-center gap-x-2 gap-y-1">
                  <span className="text-base font-bold text-ink">{s.name}</span>
                  <span className={`rounded-full px-2 py-0.5 text-[11px] font-semibold ${PILL[s.status]}`}>{s.status}</span>
                </span>
                <span className="text-sm leading-[1.55] text-body">{s.text}</span>
              </span>
            </Link>
          </li>
        ))}
      </ul>

      <H2 id="after-installing">After installing</H2>
      <P>
        Caramel opens on its first-run setup: create the admin account and pick your folders. See{" "}
        <DocLink to="/docs/first-launch">First launch</DocLink>, then <DocLink to="/docs/players">connect your apps</DocLink>.
      </P>
      <P>
        From 0.5.0-beta.8, a computer or phone on the same home network can open Caramel at{" "}
        <Code>http://caramel.local:8096</Code> (<Code>:8098</Code> on Synology) instead of the machine's IP address. If another
        device already uses that name, Caramel takes <Code>caramel-2.local</Code> and writes it in its log. The name does not work
        through Tailscale, nor from a Docker container on the default bridge network (see{" "}
        <DocLink to="/docs/install/docker">Docker</DocLink>). To turn it off, set <Code>CARAMEL_DISABLE_MDNS=1</Code>.
      </P>
    </DocsLayout>
  );
}
