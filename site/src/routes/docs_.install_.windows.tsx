import { createFileRoute } from "@tanstack/react-router";
import { B, Callout, Code, Command, Definitions, DocLink, DocsLayout, ExtLink, H1, H2, Lead, P, Step, Steps, docJsonLd } from "../components/docs/Docs";
import { docPage } from "../lib/docs";
import { WINDOWS_INSTALL } from "../lib/install-commands";
import { seo } from "../lib/seo";
import { GITHUB_URL } from "../lib/site";

// Checked against site/src/install.ps1, packaging/windows/caramel.iss and the install test of
// .github/workflows/build-windows.yml (CAR-175). The Windows installer is in the betas, not in
// a stable release yet: the install line says so and takes the newest beta.

const PATH = "/docs/install/windows";
const page = docPage(PATH);

export const Route = createFileRoute("/docs_/install_/windows")({
  head: () =>
    seo({
      title: page.title,
      description: page.description,
      path: PATH,
      jsonLd: docJsonLd({
        path: PATH,
        howTo: {
          name: "Install Caramel on Windows",
          steps: [
            { name: "Run the install line", text: `In PowerShell, run ${WINDOWS_INSTALL}. It installs Caramel for your account and starts it.` },
            { name: "Open the web app", text: "Open http://localhost:8096 in a browser." },
            { name: "Finish the first launch", text: "Create the admin account and pick your media folders." },
          ],
        },
      }),
    }),
  component: WindowsPage,
});

const toc = [
  { id: "install", label: "Install" },
  { id: "installer", label: "With the installer" },
  { id: "notification-area", label: "In the notification area" },
  { id: "video-chip", label: "Video chip" },
  { id: "updates", label: "Updates" },
  { id: "uninstall", label: "Uninstall" },
];

function WindowsPage() {
  return (
    <DocsLayout path={PATH} toc={toc}>
      <H1>Install Caramel on Windows</H1>
      <Lead>On 64-bit Windows 11, or Windows 10 version 1809 or later. No administrator rights needed.</Lead>
      <Callout title="Beta" warn>
        The Windows version is in the betas and not in a stable release yet. Until one is, the install line says so and installs the
        newest beta.
      </Callout>

      <H2 id="install">Install</H2>
      <Steps>
        <Step n={1} title="Run this line in PowerShell">
          <Command command={WINDOWS_INSTALL} prompt=">" />
          <p className="mt-3">
            The script downloads the Caramel installer from GitHub, checks its SHA-256 checksum and runs it for your account only.
            Caramel then starts in the notification area.
          </p>
        </Step>
        <Step n={2} title="Open the web app">
          In a browser, open <Code>http://localhost:8096</Code>, or click the Caramel icon in the notification area.
        </Step>
        <Step n={3} title="Finish the first launch">
          Create the admin account and pick your folders. See <DocLink to="/docs/first-launch">First launch</DocLink>.
        </Step>
      </Steps>
      <Definitions
        items={[
          { term: "Program", text: <Code>%LOCALAPPDATA%\Programs\Caramel\caramel.exe</Code> },
          { term: "Data", text: <>Database, posters, caches and the log in <Code>%LOCALAPPDATA%\Caramel</Code></> },
          { term: "Starts", text: "When you sign in to Windows (set by the first install). Turn it off with the Start with Windows switch in the panel; an update keeps your choice." },
        ]}
      />
      <P>
        Windows Firewall may ask whether Caramel can use the network the first time it starts: allow it on private networks so your
        TV and phone can reach it.
      </P>

      <H2 id="installer">With the installer</H2>
      <P>
        Prefer a download? Each <ExtLink href={`${GITHUB_URL}/releases`}>GitHub release</ExtLink> carries{" "}
        <Code>Caramel-&lt;version&gt;-windows-x64-setup.exe</Code> and its <Code>.sha256</Code>. The installer is not signed with a
        Microsoft certificate yet, so a file downloaded with a browser makes SmartScreen say "Windows protected your PC": click{" "}
        <B>More info</B>, then <B>Run anyway</B>. The install line does not hit this screen.
      </P>
      <P>
        The panel is drawn by Microsoft Edge WebView2, which comes with Windows 11 and recent Windows 10. If it is missing, the installer
        opened by hand offers its download page (the install line does not ask). Without it Caramel still serves your library, but its
        panel does not open: install <ExtLink href="https://developer.microsoft.com/microsoft-edge/webview2/">WebView2</ExtLink> and
        restart Caramel.
      </P>

      <H2 id="notification-area">In the notification area</H2>
      <P>
        The Caramel icon opens a panel with the server status, its address on your network, what is playing, library scans, Show
        Logs, Start with Windows, Restart and Quit. If the icon is hidden, it is behind the arrow next to the clock.
      </P>

      <H2 id="video-chip">Video chip (experimental)</H2>
      <Callout title="Not tested on a real chip yet" warn>
        Converting video with an NVIDIA, Intel or AMD chip is new on Windows in 0.5.0-beta.5. It could not be tried on a real chip
        before release, so it stays off until you turn it on. When no chip answers, Caramel converts with the processor as before.
      </Callout>
      <P>
        Caramel only converts a video when the player cannot read it (see <DocLink to="/docs/formats">Formats</DocLink>). With the
        setting on, the encoding is done by the hardware encoder your graphics driver installs in Windows (Media Foundation), so keep
        that driver up to date. Nothing else to install. To turn it on, open <B>Settings › Playback</B>: the <B>This server</B> card
        shows the chip Caramel found. Turn on <B>Convert video with the chip</B>; it applies from the next converted film.
      </P>
      <P>
        After the next converted film, <B>Show Logs</B> has a line that says{" "}
        <Code>video transcodes use the video chip (Media Foundation)</Code>, or why no chip was usable. To turn it off again, use the
        same switch. The <Code>CARAMEL_TRANSCODE_HW</Code> variable (<Code>setx CARAMEL_TRANSCODE_HW 1</Code> or <Code>0</Code>,
        then Quit and reopen Caramel) still works and wins over the switch, which Settings then shows locked.
      </P>
      <P>
        If it works for you, or does not, please <ExtLink href={`${GITHUB_URL}/issues`}>tell us on GitHub</ExtLink> with that line
        and your graphics card.
      </P>

      <H2 id="updates">Updates</H2>
      <P>
        Caramel looks for a new version at launch, then every few hours. When one is ready, the panel shows it with a Download button
        that opens its release page. Or run the install line again: it closes Caramel, installs the new version and starts it. Your library, accounts
        and settings stay in <Code>%LOCALAPPDATA%\Caramel</Code>.
      </P>

      <H2 id="uninstall">Uninstall</H2>
      <P>
        In <B>Settings &gt; Apps &gt; Installed apps</B>, find Caramel and choose <B>Uninstall</B>. Caramel stops and its program goes;
        your data stays in <Code>%LOCALAPPDATA%\Caramel</Code>: delete that folder too to remove everything.
      </P>
      <Callout title="Other ways">
        You can also <B>build Caramel yourself</B>: see <DocLink to="/docs/install/source">From source</DocLink>.
      </Callout>
    </DocsLayout>
  );
}
