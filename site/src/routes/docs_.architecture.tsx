import { createFileRoute } from "@tanstack/react-router";
import { Callout, Code, DocLink, DocsLayout, H1, H2, Lead, P, Step, Steps, docJsonLd } from "../components/docs/Docs";
import { docPage } from "../lib/docs";
import { seo } from "../lib/seo";

// Kite frame « Docs — How Caramel is built ». Checked against the alpha code:
// Cargo.toml workspace (8 crates) and each crate's lib.rs; caramel-core
// config.rs (port 8096, ./data, CARAMEL_DATA_DIR); packaging/synology/
// build-spk.sh (port 8098); macos_app.rs (Application Support/Caramel);
// lib.rs (/api/v1); jellyfin/mod.rs (JELLYFIN_COMPAT_VERSION 12.4.0);
// auth.rs (HMAC-SHA256); caramel-db (WAL, FTS5, Argon2id); scanner.rs (jwalk +
// rayon, size and date); prewake.rs; playback.rs and routes/hls.rs (H.264
// fallback, 720p or 480p on ARM and NAS; 1080p on a Mac, whose video chip encodes
// through caramel-hwcodec, CAR-171). PlaybackMode::HardwareTranscode exists
// in caramel-streamer but nothing uses it: not described here.
// Background work: caramel-core load_guard.rs (CAR-224): MemAvailable and swap
// rate on Linux only, 64 MB reserve, waits at most 60 s, pauses while a film
// played in the last 30 s, CARAMEL_LOAD_GUARD=off.
// Memory of the lists: caramel-server catalog_cache.rs (CAR-351): Jellyfin app
// lists 15 MiB per 2 GiB of RAM (15 to 120 MiB), CARAMEL_LIST_CACHE_MB (1 to
// 1024); web app lists 10 MiB; emptied after 5 min without use. Settings ›
// Playback › Lists for TV apps (CAR-352): Auto, 64/256/512 MB or 1 GB, saved in
// <data>/.list_cache_mb, the variable wins; "In use now" and Clear.
// Freed memory: caramel-server allocator.rs (CAR-355), static builds (Synology,
// Linux arm64, Docker arm64) only: back after 1 s, at once with 2 GiB of RAM or
// less, CARAMEL_MEMORY_RETURN_MS (0 to 60000). glibc builds (Linux x86_64,
// Docker amd64, CAR-357): 2 malloc arenas, trim above 1 MiB; MALLOC_ARENA_MAX and
// MALLOC_TRIM_THRESHOLD_ win when set.

const PATH = "/docs/architecture";
const page = docPage(PATH);

export const Route = createFileRoute("/docs_/architecture")({
  head: () => seo({ title: page.title, description: page.description, path: PATH, jsonLd: docJsonLd({ path: PATH }) }),
  component: ArchitecturePage,
});

const toc = [
  { id: "big-picture", label: "The big picture" },
  { id: "parts", label: "The parts" },
  { id: "press-play", label: "When you press Play" },
  { id: "add-a-film", label: "When you add a film" },
  { id: "background-work", label: "Background work" },
  { id: "data", label: "Where your data lives" },
];

const CRATES: { name: string; text: string }[] = [
  {
    name: "caramel-server",
    text: "The HTTP server: the Caramel API, the Jellyfin API, the built-in web app, sign-in, and the menu bar on Mac or the notification area on Windows.",
  },
  {
    name: "caramel-streamer",
    text: "Everything that plays: Direct Play, MKV and MP4 to HLS, audio conversion, Dolby Vision, subtitles, preview thumbnails.",
  },
  {
    name: "caramel-scanner",
    text: "Walks the folders in parallel, skips files whose size and date have not changed, reads file names, watches for new files.",
  },
  { name: "caramel-probe", text: "Reads MKV and MP4 headers in Rust: codecs, HDR, Dolby Vision, Atmos, tracks. No ffprobe." },
  { name: "caramel-metadata", text: ".nfo files first, then local posters, then TMDB. Resizes images and keeps them as light JPEG files (logos as WebP)." },
  { name: "caramel-db", text: "SQLite in WAL mode with full-text search, at most 4 connections with a 512 KB cache each, to stay small at rest. Migrations run by themselves at start. Passwords hashed with Argon2id." },
  { name: "caramel-core", text: "Shared types and settings: port, data folder, database path, and the guard that holds background work back." },
  { name: "caramel-macos-menu", text: "The native Mac menu, written in Swift. Empty on other systems." },
];

const DATA: { where: string; path: string; env?: string }[] = [
  { where: "Mac", path: "~/Library/Application Support/Caramel" },
  { where: "Synology", path: "/volume1/@appdata/Caramel" },
  { where: "From source", path: "./data", env: "CARAMEL_DATA_DIR" },
];

function Box({ title, text, dark = false }: { title: string; text: string; dark?: boolean }) {
  return dark ? (
    <li className="flex min-w-0 flex-col gap-1 rounded-[10px] border border-[#3a322d] p-3.5">
      <span className="text-sm font-bold text-[#f0854c]">{title}</span>
      <span className="text-[13px] leading-[1.5] text-[#d9cfc6]">{text}</span>
    </li>
  ) : (
    <li className="flex min-w-0 flex-col gap-0.5 rounded-[12px] border border-line-2 bg-white px-3.5 py-3">
      <span className="text-sm font-bold text-ink">{title}</span>
      <span className="text-xs leading-[1.4] text-muted">{text}</span>
    </li>
  );
}

function Wire({ label }: { label: string }) {
  return (
    <div aria-hidden="true" className="flex items-center gap-2.5 py-2.5 pl-[18px]">
      <span className="h-7 w-0.5 shrink-0 bg-[#d9cfc6]" />
      <span className="font-mono text-xs text-muted">{label}</span>
    </div>
  );
}

/** The diagram of Kite's « Schéma » (diagram): players, the binary and its parts, what it reads. */
function Diagram() {
  return (
    <figure className="mt-[22px]">
      <div className="rounded-[18px] border border-line-2 bg-soft p-4 sm:p-[22px]">
        <p className="font-mono text-[11px] font-semibold tracking-[0.8px] text-muted uppercase">Your players</p>
        <ul className="mt-2.5 grid grid-cols-1 gap-2.5 min-[420px]:grid-cols-2 sm:grid-cols-4">
          <Box title="Web browser" text="The built-in web app" />
          <Box title="Infuse" text="Apple TV, iPhone, Mac" />
          <Box title="Jellyfin apps" text="Android TV, Wholphin, Swiftfin…" />
          <Box title="Kodi" text="Jellyfin add-on" />
        </ul>
        <Wire label="HTTP · port 8096 (8098 on Synology)" />
        <div className="flex flex-col gap-3.5 rounded-[14px] bg-ink p-4 sm:p-5">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <p className="text-base font-extrabold text-cream">caramel · one binary</p>
            <p className="font-mono text-[11px] text-[#b3a79e]">Rust · Tokio · Axum</p>
          </div>
          <ul className="grid grid-cols-1 gap-2.5 sm:grid-cols-3">
            {[
              { t: "Web app", s: "React, built into the binary" },
              { t: "Caramel API", s: "/api/v1" },
              { t: "Jellyfin API", s: "answers as Jellyfin 12.4.0" },
            ].map((d) => (
              <li key={d.t} className="flex flex-col gap-0.5 rounded-[10px] bg-[#2a2420] px-3.5 py-3">
                <span className="text-sm font-bold text-cream">{d.t}</span>
                <span className="font-mono text-[11px] leading-[1.5] text-[#b3a79e]">{d.s}</span>
              </li>
            ))}
          </ul>
          <p className="font-mono text-[11px] leading-[1.5] text-[#a89b92]">
            Every page, call and stream needs a signed-in account · sessions signed with HMAC-SHA256
          </p>
          <ul className="grid grid-cols-1 gap-2.5 sm:grid-cols-2">
            <Box dark title="Scanner + probe" text="Walks your folders and reads MKV and MP4 headers itself." />
            <Box dark title="Metadata" text=".nfo files, local artwork, then TMDB. Images resized and cached." />
            <Box dark title="Streamer" text="Direct Play, HLS remux, Opus audio, Dolby Vision rewrite, subtitles." />
            <Box dark title="Database" text="SQLite with full-text search, in one file." />
          </ul>
        </div>
        <Wire label="reads" />
        <ul className="grid grid-cols-1 gap-2.5 min-[420px]:grid-cols-3">
          <Box title="Your folders" text="Films and series, read only" />
          <Box title="Data folder" text="Database, image cache, log" />
          <Box title="TMDB" text="Optional, can be turned off" />
        </ul>
      </div>
      <figcaption className="mt-2.5 text-[13px] text-muted">
        Players talk to one program over HTTP. Inside it, three entry points share the same library, streamer and database.
      </figcaption>
    </figure>
  );
}

function ArchitecturePage() {
  return (
    <DocsLayout path={PATH} toc={toc}>
      <H1>How Caramel is built</H1>
      <Lead>
        Caramel is one program written in Rust. The web app, the database and every codec it uses live inside it. It starts no FFmpeg process
        and needs no Node.js, no .NET and no Docker.
      </Lead>

      <H2 id="big-picture">The big picture</H2>
      <Diagram />

      <H2 id="parts">The parts</H2>
      <P>The code is a Rust workspace of eight crates. The server crate ties the others together into the one binary.</P>
      <dl className="mt-2">
        {CRATES.map((c) => (
          <div key={c.name} className="flex flex-col gap-1 border-b border-line py-3.5 sm:flex-row sm:gap-5">
            <dt className="shrink-0 font-mono text-[13px] leading-[1.7] font-semibold text-caramel-text sm:w-[170px]">{c.name}</dt>
            <dd className="min-w-0 flex-1 text-[15px] leading-[1.6] text-text">{c.text}</dd>
          </div>
        ))}
      </dl>

      <H2 id="press-play">When you press Play</H2>
      <P>Caramel picks the lightest way that works on your player, in this order.</P>
      <Steps>
        <Step n={1} title="Direct Play">
          The player can open the file as it is. Caramel sends the bytes straight from the disk, with seeking. Nothing is converted, lossless
          sound included.
        </Step>
        <Step n={2} title="Repackaged (HLS)">
          The container or the sound is the problem. Caramel copies the video into small HLS segments without re-encoding it. Dolby Digital,
          DTS and TrueHD become Opus 5.1 when the browser can't play them. Dolby Vision Profile 7 becomes 8.1, and HDR10+ becomes Dolby Vision
          8.1, when the player asks for it. While the player downloads one segment, Caramel prepares the next one, and keeps a segment in
          memory only until the player has it.
        </Step>
        <Step n={3} title="Converted">
          The player can't decode the video at all, like an MPEG-2 DVD in a browser, or HEVC on a TV app that says it has no HEVC. Caramel converts it to H.264 in Rust, up to 720p, or 480p on a NAS. On a Mac the video chip does the encoding, and films up to 1080p stay in 1080p. An HDR film comes out in SDR, with its colours kept.
        </Step>
      </Steps>
      <P>
        What each player gets, format by format: <DocLink to="/docs/formats">Formats and codecs</DocLink>.
      </P>

      <H2 id="add-a-film">When you add a film</H2>
      <P>
        The scanner walks the folder, reads the header of each new file (it skips the video itself, so even a large remux takes a moment), and
        works out the title and year from the file name. Metadata comes from a .nfo file next to the film if there is one, then from TMDB.
        Everything lands in the database. A watcher notices new or removed files and scans again on its own. How to name files:{" "}
        <DocLink to="/docs/libraries">Libraries and file names</DocLink>.
      </P>
      <P>
        On a NAS, browsing the library never opens your film files, so their drives can stay asleep. Opening a film's page wakes them, so they
        are spinning by the time you press Play.
      </P>

      <H2 id="background-work">Background work never gets in the way of a film</H2>
      <P>
        Scanning, fetching details from TMDB and making preview thumbnails run in the background. Before each piece of that work, Caramel
        checks the machine first.
      </P>
      <Steps>
        <Step n={1} title="Enough memory?">
          On Linux (a NAS, Docker, a Linux install), Caramel reads how much memory the system can still give without swapping, and whether it
          is swapping right now. If not, the task waits and checks again, for at most a minute, so a small machine still finishes its scan,
          only more slowly.
        </Step>
        <Step n={2} title="Is someone watching?">
          While a film plays, on any system, background tasks pause between two pieces of work, so the disk and the processor go to the film
          first. When memory is short, Caramel also stops preparing the next HLS segment in advance, so playback itself does not push the NAS
          into swap.
        </Step>
      </Steps>
      <P>
        On a 1 GB NAS like the Synology DS223j, this is what keeps a scan from making a film stutter. The guard can be turned off with{" "}
        <Code>CARAMEL_LOAD_GUARD=off</Code>.
      </P>
      <P>
        Lists of titles are kept in memory while the library does not change, and given back after five minutes without use. The lists the
        Jellyfin apps ask for get 15 MB of memory per 2 GB of RAM, from 15 MB on a 1 GB NAS to 120 MB. On a 1 GB NAS, past about 5,000
        films they no longer fit and are read again for each request, which is slower. An admin can pick another amount in Settings ›
        Playback › Lists for TV apps (Auto, 64 MB, 256 MB, 512 MB or 1 GB), see how much the lists hold right now, and clear them: nothing is
        lost, each list is only read again the next time an app asks for it. On a server you start yourself, <Code>CARAMEL_LIST_CACHE_MB</Code>{" "}
        (1 to 1024) sets the amount instead, and Settings then shows it locked.
      </P>
      <P>
        Memory freed after a film goes back to the system after about one second on the static Synology package (not the video chip
        build), Linux arm64 and Docker arm64, and sooner on a machine with 2 GB of RAM or less, so a small NAS gets its memory back as soon as playback stops. Set another delay in
        milliseconds with <Code>CARAMEL_MEMORY_RETURN_MS</Code> (0 to 60000).
      </P>
      <P>
        The Mac app does the same: one minute after four players stop, it is back to about 40 MB, where macOS's own allocator kept around
        200 MB. It also gives back what a library scan freed, so an idle server with 3 000 titles holds about 65 MB instead of 95 MB.
      </P>
      <P>
        The Linux x86_64 download and the Docker image for PCs give it back too: Caramel keeps the system allocator to 2 memory pools and
        returns free memory above 1 MB. <Code>MALLOC_ARENA_MAX</Code> and <Code>MALLOC_TRIM_THRESHOLD_</Code>, when you set them, win.
      </P>

      <H2 id="data">Where your data lives</H2>
      <dl className="mt-2">
        {DATA.map((d) => (
          <div key={d.where} className="flex flex-col gap-1 border-b border-line py-3.5 sm:flex-row sm:gap-5">
            <dt className="shrink-0 text-[15px] font-bold text-ink sm:w-[150px]">{d.where}</dt>
            <dd className="min-w-0 flex-1 text-[15px] leading-[1.6] text-text">
              <Code>{d.path}</Code>
              {d.env && (
                <>
                  , or the folder in <Code>{d.env}</Code>
                </>
              )}
            </dd>
          </div>
        ))}
      </dl>
      <P>It holds the database (caramel.db), the image cache and the log. Your film folders only need read access.</P>

      <Callout title="Checked against the real thing">
        Every Jellyfin route Caramel answers is compared in CI with a real Jellyfin 12.4 server: same status codes, same fields.
      </Callout>
    </DocsLayout>
  );
}
