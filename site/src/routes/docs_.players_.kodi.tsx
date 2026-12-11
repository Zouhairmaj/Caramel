import { createFileRoute } from "@tanstack/react-router";
import { Callout, Definitions, DocLink, DocsLayout, H1, H2, H3, Lead, P, docJsonLd } from "../components/docs/Docs";
import { docPage } from "../lib/docs";
import { seo } from "../lib/seo";

// From /mnt/project-files/jellyfin-compat/kodi-addons.md (code of the two
// add-ons read on 10/12) and PR #204 (JellyCon play without a token, CAR-216),
// merged in alpha after 0.4.0-beta.2. Nothing was tested in Kodi itself.

const PATH = "/docs/players/kodi";
const page = docPage(PATH);

export const Route = createFileRoute("/docs_/players_/kodi")({
  head: () => seo({ title: page.title, description: page.description, path: PATH, jsonLd: docJsonLd({ path: PATH }) }),
  component: KodiPage,
});

const toc = [
  { id: "jellycon", label: "JellyCon" },
  { id: "jellyfin-for-kodi", label: "Jellyfin for Kodi" },
  { id: "differences", label: "Differences" },
];

function KodiPage() {
  return (
    <DocsLayout path={PATH} toc={toc}>
      <H1>Kodi</H1>
      <Lead>Two add-ons connect Kodi to a Jellyfin server. Both should work with Caramel, with a few differences.</Lead>
      <P>
        Nobody has watched a film in Kodi with Caramel yet. This page comes from reading the code of the two add-ons and of Caramel. The
        other apps are in <DocLink to="/docs/players">Players</DocLink>.
      </P>

      <H2 id="jellycon">JellyCon</H2>
      <P>
        Browses Caramel live, without copying the library into Kodi: menus, Continue Watching, Next Up, latest additions, seasons and
        episodes, progress.
      </P>
      <Callout title="Needs a newer Caramel" warn>
        JellyCon starts videos without a sign-in token. Caramel accepts this from the release after 0.4.0-beta.2; with earlier versions the
        video doesn't start.
      </Callout>

      <H2 id="jellyfin-for-kodi">Jellyfin for Kodi</H2>
      <P>
        Copies the library into Kodi's own database, so films and series appear in Kodi's menus. It plays the original file, without
        conversion, and sends progress and watched marks back to Caramel.
      </P>
      <H3 id="differences">What is different from Jellyfin</H3>
      <Definitions
        items={[
          {
            term: "New films",
            text: "Appear after you run Update libraries in the add-on. Caramel doesn't have the Kodi Sync Queue plugin, and the add-on says so once.",
          },
          { term: "Watched elsewhere", text: "A film marked watched in the web app or Infuse shows as watched in Kodi after the same update." },
          { term: "Box sets, music", text: "These lists stay empty in Kodi: Caramel doesn't offer them to Jellyfin apps." },
          {
            term: "Native mode",
            text: "Kodi opens the file by its path on the server. You need an SMB share and a path replacement, as with Jellyfin.",
          },
        ]}
      />
    </DocsLayout>
  );
}
