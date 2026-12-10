import { createFileRoute } from "@tanstack/react-router";
import { B, Callout, DocLink, DocsLayout, Figure, H1, H2, Lead, P, docJsonLd } from "../components/docs/Docs";
import { docPage } from "../lib/docs";
import { seo } from "../lib/seo";

// Checked against web/src/pages/OnboardingPage.tsx and the username rules of auth.rs.

const PATH = "/docs/first-launch";
const page = docPage(PATH);

export const Route = createFileRoute("/docs_/first-launch")({
  head: () =>
    seo({
      title: page.title,
      description: page.description,
      path: PATH,
      jsonLd: docJsonLd({
        path: PATH,
        howTo: {
          name: "Set up Caramel the first time",
          steps: [
            {
              name: "Create the admin account",
              text: "Pick a username (lowercase letters, numbers, dots, dashes, underscores) and a password of at least 8 characters.",
              url: `https://caramel.video${PATH}#admin-account`,
            },
            {
              name: "Add your media folders",
              text: "Type a path or click Browse to pick the folders that hold your films and series.",
              url: `https://caramel.video${PATH}#media-folders`,
            },
            {
              name: "Scan",
              text: "Caramel reads each file and fetches posters and details from TMDB.",
              url: `https://caramel.video${PATH}#scan`,
            },
          ],
        },
      }),
    }),
  component: FirstLaunchPage,
});

const toc = [
  { id: "admin-account", label: "1. Admin account" },
  { id: "media-folders", label: "2. Media folders" },
  { id: "scan", label: "3. Scan" },
];

function FirstLaunchPage() {
  return (
    <DocsLayout path={PATH} toc={toc}>
      <H1>First launch</H1>
      <Lead>Three steps: the admin account, your folders, the first scan.</Lead>
      <P>
        The web app walks you through three steps the first time it opens, right after you{" "}
        <DocLink to="/docs/install">install Caramel</DocLink>. Nothing leaves your server: there is no Caramel cloud account.
      </P>

      <H2 id="admin-account">1. Create the admin account</H2>
      <P>
        This account manages the server: libraries, accounts and settings. The username takes lowercase letters, numbers, dots, dashes and
        underscores; the password needs at least 8 characters.
      </P>
      <Figure
        src="/img/docs/first-launch-account.webp"
        phoneSrc="/img/docs/first-launch-account-phone.webp"
        width={1440}
        height={900}
        alt="Caramel setup, step 1 of 3: Create your admin account, with username, password and confirm password fields."
        caption="Step 1 of 3 in the web app."
      />

      <H2 id="media-folders">2. Add your media folders</H2>
      <P>
        Type a path, or click <B>Browse…</B> to pick a folder on the server. Each folder shows how many video files it holds, or{" "}
        <B>Folder not found</B>. Caramel sorts films and series on its own, so one folder can hold both. How to name them is in{" "}
        <DocLink to="/docs/libraries">Libraries and file names</DocLink>.
      </P>
      <Figure
        src="/img/docs/first-launch-folders.webp"
        phoneSrc="/img/docs/first-launch-folders-phone.webp"
        width={1440}
        height={900}
        alt="Caramel setup, step 2 of 3: Add your media folders, with a list of folders, the number of video files in each and a Browse button."
        caption="Step 2 of 3. Files stay where they are."
      />
      <Callout title="On a Synology NAS">
        Caramel can only open the shared folders you allow. If a folder says <B>Caramel is not allowed to open this folder</B>,{" "}
        <DocLink to="/docs/install/synology" hash="folder-access">
          give Caramel Read only access
        </DocLink>{" "}
        first.
      </Callout>

      <H2 id="scan">3. Scan</H2>
      <P>
        Caramel reads each file, fetches posters and details from TMDB, and shows how many titles it has found so far. When it is done, you
        land on the home page.
      </P>
      <Callout title="Posters without setup">
        Caramel ships with its own TMDB key. To use yours, or to turn TMDB off, open Settings › Metadata.
      </Callout>
      <P>
        Next: <DocLink to="/docs/accounts">add accounts for your family</DocLink>, or{" "}
        <DocLink to="/docs/players">connect Infuse or a Jellyfin app</DocLink>.
      </P>
    </DocsLayout>
  );
}
