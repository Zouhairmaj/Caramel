import { createFileRoute } from "@tanstack/react-router";
import { Callout, Code, Command, DocLink, DocsLayout, Questions, H1, H2, H3, Lead, P, docJsonLd } from "../components/docs/Docs";
import { docPage } from "../lib/docs";
import { seo } from "../lib/seo";

// Checked against the README (reverse proxy, Tailscale Funnel), the trusted
// proxy rule of the server (X-Forwarded-Proto only from 127.0.0.1) and the
// Tailscale Funnel docs. Nothing for remote access is built into Caramel yet.

const PATH = "/docs/remote-access";
const page = docPage(PATH);
const FUNNEL = "tailscale funnel --bg --https=443 http://127.0.0.1:8098";

const faq = [
  {
    question: "Can I watch Caramel away from home?",
    answer:
      "Yes, but it is not built in yet. Use Tailscale on your devices, Tailscale Funnel for a public HTTPS address, or your own domain with an HTTPS reverse proxy.",
  },
  {
    question: "Is it safe to put Caramel on the internet?",
    answer:
      "Every page, API call and stream needs a signed-in user, passwords are hashed with Argon2 and repeated failed sign-ins are blocked for a while. Always use HTTPS.",
  },
];

export const Route = createFileRoute("/docs_/remote-access")({
  head: () => seo({ title: page.title, description: page.description, path: PATH, jsonLd: docJsonLd({ path: PATH, faq }) }),
  component: RemoteAccessPage,
});

const toc = [
  { id: "tailscale", label: "Tailscale" },
  { id: "funnel", label: "Funnel" },
  { id: "reverse-proxy", label: "Reverse proxy" },
  { id: "questions", label: "Questions" },
];

function RemoteAccessPage() {
  return (
    <DocsLayout path={PATH} toc={toc}>
      <H1>Remote access</H1>
      <Lead>Watching away from home, today: through Tailscale or your own HTTPS reverse proxy.</Lead>
      <Callout title="Not built in yet" warn>
        Caramel has no remote access switch today: it listens on your home network. The two ways below work now, because every page and
        stream needs a signed-in user (see <DocLink to="/docs/accounts">Accounts</DocLink>).
      </Callout>

      <H2 id="tailscale">Option 1: Tailscale</H2>
      <P>
        Tailscale links your devices into a private network. Install it on the machine that runs Caramel and on the devices that watch, then
        open Caramel at the machine's Tailscale name (with MagicDNS on) and the port, for example <Code>http://my-nas:8098</Code>.
      </P>

      <H3 id="funnel">For friends without Tailscale: Funnel</H3>
      <P>
        Funnel gives Caramel a public HTTPS address on ts.net. Allow Funnel for this machine in your Tailscale admin console, then run this on
        that machine (port 8098 on Synology, 8096 on a Mac):
      </P>
      <Command command={FUNNEL} phone={"tailscale funnel --bg \\\n --https=443 \\\n http://127.0.0.1:8098"} />
      <P>
        <Code>--bg</Code> keeps it on after a restart. To stop it: <Code>tailscale funnel --https=443 off</Code>.
      </P>
      <Callout title="Speed">
        Funnel traffic goes through Tailscale's relays, which are not made for video: a 4K film may stutter. Friends who install Tailscale
        and join through a shared machine usually get full speed.
      </Callout>

      <H2 id="reverse-proxy">Option 2: your own domain and a reverse proxy</H2>
      <P>
        Put an HTTPS reverse proxy (the one in DSM, Caddy…) in front of Caramel's port and open port 443 on your router. Run the proxy on the
        same machine as Caramel: Caramel only trusts the HTTPS information it sends when it comes from that machine.
      </P>
      <Questions items={faq} />
    </DocsLayout>
  );
}
