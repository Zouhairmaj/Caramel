import { createFileRoute } from "@tanstack/react-router";
import { Callout, Command, DocLink, DocsLayout, H1, H2, Lead, P, docJsonLd } from "../components/docs/Docs";
import { docPage } from "../lib/docs";
import { WINDOWS_INSTALL } from "../lib/install-commands";
import { seo } from "../lib/seo";

// install.ps1 only says the Windows version is not published yet (CAR-218).

const PATH = "/docs/install/windows";
const page = docPage(PATH);

export const Route = createFileRoute("/docs_/install_/windows")({
  head: () => seo({ title: page.title, description: page.description, path: PATH, jsonLd: docJsonLd({ path: PATH }) }),
  component: WindowsPage,
});

const toc = [
  { id: "install-line", label: "The install line" },
  { id: "today", label: "Run it today" },
];

function WindowsPage() {
  return (
    <DocsLayout path={PATH} toc={toc}>
      <H1>Install Caramel on Windows</H1>
      <Lead>A Windows version is coming. Until it is published, Caramel runs on Windows when you build it yourself.</Lead>
      <Callout title="Coming soon" warn>
        The Windows version is not published yet. In PowerShell, the line below will install it once it is; today it only says so.
      </Callout>

      <H2 id="install-line">The install line</H2>
      <Command command={WINDOWS_INSTALL} prompt=">" />

      <H2 id="today">Run it today</H2>
      <P>
        <DocLink to="/docs/install/source">Build Caramel from source</DocLink>: Rust, Node.js and three commands. Then follow{" "}
        <DocLink to="/docs/first-launch">First launch</DocLink>.
      </P>
    </DocsLayout>
  );
}
