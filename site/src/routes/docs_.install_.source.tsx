import { createFileRoute } from "@tanstack/react-router";
import { Code, CodeBlock, DocLink, DocsLayout, H1, H2, Lead, P, docJsonLd } from "../components/docs/Docs";
import { docPage } from "../lib/docs";
import { seo } from "../lib/seo";

// Checked against Cargo.toml (rust-version 1.99), web/package.json and the README (CAR-218).

const PATH = "/docs/install/source";
const page = docPage(PATH);
const BUILD = [
  "git clone https://github.com/Zouhairmaj/caramel && cd caramel",
  "(cd web && pnpm install && pnpm build)",
  "cargo run --release -p caramel-server",
];

export const Route = createFileRoute("/docs_/install_/source")({
  head: () =>
    seo({
      title: page.title,
      description: page.description,
      path: PATH,
      jsonLd: docJsonLd({
        path: PATH,
        howTo: {
          name: "Build Caramel from source",
          steps: [
            { name: "Get the code", text: BUILD[0] },
            { name: "Build the web app", text: BUILD[1] },
            { name: "Build and start the server", text: `${BUILD[2]}, then open http://localhost:8096.` },
          ],
        },
      }),
    }),
  component: SourcePage,
});

const toc = [
  { id: "requirements", label: "What you need" },
  { id: "build", label: "Build and run" },
];

function SourcePage() {
  return (
    <DocsLayout path={PATH} toc={toc}>
      <H1>Build Caramel from source</H1>
      <Lead>On macOS, Linux or Windows. This is also how to run Caramel on Linux and Windows until their builds are published.</Lead>

      <H2 id="requirements">What you need</H2>
      <P>Rust 1.99 or later, and Node.js 24 with pnpm for the web app.</P>

      <H2 id="build">Build and run</H2>
      <CodeBlock label="Build commands" lines={BUILD} />
      <P>
        Then open <Code>http://localhost:8096</Code> and follow <DocLink to="/docs/first-launch">First launch</DocLink>. On macOS and
        Windows, a build with the <Code>tray</Code> feature runs in the menu bar or notification area with <Code>--tray</Code>.
      </P>
    </DocsLayout>
  );
}
