import { createFileRoute } from "@tanstack/react-router";
import { B, Questions, Code, CodeBlock, DocLink, DocsLayout, Figure, H1, H2, Lead, P, Step, Steps, docJsonLd } from "../components/docs/Docs";
import { docPage } from "../lib/docs";
import { seo } from "../lib/seo";

// Checked against the scanner (title/year/season/episode parsing, multi-episode
// files, year from the folder), external subtitles (CAR-96, CAR-210, CAR-170, CAR-169), .nfo and search
// (CAR-348: typos, sequel numbers, connectors, joined words, years; CAR-349: names,
// genres and other titles from TMDB).

const PATH = "/docs/libraries";
const page = docPage(PATH);

const faq = [
  {
    question: "Can one folder hold both films and series?",
    answer: "Yes. Caramel tells films and episodes apart from the file names, so one folder can hold both.",
  },
  {
    question: "Do I lose my watch history if I move or rename a film?",
    answer: "No. Films you move or rename keep their watched status and progress.",
  },
  {
    question: "Can I get titles and descriptions in my language?",
    answer:
      "Yes. Choose a language in Settings › Metadata › Language. Caramel asks TMDB again in that language in the background, and keeps English when TMDB has no translation. Your .nfo files are never changed.",
  },
  {
    question: "Can I watch a film's trailer?",
    answer:
      "Yes. Film and series pages show a trailer button when TMDB knows a trailer for the title. It plays from YouTube in a small window, in your metadata language when there is one.",
  },
  {
    question: "Does Caramel use my .nfo files?",
    answer: "Yes. Local .nfo files (the Kodi, Jellyfin and Plex format) always win over TMDB.",
  },
];

export const Route = createFileRoute("/docs_/libraries")({
  head: () => seo({ title: page.title, description: page.description, path: PATH, jsonLd: docJsonLd({ path: PATH, faq }) }),
  component: LibrariesPage,
});

const toc = [
  { id: "add-a-folder", label: "Add a folder later" },
  { id: "name-your-files", label: "Name your files" },
  { id: "subtitle-files", label: "Subtitle files" },
  { id: "language", label: "Language of titles" },
  { id: "trailers", label: "Trailers" },
  { id: "search", label: "Search" },
  { id: "your-own-details", label: "Your own details" },
  { id: "questions", label: "Questions" },
];

function LibrariesPage() {
  return (
    <DocsLayout path={PATH} toc={toc}>
      <H1>Libraries and file names</H1>
      <Lead>Where Caramel looks for your films and series, and how to name them so it finds the right poster.</Lead>

      <H2 id="add-a-folder">Add a folder later</H2>
      <P>
        The first folders are added during the <DocLink to="/docs/first-launch">first launch</DocLink>. To add more:
      </P>
      <Steps>
        <Step n={1} title="Open Settings › Library">
          Click <B>Add Folder</B>.
        </Step>
        <Step n={2} title="Fill in the folder">
          A <B>Label</B>, a <B>Type</B> (<B>Movies</B> or <B>Series</B>) and the <B>Folder Path</B>, typed or picked with <B>Browse…</B>.
        </Step>
      </Steps>
      <Figure
        src="/img/docs/libraries-add-folder.webp"
        width={1440}
        height={1320}
        alt="The Add Media Folder window in Caramel: Label, Type (Movies or Series), Folder Path with a Browse button, and Add Folder."
        caption="Add Media Folder, in Settings › Library."
      />
      <P>
        With <B>Watch folders for changes</B> on, Caramel rescans by itself when files are added or removed. Films you move or rename keep
        their watched status and progress.
      </P>

      <H2 id="name-your-files">Name your files</H2>
      <P>Caramel reads the title, the year, the season and the episode from the folder and file names. These names work:</P>
      <CodeBlock
        label="Examples of file names"
        lines={[
          "Films/Oppenheimer (2023)/Oppenheimer.720p.WEB-DL.mkv",
          "Films/1917 (2019) 1080p.mkv",
          "Series/Severance/Season 01/Severance.S01E02.Half.Loop.1080p.mkv",
          "Series/The Bear (2022)/Season 01/S01E02E03.mkv",
        ]}
      />
      <P>A year in the folder name is used when the file name has none. Several episodes in one file (S01E02E03) are kept together.</P>
      <P>
        A Blu-ray copied as a folder (<Code>Films/Dune (2021)/BDMV/…</Code>) is one film, named by the folder that holds <Code>BDMV</Code>.
        Caramel plays the longest clip of the disc's longest playlist, with the languages the disc gives its tracks. Since 0.6.0-beta.1.
        A film cut over several clips plays as one, since 0.6.0-beta.2; when its clips cannot be joined, the longest plays alone if it holds at least 90 % of the film, otherwise the disc is left out; the scan says so in the server log. Not yet: menus. Add the folder that holds the disc folders to the library, not a BDMV folder itself.
      </P>
      <P>
        The image of a Blu-ray (<Code>Films/Dune (2021).iso</Code>) is one film too, named by its file, since 0.6.0-beta.2. Nothing to mount or
        unpack. The disc must be unprotected: Caramel doesn&apos;t decrypt. Protected discs and DVD images are left out, and the scan says so in
        the server log.
      </P>

      <H2 id="subtitle-files">Subtitle files</H2>
      <P>
        Put .srt, .vtt, .ass or .ssa files next to the film, or in a <Code>Subs/</Code> folder. The language and the forced flag are read from the name:
      </P>
      <CodeBlock label="Examples of subtitle file names" lines={["Oppenheimer.fr.srt", "Oppenheimer.eng.forced.srt", "Perfect Blue.ja.ass"]} />
      <P>
        They show in the web player and, since 0.4.0-beta.2, in Infuse and Jellyfin apps. Since 0.6.0-beta.1, .ass and .ssa files keep their
        styles in the web player; Jellyfin apps get them as plain text. Subtitles inside the MKV need nothing. Every
        subtitle format is listed in <DocLink to="/docs/formats" hash="subtitles">Formats and codecs</DocLink>.
      </P>
      <P>
        No file in your language? Since 0.6.0-beta.1 an admin can open <B>Audio &amp; Subtitles</B> in the web player and pick{" "}
        <B>Find subtitles online…</B>. Caramel asks OpenSubtitles and SubDL, puts the files made for your exact copy first, and saves the
        one you add next to the film, for example as <Code>Oppenheimer.fr.opensubtitles.srt</Code>, so every app lists it. A file already there is never
        replaced. Caramel sends the file&apos;s hash, its TMDB id (with the season and episode numbers) and the languages you picked, plus your
        OpenSubtitles account if you added one. Without an account, OpenSubtitles allows 5 downloads a day; a free one raises it to 10. An
        admin adds it in Settings › Subtitles &amp; Audio, under <B>Online subtitles</B>.
      </P>
      <P>
        In the same place, <B>Add missing subtitles automatically</B> does this for you, in up to five languages: when a new film or episode
        has no subtitles in one of them, Caramel looks for them and saves the best file. It is off by default, leaves the titles you
        already have alone, and shares the same daily limits, so a big batch takes a few days.
      </P>

      <H2 id="language">Titles and descriptions in your language</H2>
      <P>
        Caramel gets titles, descriptions and taglines from TMDB in English by default. To change it, open Settings › Metadata and pick a
        language under <B>Language</B>: English, French, Spanish, German, Italian, Portuguese (Brazil or Portugal), Dutch, Japanese or Arabic.
        The whole library is updated in the background, a title at a time. When TMDB has no translation for a title, Caramel keeps the English
        text. Titles from your .nfo files stay as you wrote them. The setting needs TMDB turned on.
      </P>

      <H2 id="trailers">Trailers</H2>
      <P>
        Film and series pages show a trailer button when TMDB lists a trailer for the title. It opens the trailer in a small window over the
        page, in your metadata language when TMDB has one, else in English. The video plays from YouTube in your browser, so it needs Internet
        access there; nothing is stored on your server. There is no button when TMDB is turned off, when the title is not found on TMDB, or when
        no trailer is listed. Trailer files kept next to your films are not shown yet.
      </P>

      <H2 id="search">Search</H2>
      <P>
        The search button finds films and series by title, by their titles in other countries and languages, by the names of their
        actors and directors, by genre, and by description or tagline, across every library. A word in the title counts more than the
        same word in a name or a description. It forgives what people usually get wrong when typing:
      </P>
      <CodeBlock
        label="Examples of searches"
        lines={[
          "dnue             → Dune",
          "rocky 2          → Rocky II",
          "fast and furious → Fast & Furious",
          "spiderman        → Spider-Man",
          "dune 2021        → the 2021 Dune",
          "spirited away    → Le Voyage de Chihiro",
          "tom hanks        → his films",
        ]}
      />
      <P>
        A typo is corrected only when the words as typed find nothing, and not in the first two letters, except two swapped letters. It is corrected only to a word of 4 letters or more, found in a title, a name or a genre: a typo close to no title finds nothing.
        Infuse and the Jellyfin apps use the same search. Other titles come from TMDB: titles added before 0.5.0-beta.8 get theirs in
        the background after the update.
      </P>

      <H2 id="your-own-details">Your own details and artwork</H2>
      <P>
        Local .nfo files (the Kodi, Jellyfin and Plex format) always win over TMDB. Turn on <B>Use artwork from my folders</B> in Settings ›
        Metadata to use the posters next to your files. Coming from Plex or Jellyfin? Your folders work as they are: see{" "}
        <DocLink to="/alternative/plex">Caramel vs Plex</DocLink> and <DocLink to="/alternative/jellyfin">Caramel vs Jellyfin</DocLink>.
      </P>

      <Questions items={faq} />
    </DocsLayout>
  );
}
