import { createFileRoute } from "@tanstack/react-router";
import {
  B,
  Callout,
  Code,
  CodeBlock,
  Command,
  Definitions,
  DocLink,
  DocsLayout,
  ExtLink,
  H1,
  H2,
  Lead,
  P,
  Step,
  Steps,
  docJsonLd,
} from "../components/docs/Docs";
import { docPage } from "../lib/docs";
import { LINUX_INSTALL, LINUX_INSTALL_PHONE, UNIX_INSTALL, UNIX_INSTALL_PHONE } from "../lib/install-commands";
import { seo } from "../lib/seo";
import { GITHUB_URL, ISSUES_URL } from "../lib/site";

// Checked against site/src/install.sh (install_linux, write_unit) and its CI test
// packaging/linux/test-install.sh (CAR-176). Linux downloads are in the betas since
// v0.4.0-beta.5, not in a stable release yet: without --beta the installer says so and takes
// the newest beta (CAR-256). The x86_64 download is linked to glibc 2.28+ and loads the video
// chip drivers at run time; arm64 is static (CAR-295, .github/workflows/build-spk.yml).

const PATH = "/docs/install/linux";
const page = docPage(PATH);

export const Route = createFileRoute("/docs_/install_/linux")({
  head: () =>
    seo({
      title: page.title,
      description: page.description,
      path: PATH,
      jsonLd: docJsonLd({
        path: PATH,
        howTo: {
          name: "Install Caramel on Linux",
          steps: [
            { name: "Run the install line", text: `Run ${LINUX_INSTALL}. It installs Caramel in /usr/local/bin and starts its systemd service.` },
            { name: "Open the web app", text: "Open http://<machine>:8096 in a browser." },
            { name: "Finish the first launch", text: "Create the admin account and pick your media folders." },
          ],
        },
      }),
    }),
  component: LinuxPage,
});

const toc = [
  { id: "install", label: "Install" },
  { id: "without-sudo", label: "Without sudo" },
  { id: "service", label: "The service" },
  { id: "video-chip", label: "Video chip" },
  { id: "updates", label: "Updates" },
  { id: "uninstall", label: "Uninstall" },
];

function LinuxPage() {
  return (
    <DocsLayout path={PATH} toc={toc}>
      <H1>Install Caramel on Linux</H1>
      <Lead>
        On 64-bit Intel and AMD (x86_64) or ARM (arm64) machines with systemd. Caramel is one program: nothing else to install. On
        x86_64 it needs glibc 2.28 or newer, which Debian 10, Ubuntu 18.10, RHEL 8 and everything after them have; on Alpine, use the{" "}
        <DocLink to="/docs/install/docker">Docker image</DocLink>.
      </Lead>
      <Callout title="Beta" warn>
        Linux builds are in the betas since 0.4.0-beta.5 and not in a stable release yet. Until one is, the install line says so and
        installs the newest beta.
      </Callout>

      <H2 id="install">Install</H2>
      <Steps>
        <Step n={1} title="Run this line in a terminal">
          <Command command={LINUX_INSTALL} phone={LINUX_INSTALL_PHONE} />
          <p className="mt-3">
            The script downloads Caramel for your processor from GitHub, checks its SHA-256 checksum, puts it in{" "}
            <Code>/usr/local/bin/caramel</Code> and starts a service that comes back each time the machine starts.
          </p>
        </Step>
        <Step n={2} title="Open the web app">
          In a browser, open <Code>http://&lt;machine&gt;:8096</Code>. The script prints the address at the end.
        </Step>
        <Step n={3} title="Finish the first launch">
          Create the admin account and pick your folders. See <DocLink to="/docs/first-launch">First launch</DocLink>.
        </Step>
      </Steps>
      <Definitions
        items={[
          { term: "Program", text: <Code>/usr/local/bin/caramel</Code> },
          { term: "Data", text: <>Database, posters and caches in <Code>/var/lib/caramel</Code></> },
          {
            term: "Runs as",
            text: (
              <>
                The user who ran <Code>sudo</Code>, so Caramel can read the folders you can read. Run as root without sudo, the script
                creates a <Code>caramel</Code> system user instead: give it read access to your media folders.
              </>
            ),
          },
        ]}
      />

      <H2 id="without-sudo">Without sudo</H2>
      <P>Just for your own account, with no administrator rights:</P>
      <Command command={UNIX_INSTALL} phone={UNIX_INSTALL_PHONE} />
      <P>
        Caramel then goes in <Code>~/.local/bin</Code>, its data in <Code>~/.local/share/caramel</Code> (under <Code>$XDG_DATA_HOME</Code> if you set it), with a systemd user service
        that starts when you log in. To start it with the machine, before anyone logs in, run{" "}
        <Code>sudo loginctl enable-linger $USER</Code> once. Options: <Code>--beta</Code> and <Code>--no-launch</Code> after{" "}
        <Code>sh -s --</Code>, as <DocLink to="/docs/install/macos" hash="options">on a Mac</DocLink>.
      </P>
      <P>
        Without systemd (some containers, Alpine with OpenRC), or when no user session is running (after <Code>su</Code>), the program is
        still installed and the script prints the line that starts it.
      </P>

      <H2 id="service">The service</H2>
      <CodeBlock
        label="Service commands"
        lines={[
          "systemctl status caramel        # is it running?",
          "sudo systemctl restart caramel  # restart it",
          "sudo journalctl -u caramel -f   # follow its log",
        ]}
      />
      <P>
        For the user service (installed without sudo), use <Code>systemctl --user</Code> and <Code>journalctl --user -u caramel</Code>.
      </P>

      <H2 id="video-chip">Video chip (experimental)</H2>
      <Callout title="Not tested on a real chip yet" warn>
        Converting video with an Intel, AMD or NVIDIA chip is new in 0.5.0-beta.5, on x86_64 only. It could not be tried on a real chip
        before release, so it stays off until you turn it on. When no chip answers, Caramel converts with the processor as before.
      </Callout>
      <P>
        Caramel only converts a video when the player cannot read it (see <DocLink to="/docs/formats">Formats</DocLink>). It uses the
        drivers your system already has: the NVIDIA driver for an NVIDIA card (NVENC), or VA-API for Intel and AMD (the{" "}
        <Code>intel-media-va-driver</Code> or <Code>mesa-va-drivers</Code> package on Debian and Ubuntu). First ask Caramel what it
        finds:
      </P>
      <CodeBlock label="Check what Caramel found" lines={["caramel --video-chip"]} />
      <P>
        Then turn on <B>Convert video with the chip</B> in <B>Settings › Playback › This server</B>. It applies from the next
        conversion, no restart needed, and the card says which chip Caramel found or why it found none. Or set it for the service
        (the variable wins, and Settings then shows the switch locked):
      </P>
      <CodeBlock
        label="Turn the video chip on, without Settings"
        lines={[
          "sudo systemctl edit caramel",
          "# in the editor, add these two lines, then save:",
          "#   [Service]",
          "#   Environment=CARAMEL_TRANSCODE_HW=1",
          "sudo systemctl restart caramel",
        ]}
      />
      <P>
        For the user service (installed without sudo), the same with <Code>systemctl --user</Code> and no <Code>sudo</Code>.
      </P>
      <P>
        The user Caramel runs as must be allowed to open the chip (on most systems: be in the <Code>render</Code> or{" "}
        <Code>video</Code> group). If it works for you, or does not, please <ExtLink href={ISSUES_URL}>tell us on GitHub</ExtLink> with
        the output of <Code>caramel --video-chip</Code>.
      </P>

      <H2 id="updates">Updates</H2>
      <P>
        Run the same install line again, the one you installed with: with <Code>sudo</Code> for a system install, without it for a
        user install (otherwise you get a second copy beside the first). It replaces the program and restarts the service; your
        library, accounts and settings stay in the data folder.
      </P>

      <H2 id="uninstall">Uninstall</H2>
      <CodeBlock
        label="Uninstall commands"
        lines={[
          "sudo systemctl disable --now caramel",
          "sudo rm /etc/systemd/system/caramel.service /usr/local/bin/caramel",
          "sudo systemctl daemon-reload",
        ]}
      />
      <P>
        The data stays in <Code>/var/lib/caramel</Code>: delete that folder too to remove everything. If the script created a{" "}
        <Code>caramel</Code> system user, <Code>sudo userdel caramel</Code> removes it.
      </P>
      <P>Installed without sudo:</P>
      <CodeBlock
        label="Uninstall commands, user install"
        lines={[
          "systemctl --user disable --now caramel",
          'rm "${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user/caramel.service" ~/.local/bin/caramel',
          "systemctl --user daemon-reload",
        ]}
      />
      <P>
        Your data is in <Code>~/.local/share/caramel</Code> (or under <Code>$XDG_DATA_HOME</Code> if you set it).
      </P>
      <Callout title="Other ways">
        The <Code>.tar.gz</Code> files are on each <ExtLink href={`${GITHUB_URL}/releases`}>GitHub release</ExtLink>. Prefer containers? Use
        the <DocLink to="/docs/install/docker">Docker image</DocLink>. On a Synology NAS, use the{" "}
        <DocLink to="/docs/install/synology">native package</DocLink> instead: the script stops there. You can also{" "}
        <B>build Caramel yourself</B>: see <DocLink to="/docs/install/source">From source</DocLink>.
      </Callout>
    </DocsLayout>
  );
}
