import { createFileRoute } from "@tanstack/react-router";
import { Callout, DocLink, DocsLayout, H1, H2, Lead, P, docJsonLd } from "../components/docs/Docs";
import { docPage } from "../lib/docs";
import { seo } from "../lib/seo";

// Kite frame « Docs — What is Caramel ». Checked against README.md (« What
// Caramel does today », « Not there yet »), docs/FEATURES.md and the code of
// alpha: LibraryKind is Movies / Shows only (caramel-core models.rs), the
// Jellyfin API refuses favorites and the WebSocket (Quick Connect works since
// CAR-128)
// (jellyfin/mod.rs). Plex 4 GB and Jellyfin 8 GB: their own requirement pages,
// as on the /alternative pages.

const PATH = "/docs/about";
const page = docPage(PATH);

export const Route = createFileRoute("/docs_/about")({
  head: () => seo({ title: page.title, description: page.description, path: PATH, jsonLd: docJsonLd({ path: PATH }) }),
  component: AboutPage,
});

const toc = [
  { id: "why", label: "Why it exists" },
  { id: "who", label: "Who it is for" },
  { id: "today", label: "What it does today" },
  { id: "not-yet", label: "What it does not do yet" },
];

const AUDIENCE = [
  { title: "A NAS or a Mac at home", text: "You want your films on the TV without turning a small box into a server farm." },
  { title: "4K HDR collectors", text: "UHD Blu-ray rips in Dolby Vision, with Atmos and lossless sound, played as they were made." },
  { title: "A whole household", text: "One account per person, each with their own progress and languages." },
];

const TODAY: { term: string; text: string }[] = [
  {
    term: "Picture",
    text: "Direct Play of the original file. MKV and MP4 repackaged for browsers and TVs without touching the video. Dolby Vision Profile 7 turned into 8.1 and HDR10+ into Dolby Vision 8.1 on the fly.",
  },
  {
    term: "Sound",
    text: "Dolby Digital, Dolby Digital Plus, DTS and TrueHD play in the browser, converted to Opus (7.1 for TrueHD 7.1 and Atmos, 5.1 otherwise). Atmos kept. Lossless tracks passed through untouched.",
  },
  { term: "Subtitles", text: "Embedded SRT, ASS and PGS, external .srt files next to the film, styled subtitles with the film's own fonts." },
  {
    term: "Library",
    text: "Films and series, read from .nfo files and from TMDB out of the box. New files picked up on their own. Collections, categories, search, continue watching.",
  },
  { term: "People", text: "Admin and member accounts, passwords hashed with Argon2, every page and stream behind a sign-in." },
  {
    term: "Apps",
    text: "Web app built in. Infuse, Jellyfin for Android TV and Wholphin tested through the Jellyfin API. Caramel.app in the Mac menu bar.",
  },
];

const NOT_YET = [
  "Films and series only: no music, no photos, no live TV.",
  "Video conversion with an NVIDIA, Intel or AMD chip is experimental: Linux and Windows PCs, the x86-64 Docker image (no AMD driver in the image) and Synology models with an Intel chip, off until you turn it on, and not tried on a real chip yet (on a Mac the video chip encodes).",
  "Linux, Docker and Windows builds are in the betas, not in a stable release yet. The Windows installer is not signed with a Microsoft certificate.",
  "Remote access is not built in: use a reverse proxy or Tailscale.",
  "Subtitle download is in the betas, from SubDL only: Caramel has no OpenSubtitles key yet. No Trakt, no import from Plex or Jellyfin.",
  "In the Jellyfin API: no favorites, no live updates (WebSocket).",
];

function AboutPage() {
  return (
    <DocsLayout path={PATH} toc={toc}>
      <H1>What is Caramel</H1>
      <Lead>
        Caramel is a free, open-source media server written in Rust. It reads the films and series on your disk, adds posters and details,
        and streams them to a browser, to Infuse or to a Jellyfin app on your TV. One small program, no account to create, no ads, no
        telemetry.
      </Lead>

      <H2 id="why">Why it exists</H2>
      <P>
        Plex and Jellyfin are built for a strong machine: Plex says 4 GB of memory is typically enough, Jellyfin recommends at least 8 GB,
        and both hand video work to FFmpeg. On a small NAS, that is a lot.
      </P>
      <P>
        Caramel takes the other road. It keeps the file exactly as it is whenever the player can take it, and does the rest itself, in Rust,
        inside one program: no FFmpeg, no Node.js, no .NET. It uses under 50 MB of memory at rest and runs on a 1 GB Synology DS223j.{" "}
        <DocLink to="/docs/architecture">How Caramel is built</DocLink>.
      </P>

      <H2 id="who">Who it is for</H2>
      <ul className="mt-[22px] grid gap-8 sm:grid-cols-3">
        {AUDIENCE.map((a) => (
          <li key={a.title} className="flex flex-col gap-2 border-t-2 border-ink pt-[18px]">
            <h3 className="text-lg font-extrabold text-ink">{a.title}</h3>
            <p className="text-[15px] leading-[1.6] text-body">{a.text}</p>
          </li>
        ))}
      </ul>

      <H2 id="today">What it does today</H2>
      <dl className="mt-2">
        {TODAY.map((t) => (
          <div key={t.term} className="flex flex-col gap-1 border-b border-line py-3.5 sm:flex-row sm:gap-5">
            <dt className="shrink-0 text-[15px] font-bold text-ink sm:w-[150px]">{t.term}</dt>
            <dd className="min-w-0 flex-1 text-[15px] leading-[1.6] text-text">{t.text}</dd>
          </div>
        ))}
      </dl>
      <P>
        Every format, line by line: <DocLink to="/docs/formats">Formats and codecs</DocLink>. Which apps work:{" "}
        <DocLink to="/docs/players">Players</DocLink>.
      </P>

      <H2 id="not-yet">What it does not do yet</H2>
      <ul className="mt-2">
        {NOT_YET.map((line) => (
          <li key={line} className="flex items-start gap-3 py-2.5">
            <span aria-hidden="true" className="mt-[9px] h-2 w-2 shrink-0 rounded-full bg-dot" />
            <span className="min-w-0 flex-1 text-[15px] leading-[1.6] text-text">{line}</span>
          </li>
        ))}
      </ul>
      <P>
        For remote access today, see <DocLink to="/docs/remote-access">Remote access</DocLink>.
      </P>

      <Callout title="Free, open source, yours">
        MIT licence. The server sends nothing about you anywhere: no telemetry, no crash report. Your library, your accounts and your history
        stay on your machine. It only contacts TMDB for posters and details (you can turn it off), TheIntroDB if you turn it on, and the Mac
        and Windows apps ask caramel.video for new versions (GitHub if the site is down) and download them from GitHub. Settings › About
        lists what your server contacts.
      </Callout>
    </DocsLayout>
  );
}
