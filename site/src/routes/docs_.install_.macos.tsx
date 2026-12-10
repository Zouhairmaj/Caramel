import { createFileRoute } from "@tanstack/react-router";
import { B, Callout, Code, Command, Definitions, DocLink, DocsLayout, ExtLink, H1, H2, Lead, P, Step, Steps, docJsonLd } from "../components/docs/Docs";
import { docPage } from "../lib/docs";
import { UNIX_INSTALL, UNIX_INSTALL_BETA, UNIX_INSTALL_BETA_PHONE, UNIX_INSTALL_PHONE } from "../lib/install-commands";
import { seo } from "../lib/seo";
import { GITHUB_URL } from "../lib/site";

// Checked against site/src/install.sh and the README (CAR-218).

const PATH = "/docs/install/macos";
const page = docPage(PATH);

export const Route = createFileRoute("/docs_/install_/macos")({
  head: () =>
    seo({
      title: page.title,
      description: page.description,
      path: PATH,
      jsonLd: docJsonLd({
        path: PATH,
        howTo: {
          name: "Install Caramel on a Mac",
          steps: [
            { name: "Open Terminal and run the install line", text: `Run ${UNIX_INSTALL}. It installs Caramel.app in /Applications and opens it.` },
            { name: "Open the web app", text: "Click the Caramel icon in the menu bar, then Open Caramel. The browser opens http://localhost:8096." },
            { name: "Finish the first launch", text: "Create the admin account and pick your media folders." },
          ],
        },
      }),
    }),
  component: MacPage,
});

const toc = [
  { id: "install", label: "Install" },
  { id: "options", label: "Options" },
  { id: "without-terminal", label: "Without Terminal" },
  { id: "updates", label: "Updates" },
];

function MacPage() {
  return (
    <DocsLayout path={PATH} toc={toc}>
      <H1>Install Caramel on a Mac</H1>
      <Lead>macOS 12 Monterey or later, on Apple Silicon or Intel. Caramel runs in the menu bar; there is no window to keep open.</Lead>

      <H2 id="install">Install</H2>
      <Steps>
        <Step n={1} title="Open Terminal and run this line">
          <Command command={UNIX_INSTALL} phone={UNIX_INSTALL_PHONE} />
          <p className="mt-3">
            The script finds the latest stable Caramel for Mac on GitHub, checks its SHA-256 checksum, puts Caramel.app in{" "}
            <Code>/Applications</Code> (or <Code>~/Applications</Code> if you can't write there) and opens it.
          </p>
        </Step>
        <Step n={2} title="Open the web app">
          Click the Caramel icon in the menu bar, then <B>Open Caramel</B>. Your browser opens <Code>http://localhost:8096</Code> on the
          first-run setup.
        </Step>
        <Step n={3} title="Finish the first launch">
          Create the admin account and pick your folders. See <DocLink to="/docs/first-launch">First launch</DocLink>.
        </Step>
      </Steps>

      <H2 id="options">Options</H2>
      <Definitions
        items={[
          { term: "--beta", text: "Installs the newest build, betas included.", mono: true },
          { term: "--no-launch", text: "Installs without opening Caramel.", mono: true },
        ]}
      />
      <Command command={UNIX_INSTALL_BETA} phone={UNIX_INSTALL_BETA_PHONE} />

      <H2 id="without-terminal">Without Terminal</H2>
      <P>
        Download <Code>Caramel-&lt;version&gt;-macos-universal.zip</Code> from the{" "}
        <ExtLink href={`${GITHUB_URL}/releases/latest`}>latest GitHub release</ExtLink> and move Caramel.app to Applications. The app is
        not signed by Apple yet, so macOS blocks it the first time: open <B>System Settings › Privacy &amp; Security</B> and click{" "}
        <B>Open Anyway</B>. The Terminal line above doesn't hit this step.
      </P>

      <H2 id="updates">Updates</H2>
      <P>
        Caramel checks for a new version every 4 hours and installs it from the menu in one click. It only installs updates signed by
        Caramel. Betas are off unless you turn on <B>Receive Beta Updates</B> in Settings › About Caramel.
      </P>
      <Callout title="Other machines">
        Caramel also runs on a <DocLink to="/docs/install/synology">Synology NAS</DocLink>, and can be{" "}
        <DocLink to="/docs/install/source">built from source</DocLink>.
      </Callout>
    </DocsLayout>
  );
}
