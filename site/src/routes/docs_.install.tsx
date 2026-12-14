import { Link, createFileRoute } from "@tanstack/react-router";
import { Callout, Code, Definitions, DocLink, DocsLayout, H1, H2, Lead, P, docJsonLd } from "../components/docs/Docs";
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
  { id: "without-the-port", label: "Without the port" },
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
        <DocLink to="/docs/install/docker">Docker</DocLink>). To turn it off, set <Code>CARAMEL_DISABLE_MDNS=1</Code>. An admin
        finds both addresses, with a Copy button, in <Code>Settings › About Caramel</Code>; the Mac menu shows the name.
      </P>

      <H2 id="without-the-port">Without the port</H2>
      <P>
        A browser given no port goes to port 80. When Caramel also answers on port 80, <Code>http://caramel.local</Code> works
        as it is. Its main port (<Code>8096</Code>) stays: Infuse and the Jellyfin apps keep using it.
      </P>
      <Callout title="Port 80 and the Internet" warn>
        On a server, port 80 is the port firewalls most often leave open to the Internet. So Caramel only takes it on its own in the
        Mac and Windows apps, where the firewall already treats both ports the same. On Linux and in Docker, turn it on yourself,
        and only on a machine that the Internet cannot reach on port 80.
      </Callout>
      <Definitions
        items={[
          {
            term: "Mac",
            text: (
              <>
                Works on its own: any app may answer on port 80 since macOS 10.14, as long as no other app does. To leave port 80
                alone, set <Code>CARAMEL_DISABLE_PORT_80=1</Code>.
              </>
            ),
          },
          {
            term: "Windows",
            text: (
              <>
                Works on its own when port 80 is free (IIS, or another web server, can hold it). To leave port 80 alone, set{" "}
                <Code>CARAMEL_DISABLE_PORT_80=1</Code>.
              </>
            ),
          },
          {
            term: "Linux",
            text: (
              <>
                Off until you ask: run <Code>sudo systemctl edit caramel</Code>, add <Code>[Service]</Code> and{" "}
                <Code>Environment=CARAMEL_PORT_80=1</Code>, then <Code>sudo systemctl restart caramel</Code>. The service set up by
                the install command already has the right to answer on port 80 (<Code>AmbientCapabilities=CAP_NET_BIND_SERVICE</Code>).
                Installed for your user only, it cannot take the port.
              </>
            ),
          },
          {
            term: "Docker",
            text: (
              <>
                Off until you ask: with <Code>--network host</Code> (needed for <Code>caramel.local</Code> anyway), add{" "}
                <Code>-e CARAMEL_PORT_80=1</Code> and keep port 80 of the machine free. The image runs as root, which may use port
                80; with <Code>--user</Code>, it cannot. See <DocLink to="/docs/install/docker">Docker</DocLink>.
              </>
            ),
          },
          {
            term: "Synology",
            text: (
              <>
                DSM already answers on port 80, so Caramel cannot. Add a rule instead: <Code>Control Panel › Login Portal ›
                Advanced › Reverse Proxy › Create</Code>. Source: HTTP, host name <Code>caramel.local</Code>, port 80.
                Destination: HTTP, <Code>localhost</Code>, port <Code>8098</Code>.
              </>
            ),
          },
        ]}
      />
    </DocsLayout>
  );
}
