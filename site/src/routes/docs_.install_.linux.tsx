import { createFileRoute } from "@tanstack/react-router";
import { Callout, Command, DocLink, DocsLayout, H1, H2, Lead, P, docJsonLd } from "../components/docs/Docs";
import { docPage } from "../lib/docs";
import { UNIX_INSTALL, UNIX_INSTALL_PHONE } from "../lib/install-commands";
import { seo } from "../lib/seo";

// install.sh stops with a message on Linux today (no Linux build published), CAR-218.

const PATH = "/docs/install/linux";
const page = docPage(PATH);

export const Route = createFileRoute("/docs_/install_/linux")({
  head: () => seo({ title: page.title, description: page.description, path: PATH, jsonLd: docJsonLd({ path: PATH }) }),
  component: LinuxPage,
});

const toc = [
  { id: "install-line", label: "The install line" },
  { id: "today", label: "Run it today" },
];

function LinuxPage() {
  return (
    <DocsLayout path={PATH} toc={toc}>
      <H1>Install Caramel on Linux</H1>
      <Lead>A Linux build is coming. Until it is published, Caramel runs on Linux when you build it yourself.</Lead>
      <Callout title="Coming soon" warn>
        There is no Linux build to download yet. The line below will install it once it is published; today it prints a message and
        stops.
      </Callout>

      <H2 id="install-line">The install line</H2>
      <Command command={UNIX_INSTALL} phone={UNIX_INSTALL_PHONE} />

      <H2 id="today">Run it today</H2>
      <P>
        <DocLink to="/docs/install/source">Build Caramel from source</DocLink>: Rust, Node.js and three commands. Then follow{" "}
        <DocLink to="/docs/first-launch">First launch</DocLink>.
      </P>
    </DocsLayout>
  );
}
