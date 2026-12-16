import { createFileRoute } from "@tanstack/react-router";
import { B, Callout, Code, CodeBlock, Definitions, DocLink, DocsLayout, ExtLink, H1, H2, Lead, P, docJsonLd } from "../components/docs/Docs";
import { docPage } from "../lib/docs";
import { DOCKER_IMAGE } from "../lib/install-commands";
import { seo } from "../lib/seo";
import { ISSUES_URL, SITE_URL } from "../lib/site";

// Checked against packaging/docker/Dockerfile (arm64: FROM scratch; amd64: Debian with VA-API
// and its Intel drivers, CAR-295; /config volume, ports 8096/tcp and 7359/udp,
// CARAMEL_DATA_DIR=/config) and packaging/docker/README.md (CAR-174), and the
// tags pushed by .github/workflows/build-spk.yml: <version> and `beta` for a beta, plus
// `latest` for a stable release. The first image is 0.4.0-beta.5, so `latest` does not
// exist yet (CAR-256).

const PATH = "/docs/install/docker";
const page = docPage(PATH);

export const Route = createFileRoute("/docs_/install_/docker")({
  head: () =>
    seo({
      title: page.title,
      description: page.description,
      path: PATH,
      jsonLd: docJsonLd({
        path: PATH,
        howTo: {
          name: "Run Caramel with Docker",
          steps: [
            { name: "Start the container", url: `${SITE_URL}${PATH}#run`, text: `Run ${DOCKER_IMAGE} with port 8096, a /config volume and your media folders mounted read-only.` },
            { name: "Open the web app", url: `${SITE_URL}${PATH}#run`, text: "Open http://<machine>:8096 in a browser." },
            { name: "Add your folders", url: `${SITE_URL}${PATH}#folders`, text: "Create the admin account and add the folders as they are inside the container, such as /media/movies." },
          ],
        },
      }),
    }),
  component: DockerPage,
});

const toc = [
  { id: "run", label: "docker run" },
  { id: "compose", label: "Docker Compose" },
  { id: "folders", label: "Folders and ports" },
  { id: "apps", label: "Jellyfin apps" },
  { id: "video-chip", label: "Video chip" },
  { id: "updates", label: "Updates" },
];

function DockerPage() {
  return (
    <DocsLayout path={PATH} toc={toc}>
      <H1>Run Caramel with Docker</H1>
      <Lead>
        One image for linux/amd64 and linux/arm64. On ARM it holds only the Caramel program and the certificates it needs for HTTPS: no
        shell, no base distribution. On x86-64 it adds a small Debian with the drivers that reach an Intel or NVIDIA video chip.
      </Lead>
      <Callout title="Beta" warn>
        The image exists since 0.4.0-beta.5 and is not in a stable release yet. Use the <Code>beta</Code> tag; <Code>latest</Code> will
        appear with the first stable release that has the image.
      </Callout>

      <H2 id="run">docker run</H2>
      <CodeBlock
        label="docker run"
        lines={[
          "docker run -d --name caramel --restart unless-stopped \\",
          "  -p 8096:8096 \\",
          "  -v caramel-config:/config \\",
          "  -v /path/to/movies:/media/movies:ro \\",
          "  -v /path/to/shows:/media/shows:ro \\",
          `  ${DOCKER_IMAGE}`,
        ]}
      />
      <P>
        Replace <Code>/path/to/movies</Code> and <Code>/path/to/shows</Code> with your folders. Then open{" "}
        <Code>http://&lt;machine&gt;:8096</Code>, create the admin account and add <Code>/media/movies</Code> and{" "}
        <Code>/media/shows</Code> as libraries (see <DocLink to="/docs/first-launch">First launch</DocLink>).
      </P>

      <H2 id="compose">Docker Compose</H2>
      <CodeBlock
        label="compose.yaml"
        lines={[
          "services:",
          "  caramel:",
          `    image: ${DOCKER_IMAGE}`,
          "    restart: unless-stopped",
          "    ports:",
          '      - "8096:8096"',
          "    volumes:",
          "      - caramel-config:/config",
          "      - /path/to/movies:/media/movies:ro",
          "      - /path/to/shows:/media/shows:ro",
          "volumes:",
          "  caramel-config:",
        ]}
      />

      <H2 id="folders">Folders and ports</H2>
      <Definitions
        items={[
          { term: "/config", text: "Database, posters, caches and settings. Keep it in a volume or a folder of yours.", mono: true },
          { term: "/media/…", text: "Your films and shows. Read-only (:ro) is enough: Caramel never writes there.", mono: true },
          { term: "8096/tcp", text: "Web app and the Jellyfin-compatible API.", mono: true },
          { term: "7359/udp", text: "Lets Jellyfin apps find Caramel on your network (see below).", mono: true },
        ]}
      />
      <P>
        Caramel runs as root inside the container. To run it as your own user, add <Code>--user "$(id -u):$(id -g)"</Code> and use a{" "}
        <Code>/config</Code> folder that this user owns. Settings from the environment work as everywhere, such as{" "}
        <Code>CARAMEL_LOG_LEVEL</Code> or <Code>CARAMEL_TMDB_API_KEY</Code>.
      </P>

      <H2 id="apps">Jellyfin apps</H2>
      <P>
        Jellyfin apps look for servers with a broadcast on UDP port 7359. Docker's default bridge network does not carry it: add{" "}
        <Code>--network host</Code> (and drop <Code>-p</Code>) if you want the apps to find Caramel by themselves; with Docker Desktop
        (Mac, Windows), host networking must first be turned on in its settings. Otherwise, type the
        address <Code>http://&lt;machine&gt;:8096</Code> in the app. See <DocLink to="/docs/players">Players</DocLink>.
      </P>
      <P>
        The same goes for the <Code>caramel.local</Code> address (multicast DNS on UDP port 5353): browsers on your network reach
        it only when the container uses <Code>--network host</Code>. To open it without the port
        (<Code>http://caramel.local</Code>), also add <Code>-e CARAMEL_PORT_80=1</Code>: Caramel then answers on port 80 of the
        machine as well, when it is free. Only do it on a machine that the Internet cannot reach on port 80 (see <DocLink to="/docs/install#without-the-port">Without the port</DocLink>).
      </P>

      <H2 id="video-chip">Video chip (experimental)</H2>
      <Callout title="Not tested on a real chip yet" warn>
        Converting video with an Intel or NVIDIA chip is new in 0.5.0-beta.5, on x86-64 only. It could not be tried on a real chip
        before release, so it stays off until you turn it on. When no chip answers, Caramel converts with the processor as before.
      </Callout>
      <P>
        Caramel only converts a video when the player cannot read it (see <DocLink to="/docs/formats">Formats</DocLink>). To let a chip
        do that work, give it to the container, then turn on <B>Convert video with the chip</B> in{" "}
        <B>Settings › Playback › This server</B>. That card also says which chip Caramel found, or why it found none (for example,
        a container that was not given <Code>/dev/dri</Code>).
      </P>
      <P>With an Intel chip:</P>
      <CodeBlock label="Intel (VA-API)" lines={["  --device /dev/dri/renderD128 \\"]} />
      <P>With an NVIDIA chip:</P>
      <CodeBlock label="NVIDIA (NVENC)" lines={["  --gpus all \\"]} />
      <P>
        Add these lines to the <Code>docker run</Code> command above. NVIDIA needs the NVIDIA Container Toolkit on the machine. With{" "}
        <Code>--user</Code>, the user must also be allowed to open the chip: add{" "}
        <Code>--group-add "$(stat -c %g /dev/dri/renderD128)"</Code>. The image holds the Intel driver Debian ships, which may not
        encode on every Intel generation. It holds no AMD driver: with an AMD chip, use the{" "}
        <DocLink to="/docs/install/linux">Linux install</DocLink>. Instead of the switch in Settings, you can set{" "}
        <Code>-e CARAMEL_TRANSCODE_HW=1</Code> (or <Code>0</Code>): the variable wins, and Settings then shows the switch locked.
      </P>
      <P>With Docker Compose, the same settings go in the service:</P>
      <CodeBlock
        label="Docker Compose, video chip"
        lines={[
          "    devices:                      # Intel",
          "      - /dev/dri/renderD128:/dev/dri/renderD128",
          "    gpus: all                     # NVIDIA, instead of devices (Compose 2.30 or newer)",
        ]}
      />
      <CodeBlock label="Check what Caramel found" lines={["docker exec caramel caramel --video-chip"]} />
      <P>
        It prints the chip Caramel can encode with, or why none was usable. If it works for you, or does not, please{" "}
        <ExtLink href={ISSUES_URL}>tell us on GitHub</ExtLink> with that output.
      </P>

      <H2 id="updates">Updates</H2>
      <CodeBlock label="Update" lines={[`docker pull ${DOCKER_IMAGE}`, "docker rm -f caramel", "# then run the docker run line again"]} />
      <P>
        With Compose: <Code>docker compose pull</Code> then <Code>docker compose up -d</Code>. Your library stays in{" "}
        <Code>/config</Code>.
      </P>
      <Callout title="Other ways">
        Without Docker, the <DocLink to="/docs/install/linux">Linux install line</DocLink> sets up the same program with a systemd service.
        On a Synology NAS, the <DocLink to="/docs/install/synology">native package</DocLink> needs no Docker.
      </Callout>
    </DocsLayout>
  );
}
