// Content of the comparison pages /alternative and /alternative/{plex,jellyfin,emby}
// (CAR-215), drawn first in Kite (page « Site caramel.video », section 5).
// Every cell about another server comes from that server's own pages, checked on
// 10 December 2026 and listed under each table. Caramel's cells follow
// docs/FEATURES.md. When a price or a feature changes, update the cell, its source
// and COMPARED_ON together.

export const COMPARED_ON = "2026-12-10";
export const COMPARED_LABEL = "December 2026";

export interface Source {
  label: string;
  url: string;
}

export interface Row {
  label: string;
  /** Caramel's cell. A leading verdict ("Yes.", "Not yet.") is shown in bold. */
  caramel: string;
  other: string;
}

export interface FaqItem {
  question: string;
  answer: string;
}

export interface Competitor {
  slug: "plex" | "jellyfin" | "emby";
  name: string;
  title: string;
  description: string;
  /** H1, split so the second part is shown in orange. */
  h1: [string, string];
  intro: string;
  /** Short line for the /alternative cards. */
  card: { title: string; text: string };
  fitLead: string;
  pickCaramel: string[];
  stay: string[];
  tableLead: string;
  /** Last sentence of the lead of the measured section. */
  benchLead: string;
  groups: { title: string; rows: Row[] }[];
  sources: Source[];
  sourcesNote: string;
  switchTitle: string;
  steps: { title: string; text: string; link?: { label: string; to: string } }[];
  faqTitle: string;
  faq: FaqItem[];
  /** Section with the player apps (the Jellyfin page only). */
  showPlayers?: boolean;
}

const INSTALL_STEP = {
  title: "Install Caramel",
  text: "Follow the install guide for your Mac or your Synology NAS.",
  link: { label: "Open the install guide", to: "/docs/install" },
};

const NOT_YET_HISTORY = "Not yet. Caramel starts with a fresh history.";

// Side-by-side measurements (CAR-263, CAR-297), drawn in Kite (page "Site caramel.video",
// section 7). One server ran at a time on the same iMac. When the benchmark is run
// again, change the numbers, versions and dates here only: the charts, the table rows,
// the conditions and the sentences that quote a number (through bench()) read BENCH. Sentences that
// name a winner or a tie in words ("they are level") must be reread after a new run.

export type Server = "caramel" | "plex" | "jellyfin" | "emby";

export interface Metric {
  key: "memRest" | "memPlay" | "scan" | "memScan" | "startup" | "size" | "open" | "jump";
  title: string;
  /** Title of the table row, when it differs from the chart's. */
  rowLabel?: string;
  unit: string;
  values: Record<Server, number>;
  /** How a value is written in a chart, e.g. 3.5 → "3.5 s". */
  format: (v: number) => string;
}

const mb = (v: number) => `${v} MB`;
const ms = (v: number) => `${v} ms`;

export const BENCH = {
  measuredOn: "2026-12",
  measuredLabel: "in December 2026",
  machine: "an iMac M1 with 16 GB of memory (macOS 27.0.1)",
  versions: { caramel: "Caramel 0.4.0", plex: "Plex Media Server 1.43.6", jellyfin: "Jellyfin 12.4", emby: "Emby Server 4.10.3" } satisfies Record<Server, string>,
  method:
    "One server running at a time, online metadata and thumbnails turned off. Playback was measured warm: each server read the files once before the clock started. Memory includes helper processes such as FFmpeg. Installed size is the Apple Silicon build.",
  metrics: [
    { key: "memRest", title: "Memory at rest", unit: "MB", values: { caramel: 52, plex: 143, jellyfin: 332, emby: 296 }, format: mb },
    {
      key: "memPlay",
      title: "Memory while playing a remux",
      rowLabel: "Memory while playing a 90 Mb/s remux",
      unit: "MB",
      values: { caramel: 60, plex: 156, jellyfin: 347, emby: 272 },
      format: mb,
    },
    { key: "scan", title: "Scanning 3,000 titles", unit: "s", values: { caramel: 3.5, plex: 304, jellyfin: 165, emby: 168 }, format: (v: number) => `${v} s` },
    { key: "memScan", title: "Peak memory while scanning", unit: "MB", values: { caramel: 66, plex: 386, jellyfin: 479, emby: 305 }, format: mb },
    { key: "startup", title: "Start-up", unit: "s", values: { caramel: 0.15, plex: 0.35, jellyfin: 5.8, emby: 1.9 }, format: (v: number) => `${v} s` },
    { key: "size", title: "Installed size", unit: "MB", values: { caramel: 32.6, plex: 312, jellyfin: 355, emby: 312 }, format: mb },
    {
      key: "open",
      title: "First image of a remux",
      rowLabel: "First image of a 90 Mb/s remux",
      unit: "ms",
      values: { caramel: 44, plex: 44, jellyfin: 160, emby: 109 },
      format: ms,
    },
    {
      key: "jump",
      title: "Jumping one hour ahead",
      rowLabel: "Jumping one hour ahead in a 74 Mb/s remux",
      unit: "ms",
      values: { caramel: 127, plex: 126, jellyfin: 242, emby: 262 },
      format: ms,
    },
  ] satisfies Metric[] as Metric[],
};

export const SERVER_NAMES: Record<Server, string> = { caramel: "Caramel", plex: "Plex", jellyfin: "Jellyfin", emby: "Emby" };

function metric(key: Metric["key"]): Metric {
  const m: Metric | undefined = BENCH.metrics.find((x) => x.key === key);
  if (!m) throw new Error(`unknown benchmark metric ${key}`);
  return m;
}

/** One measured value as written in a sentence, e.g. bench("scan", "plex") → "304 s". */
export function bench(key: Metric["key"], server: Server): string {
  const m = metric(key);
  return m.format(m.values[server]);
}

export const COMPETITORS: Competitor[] = [
  {
    slug: "plex",
    name: "Plex",
    title: "The lightweight Plex alternative: Caramel vs Plex",
    description:
      "Caramel is a free, open-source Plex alternative: no Plex account, no subscription, Dolby Vision and Atmos intact, under 50 MB of RAM at rest.",
    h1: ["The lightweight ", "Plex alternative."],
    intro:
      "Caramel is a free, open-source media server for films and shows. It needs no Plex account and no subscription, and plays Dolby Vision, HDR10+ and Atmos files as they were made.",
    card: {
      title: "The lightweight Plex alternative",
      text: "No Plex account and no subscription. Plex keeps music, photos, live TV and hardware transcoding.",
    },
    fitLead: "Both play your films. They are built for different people, and Plex does things Caramel does not.",
    pickCaramel: [
      "You watch films and shows, and care most about picture and sound.",
      "You don't want a cloud account, a subscription or usage data leaving your server.",
      `Your server is a small NAS or an old computer. On the same iMac, Caramel scanned 3,000 titles in ${bench("scan", "caramel")}, Plex in ${bench("scan", "plex")}.`,
      "Your TV shows Dolby Vision but stumbles on Blu-ray profile 7 or HDR10+ files.",
    ],
    stay: [
      "You also want music, photos or live TV in the same place.",
      "You need hardware transcoding for several people watching at once.",
      "You want watching away from home set up for you, and accept paying for it.",
      "Your family watches on a TV where Caramel has no working app yet, such as an LG TV.",
    ],
    tableLead: "Checked against Plex's own support pages, then measured side by side on one Mac, in December 2026. Where Plex is ahead, it says so.",
    benchLead: "Where Plex is ahead, the chart shows it.",
    groups: [
      {
        title: "Price and account",
        rows: [
          { label: "Price", caramel: "Free. No paid tier.", other: "Free at home. Plex Pass: $6.99 a month, $69.99 a year or $749.99 once." },
          { label: "Account", caramel: "Accounts live on your server.", other: "A Plex account is required." },
          { label: "Source code", caramel: "Open source, MIT licence.", other: "Closed source." },
          {
            label: "Watching away from home",
            caramel: "Not built in yet. Use a reverse proxy or Tailscale Funnel.",
            other: "Built in. Paid since April 2025: Plex Pass or Remote Watch Pass ($2.99 a month).",
          },
        ],
      },
      {
        title: "Picture",
        rows: [
          { label: "Video sent untouched", caramel: "Yes. Rewrapped for your device in Rust, without FFmpeg.", other: "Yes. Direct Play and Direct Stream." },
          { label: "Dolby Vision profile 7 to 8.1", caramel: "Yes, on the fly, so Android TV and Fire TV show it.", other: "No. Asked for on the Plex forum since 2024." },
          { label: "HDR10+ on a Dolby Vision TV", caramel: "Yes, in Jellyfin for Android TV and Wholphin, on Dolby Vision TVs without HDR10+ such as Sony.", other: "No. Falls back to HDR10." },
          { label: "Hardware transcoding", caramel: "On a Mac (Apple video chip). Experimental on Linux and Windows (NVIDIA, Intel or AMD chip), Docker (NVIDIA or Intel) and Synology (Intel). Elsewhere, software conversion to H.264, up to 720p.", other: "Yes, with Plex Pass." },
          { label: "HDR to SDR", caramel: "Yes, when Caramel converts a film for the web app or a Jellyfin app, in software.", other: "Yes, with Plex Pass." },
        ],
      },
      {
        title: "Sound",
        rows: [
          { label: "Dolby, DTS and TrueHD in a browser", caramel: "Yes. Converted to Opus 5.1, picture untouched.", other: "Yes. The server transcodes the audio." },
          { label: "Lossless audio to your amplifier", caramel: "Yes. TrueHD Atmos and DTS-HD MA sent as they are.", other: "Yes, in players that support it." },
          { label: "Night mode, clearer voices", caramel: "Yes, free. Pick the Night mode audio track and Caramel converts the sound.", other: "Boost Dialog, with Plex Pass. The audio is transcoded." },
        ],
      },
      {
        title: "Subtitles and extras",
        rows: [
          { label: "Blu-ray (PGS) and styled (ASS) subtitles", caramel: "Yes. Drawn by the web player, video untouched.", other: "Yes. Often burned in, which transcodes the video." },
          { label: "Skip intro and credits", caramel: "Yes, free, from the file's chapters or TheIntroDB.", other: "Yes, with Plex Pass." },
          { label: "Offline downloads", caramel: "Not yet.", other: "Yes, with Plex Pass." },
        ],
      },
      {
        title: "Library",
        rows: [
          { label: "Films and shows", caramel: "Yes.", other: "Yes." },
          { label: "Music and photos", caramel: "No.", other: "Yes." },
          { label: "Live TV and recording", caramel: "No.", other: "Watch free. Recording needs Plex Pass." },
        ],
      },
      {
        title: "Running it",
        rows: [
          { label: "Memory", caramel: "Under 50 MB at rest: Caramel's budget. A DS223j measured under 30 MB.", other: "“4GB of RAM is typically more than sufficient”, says Plex." },
          { label: "Synology NAS", caramel: "Yes. Own package source, ARMv8 and x86_64.", other: "Yes. Official package." },
          { label: "Mac, Windows, Linux", caramel: "Mac app. Windows, Linux and Docker in beta.", other: "All three." },
          { label: "TV and phone apps", caramel: "Infuse and Jellyfin apps. No Caramel app yet.", other: "Plex apps on almost every device." },
        ],
      },
    ],
    sources: [
      { label: "Plex Pass feature overview", url: "https://support.plex.tv/articles/201751006-plex-pass-feature-overview/" },
      { label: "Plex Media Server requirements", url: "https://support.plex.tv/articles/200375666-plex-media-server-requirements/" },
      { label: "HDR to SDR tone mapping", url: "https://support.plex.tv/articles/hdr-to-sdr-tone-mapping/" },
      { label: "New lifetime Plex Pass pricing", url: "https://forums.plex.tv/t/new-lifetime-plex-pass-pricing/938910" },
      { label: "Boost Dialog & Normalize Loudness", url: "https://forums.plex.tv/t/audio-enhancements-boost-dialog-normalize-loudness/942925" },
      { label: "Important 2025 Plex updates", url: "https://plex.tv/blog/important-2025-plex-updates/" },
      { label: "Remote Watch Pass price (Android Authority)", url: "https://www.androidauthority.com/plex-remote-watch-pass-price-increase-3663060/" },
      { label: "Plex forum: profile 7 to 8 request", url: "https://forums.plex.tv/t/please-add-a-dv-p7-p8-conversion-feature-in-android-tv-app/878575" },
    ],
    sourcesNote: "Prices in US dollars.",
    switchTitle: "Try it next to Plex.",
    steps: [
      INSTALL_STEP,
      {
        title: "Point it at the same folders",
        text: "Pick the film and show folders Plex already uses. Caramel reads your .nfo files and local artwork first. Your Plex watch history isn't copied over yet.",
      },
      {
        title: "Watch on your TV",
        text: "Open Caramel in a browser, or add it as a Jellyfin server in Infuse, Jellyfin for Android TV or Wholphin.",
      },
    ],
    faqTitle: "Questions about leaving Plex.",
    faq: [
      {
        question: "Is Caramel a good alternative to Plex?",
        answer:
          "For films and shows at home, yes. It is free, needs no Plex account and plays Dolby Vision and Atmos files without converting them. It doesn't do music, photos or live TV.",
      },
      {
        question: "Can I keep Plex while I try Caramel?",
        answer: "Yes. Both can read the same folders at the same time. Caramel doesn't rename, move or write into your media.",
      },
      {
        question: "Do Plex apps work with Caramel?",
        answer: "No. Caramel speaks the Jellyfin API, so you use Infuse or a Jellyfin app on your TV, or the web app in any browser.",
      },
      {
        question: "Can I watch away from home without paying?",
        answer:
          "Yes, but it isn't built in yet. Every page and stream needs a signed-in user, so you can put Caramel behind a reverse proxy or Tailscale Funnel.",
      },
      {
        question: "Why does Caramel use so little memory?",
        answer: `It is one program written in Rust. It reads video files itself instead of calling FFmpeg, and keeps no background services running. On the same iMac it used ${bench("memRest", "caramel")} at rest against ${bench("memRest", "plex")} for Plex, and ${bench("memPlay", "caramel")} against ${bench("memPlay", "plex")} while playing a 90 Mb/s remux.`,
      },
      {
        question: "Is Caramel faster than Plex?",
        answer:
          `At scanning and starting, yes: on the same iMac, Caramel scanned 3,000 titles in ${bench("scan", "caramel")} where Plex took ${bench("scan", "plex")}, and started in ${bench("startup", "caramel")} against ${bench("startup", "plex")}. Playing a film, they are close: both showed the first image of a 90 Mb/s remux in ${bench("open", "caramel")}, and Plex jumped one hour ahead in ${bench("jump", "plex")} against ${bench("jump", "caramel")}.`,
      },
    ],
  },
  {
    slug: "jellyfin",
    name: "Jellyfin",
    title: "A lighter Jellyfin alternative: Caramel vs Jellyfin",
    description:
      "Caramel works with Infuse and Jellyfin apps through the Jellyfin API, in one Rust program without FFmpeg. What it does better, and what Jellyfin does.",
    h1: ["A lighter ", "Jellyfin alternative."],
    intro:
      "Caramel speaks the Jellyfin API, so Infuse, Jellyfin for Android TV and Wholphin connect to it as they do to Jellyfin. Underneath is one Rust program with no FFmpeg.",
    card: {
      title: "A lighter Jellyfin alternative",
      text: "The same apps through the Jellyfin API, on a much smaller server. Jellyfin keeps plugins, music and free hardware transcoding.",
    },
    fitLead: "Jellyfin does far more than Caramel. Caramel does less, on smaller machines, with more care for the picture.",
    pickCaramel: [
      `Your server is a small NAS where Jellyfin feels slow. On the same iMac, Caramel started in ${bench("startup", "caramel")}, Jellyfin in ${bench("startup", "jellyfin")}.`,
      "You want a Synology package, not a Docker container.",
      "Your TV shows Dolby Vision but stumbles on Blu-ray profile 7 or HDR10+ files.",
      "You want intro skipping built in, without installing a plugin.",
    ],
    stay: [
      "You also keep music, books, photos or live TV in it.",
      "You need hardware transcoding, which Jellyfin gives you for free.",
      "You rely on plugins, or on SyncPlay to watch together.",
      "You watch on an LG TV: the Jellyfin app there doesn't work with Caramel yet.",
    ],
    tableLead: "Checked against Jellyfin's documentation, then measured side by side on one Mac, in December 2026. Where Jellyfin is ahead, it says so.",
    benchLead: "Transcoding, where Jellyfin can use the graphics chip, was not measured.",
    groups: [
      {
        title: "The project",
        rows: [
          { label: "Price", caramel: "Free. No paid tier.", other: "Free. No paid tier." },
          { label: "Source code", caramel: "Open source, MIT licence.", other: "Open source, GPL-2.0." },
          { label: "Built with", caramel: "One Rust program. Reads and rewraps video itself.", other: "C# on .NET, with its own build of FFmpeg." },
          { label: "Watching away from home", caramel: "Not built in yet. Use a reverse proxy or Tailscale Funnel.", other: "Not built in. Use a reverse proxy or a VPN." },
        ],
      },
      {
        title: "Picture",
        rows: [
          { label: "Video sent untouched", caramel: "Yes. Rewrapped for your device in Rust.", other: "Yes. FFmpeg rewraps it when needed." },
          { label: "Dolby Vision profile 7 to 8.1", caramel: "Yes, on the fly, so Android TV and Fire TV show it.", other: "No profile conversion." },
          { label: "HDR10+ on a Dolby Vision TV", caramel: "Yes, in Jellyfin for Android TV and Wholphin, on Dolby Vision TVs without HDR10+ such as Sony.", other: "No. Falls back to HDR10." },
          { label: "Hardware transcoding", caramel: "On a Mac (Apple video chip). Experimental on Linux and Windows (NVIDIA, Intel or AMD chip), Docker (NVIDIA or Intel) and Synology (Intel). Elsewhere, software conversion to H.264, up to 720p.", other: "Yes, free: Intel, NVIDIA, AMD, Apple and Rockchip." },
          { label: "HDR to SDR", caramel: "Yes, when Caramel converts a film for the web app or a Jellyfin app, in software.", other: "Yes, free." },
        ],
      },
      {
        title: "Sound",
        rows: [
          { label: "Dolby, DTS and TrueHD in a browser", caramel: "Yes. Converted to Opus 5.1 in Rust, picture untouched.", other: "Yes. FFmpeg transcodes the audio." },
          { label: "Night mode, clearer voices", caramel: "Yes, for every codec. Pick the Night mode audio track and Caramel converts the sound.", other: "A downmix option, used when it transcodes." },
        ],
      },
      {
        title: "Extras",
        rows: [
          { label: "Skip intro and credits", caramel: "Yes, built in. From the file's chapters or TheIntroDB, no analysis.", other: "With a plugin: the official Chapter Segments Provider reads chapters, Intro Skipper analyses the audio." },
          { label: "Previews when seeking", caramel: "Yes. Made on demand, HDR kept readable.", other: "Yes. Made ahead by a scheduled task." },
          { label: "Watch together", caramel: "No.", other: "Yes, SyncPlay." },
          { label: "Plugins", caramel: "No.", other: "Yes." },
        ],
      },
      {
        title: "Library",
        rows: [
          { label: "Films and shows", caramel: "Yes.", other: "Yes." },
          { label: "Music, books, photos", caramel: "No.", other: "Yes." },
          { label: "Live TV and recording", caramel: "No.", other: "Yes, free." },
        ],
      },
      {
        title: "Running it",
        rows: [
          { label: "Memory", caramel: "Under 50 MB at rest: Caramel's budget. A DS223j measured under 30 MB.", other: "“At least 8GB is recommended for the average deployment”, says Jellyfin." },
          { label: "Scanning a library", caramel: "Reads file headers itself, in Rust.", other: "Runs ffprobe on each file." },
          { label: "Synology NAS", caramel: "Yes. Own package source, no Docker.", other: "Through Docker, per Jellyfin's guide." },
          { label: "Mac, Windows, Linux", caramel: "Mac app. Windows, Linux and Docker in beta.", other: "All three, plus Docker." },
          { label: "TV and phone apps", caramel: "The same Jellyfin apps, and Infuse.", other: "Jellyfin apps on most devices, and Infuse." },
        ],
      },
    ],
    sources: [
      { label: "Hardware selection", url: "https://jellyfin.org/docs/general/administration/hardware-selection" },
      { label: "Hardware acceleration", url: "https://jellyfin.org/docs/general/post-install/transcoding/hardware-acceleration/" },
      { label: "Synology install guide", url: "https://jellyfin.org/docs/general/installation/advanced/synology/" },
      { label: "Audio downmix", url: "https://jellyfin.org/docs/general/post-install/transcoding/downmix" },
      { label: "Media segments (Chapter Segments Provider)", url: "https://jellyfin.org/docs/general/server/metadata/media-segments" },
      { label: "Intro Skipper plugin", url: "https://github.com/intro-skipper/intro-skipper" },
      { label: "Dolby Vision profiles in Jellyfin (JellyWatch)", url: "https://www.jellywatch.app/blog/jellyfin-dolby-vision-profiles-explained-5-7-8-direct-play-2026" },
    ],
    sourcesNote: "",
    switchTitle: "Keep your apps, change the server.",
    steps: [
      INSTALL_STEP,
      {
        title: "Point it at the same folders",
        text: "Pick the film and show folders Jellyfin already uses. Your .nfo files and local artwork are read first.",
      },
      {
        title: "Add a server in your app",
        text: "In Infuse or your Jellyfin app, add a Jellyfin server with Caramel's address and sign in with your Caramel account.",
      },
    ],
    faqTitle: "Questions from Jellyfin users.",
    faq: [
      {
        question: "Is Caramel a fork of Jellyfin?",
        answer: "No. It is written from scratch in Rust. It answers the same API calls, so Jellyfin apps can talk to it.",
      },
      {
        question: "Which Jellyfin apps work with Caramel?",
        answer:
          "Infuse, Jellyfin for Android TV and Wholphin are tested. Swiftfin, Findroid, Streamyfin and Kodi (JellyCon or Jellyfin for Kodi) should work. The Jellyfin app for LG TVs doesn't work yet.",
      },
      {
        question: "Can I run Caramel and Jellyfin side by side?",
        answer: "Yes. Point both at the same folders. Caramel doesn't rename, move or write into your media.",
      },
      { question: "Is my watch history copied from Jellyfin?", answer: NOT_YET_HISTORY },
      { question: "Does Caramel support Jellyfin plugins?", answer: "No. What plugins often add, like skipping intros, is built in." },
      {
        question: "How much lighter than Jellyfin is it?",
        answer:
          `On the same iMac, Caramel used ${bench("memRest", "caramel")} of memory at rest against ${bench("memRest", "jellyfin")} for Jellyfin, scanned 3,000 titles in ${bench("scan", "caramel")} against ${bench("scan", "jellyfin")} and started in ${bench("startup", "caramel")} against ${bench("startup", "jellyfin")}. Transcoding, where Jellyfin can use the graphics chip, was not measured.`,
      },
    ],
    showPlayers: true,
  },
  {
    slug: "emby",
    name: "Emby",
    title: "A free Emby alternative: Caramel vs Emby",
    description:
      "Caramel is a free, open-source Emby alternative with no Premiere tier. Dolby Vision, HDR10+ and Atmos intact, and Infuse support. Honest comparison.",
    h1: ["A free, open-source ", "Emby alternative."],
    intro:
      "Caramel is a media server for films and shows with no paid tier. Its source is open, it plays Dolby Vision, HDR10+ and Atmos files as they were made, and Infuse connects to it.",
    card: {
      title: "A free, open-source Emby alternative",
      text: "Everything included, nothing to unlock. Emby keeps its own apps, DVR and offline downloads with Premiere.",
    },
    fitLead: "Emby is mature and covers more than video. Several of its features need Emby Premiere.",
    pickCaramel: [
      "You want everything included, with nothing to unlock.",
      "You want a server whose code you can read.",
      "Your TV shows Dolby Vision but stumbles on Blu-ray profile 7 or HDR10+ files.",
      `You already watch in Infuse, or your server is a small NAS. On the same iMac, Caramel used ${bench("memRest", "caramel")} of memory at rest, Emby ${bench("memRest", "emby")}.`,
    ],
    stay: [
      "You also keep music, photos or live TV recordings in it.",
      "You need hardware transcoding or offline downloads.",
      "Your family uses the Emby apps. They don't connect to Caramel.",
      "You already paid for Emby Premiere Lifetime.",
    ],
    tableLead: "Checked against Emby's own pages, then measured side by side on one Mac, in December 2026. Where Emby is ahead, it says so.",
    benchLead: "Transcoding, which Emby does with the graphics chip under Premiere, was not measured.",
    groups: [
      {
        title: "Price and project",
        rows: [
          { label: "Price", caramel: "Free. No paid tier.", other: "Free to start. Emby Premiere: $4.99 a month, $54 a year or $119 once." },
          { label: "Source code", caramel: "Open source, MIT licence.", other: "Closed source since version 3.5.3 (2018)." },
          { label: "Built with", caramel: "One Rust program. Reads and rewraps video itself.", other: "C# on .NET, with FFmpeg." },
        ],
      },
      {
        title: "Picture and sound",
        rows: [
          { label: "Video sent untouched", caramel: "Yes. Rewrapped for your device in Rust.", other: "Yes. Direct Play and Direct Stream." },
          { label: "Dolby Vision profile 7 to 8.1", caramel: "Yes, on the fly, so Android TV and Fire TV show it.", other: "Not described in Emby's documentation." },
          { label: "Hardware transcoding", caramel: "On a Mac (Apple video chip). Experimental on Linux and Windows (NVIDIA, Intel or AMD chip), Docker (NVIDIA or Intel) and Synology (Intel). Elsewhere, software conversion to H.264, up to 720p.", other: "Yes, with Premiere." },
          { label: "Dolby, DTS and TrueHD in a browser", caramel: "Yes. Converted to Opus 5.1 in Rust, picture untouched.", other: "Yes. The server transcodes the audio." },
          { label: "Night mode, clearer voices", caramel: "Yes, free. Pick the Night mode audio track and Caramel converts the sound.", other: "Not compared." },
        ],
      },
      {
        title: "Extras",
        rows: [
          { label: "Skip intro and credits", caramel: "Yes, free, from the file's chapters or TheIntroDB.", other: "Intros only, with Premiere. Found by comparing two or more episodes of a season." },
          { label: "Offline downloads", caramel: "Not yet.", other: "Yes, with Premiere." },
          { label: "Trailers before the film", caramel: "No.", other: "Yes, Cinema Intros, with Premiere." },
        ],
      },
      {
        title: "Library",
        rows: [
          { label: "Films and shows", caramel: "Yes.", other: "Yes." },
          { label: "Music and photos", caramel: "No.", other: "Yes." },
          { label: "Live TV recording", caramel: "No.", other: "Yes, Emby DVR, with Premiere." },
        ],
      },
      {
        title: "Running it",
        rows: [
          { label: "Memory", caramel: "Under 50 MB at rest: Caramel's budget. A DS223j measured under 30 MB.", other: "“At least 2GB RAM” to transcode HD, 512 MB minimum on Linux, says Emby." },
          { label: "Synology NAS", caramel: "Yes. Own package source, ARMv8 and x86_64.", other: "Yes. Official package." },
          { label: "Mac, Windows, Linux", caramel: "Mac app. Windows, Linux and Docker in beta.", other: "All three, plus Docker." },
          { label: "TV and phone apps", caramel: "Infuse and Jellyfin apps. Emby apps don't connect.", other: "Emby apps: free on TVs (Android TV and Fire TV: up to 5 devices), phone apps need App Unlock or Premiere. And Infuse." },
        ],
      },
    ],
    sources: [
      { label: "Emby Premiere", url: "https://emby.media/premiere.html" },
      { label: "Premiere membership options", url: "https://emby.media/support/articles/Premiere-Membership-Options.html" },
      { label: "Premiere feature matrix", url: "https://emby.media/support/articles/Premiere-Feature-Matrix.html" },
      { label: "Intro Skip", url: "https://emby.media/support/articles/Intro-Skip.html" },
      { label: "Emby system requirements", url: "https://emby.media/support/articles/System-Requirements.html" },
      { label: "Emby on Wikipedia (3.5.3 licence change)", url: "https://en.wikipedia.org/wiki/Emby" },
    ],
    sourcesNote: "Prices in US dollars.",
    switchTitle: "Try it next to Emby.",
    steps: [
      INSTALL_STEP,
      {
        title: "Point it at the same folders",
        text: "Pick the film and show folders Emby already uses. Your .nfo files and local artwork are read first.",
      },
      {
        title: "Watch on your TV",
        text: "Open Caramel in a browser, or add it as a Jellyfin server in Infuse, Jellyfin for Android TV or Wholphin.",
      },
    ],
    faqTitle: "Questions from Emby users.",
    faq: [
      {
        question: "Do Emby apps work with Caramel?",
        answer: "No. Caramel speaks the Jellyfin API, not Emby's. Infuse works with both: add Caramel there as a Jellyfin server.",
      },
      { question: "Is anything in Caramel paid?", answer: "No. There is no premium tier and no licence key. The code is open under the MIT licence." },
      {
        question: "Can I keep Emby while I try Caramel?",
        answer: "Yes. Point both at the same folders. Caramel doesn't rename, move or write into your media.",
      },
      { question: "Is my watch history copied from Emby?", answer: NOT_YET_HISTORY },
      { question: "Does Caramel record live TV?", answer: "No. Caramel is for films and shows you already have." },
      {
        question: "How much lighter than Emby is it?",
        answer:
          `On the same iMac, Caramel used ${bench("memRest", "caramel")} of memory at rest against ${bench("memRest", "emby")} for Emby, scanned 3,000 titles in ${bench("scan", "caramel")} against ${bench("scan", "emby")} and started in ${bench("startup", "caramel")} against ${bench("startup", "emby")}. Transcoding, which Emby does with the graphics chip under Premiere, was not measured.`,
      },
    ],
  },
];

// ---------- /alternative ----------

export const HUB = {
  title: "Plex, Jellyfin and Emby alternative: Caramel",
  description:
    "How Caramel, a free Rust media server, compares to Plex, Jellyfin and Emby: price, memory, Dolby Vision, transcoding, apps, and what they do better.",
  reasons: [
    {
      name: "Plex",
      text: "Since 29 April 2025, watching your own files away from home needs Plex Pass or a Remote Watch Pass. Plex Pass went from $4.99 to $6.99 a month, and the lifetime pass from $119.99 to $249.99, then to $749.99 on 1 July 2026. A Plex account is always required.",
      source: { label: "plex.tv/blog, Important 2025 Plex updates", url: "https://plex.tv/blog/important-2025-plex-updates/" },
    },
    {
      name: "Jellyfin",
      text: "Free and open source, with everything included. It is also a large server: its documentation recommends at least 8 GB of RAM for an average setup, and on Synology it installs through Docker.",
      source: { label: "jellyfin.org/docs, Hardware selection", url: "https://jellyfin.org/docs/general/administration/hardware-selection" },
    },
    {
      name: "Emby",
      text: "Its code has been closed since version 3.5.3 in 2018. Hardware transcoding, offline downloads, recording and full use of its phone apps need Emby Premiere: $4.99 a month, $54 a year or $119 once.",
      source: { label: "emby.media/premiere", url: "https://emby.media/premiere.html" },
    },
  ],
  different: [
    { title: "One program, no FFmpeg", text: "Reading, rewrapping and converting video is written in Rust inside Caramel. Nothing else to install or keep up to date." },
    {
      title: "Dolby Vision your TV can show",
      text: "Blu-ray profile 7 becomes profile 8.1 on the fly, and HDR10+ becomes Dolby Vision for TVs without HDR10+. The picture is never re-encoded.",
    },
    { title: "Cinema sound in a browser", text: "Dolby, DTS and TrueHD tracks are turned into Opus 5.1 while you watch, so Chrome and Firefox play them in surround." },
    { title: "Your Jellyfin apps, unchanged", text: "Caramel speaks the Jellyfin API. Infuse, Jellyfin for Android TV and Wholphin are tested with it." },
    { title: "Made for small NAS", text: "Under 50 MB of RAM at rest, its own Synology package source, and disks left asleep while you browse." },
    {
      title: "Nothing to pay, nothing sent",
      text: "No paid tier and no cloud account. The server sends no usage data. Posters come from TMDB, which you can turn off.",
    },
  ],
  overview: {
    columns: ["Caramel", "Plex", "Jellyfin", "Emby"],
    rows: [
      ["Price", "Free", "Free, Plex Pass from $6.99 a month", "Free", "Free, Premiere from $4.99 a month"],
      ["Open source", "Yes, MIT", "No", "Yes, GPL-2.0", "No, since 2018"],
      ["Memory, per its makers", "Under 50 MB at rest", "4 GB is typically enough", "8 GB recommended", "2 GB to transcode HD"],
      ["Dolby Vision profile 7 to 8.1", "Yes, on the fly", "No", "No", "Not documented"],
      ["Hardware transcoding", "Mac only, free", "With Plex Pass", "Yes, free", "With Premiere"],
      ["Music and photos", "No", "Yes", "Yes", "Yes"],
      ["Live TV recording", "No", "With Plex Pass", "Yes, free", "With Premiere"],
      ["Synology package", "Yes", "Yes", "Docker", "Yes"],
      ["Plays in Infuse", "Yes", "Yes", "Yes", "Yes"],
    ] as [string, string, string, string, string][],
  },
  notYet: [
    ["Music, photos, books", "Caramel is for films and shows only."],
    ["Live TV and recording", "No tuner support."],
    ["Hardware transcoding", "On a Mac, the video chip encodes. On Linux and Windows, an NVIDIA, Intel or AMD chip can too, as an experiment you turn on (in Docker: NVIDIA or Intel; on a Synology NAS: Intel). Elsewhere conversion is done in software, to H.264, up to 720p. HDR films come out in SDR."],
    ["Watching away from home", "Not built in. It works through a reverse proxy or Tailscale Funnel."],
    ["Offline downloads", "Not in the web app yet."],
    ["Watch history import", "History from Plex, Jellyfin or Emby isn't copied over."],
    ["Windows", "In beta, like Linux and Docker: not in a stable release yet."],
  ] as [string, string][],
  faq: [
    {
      question: "What is the best free alternative to Plex?",
      answer:
        "It depends on what you keep on it. Jellyfin if you want music, live TV and plugins too. Caramel if you watch films and shows and want a lighter server that keeps Dolby Vision and Atmos intact.",
    },
    {
      question: "Is Caramel based on Jellyfin or Emby?",
      answer: "No. It is written from scratch in Rust. It speaks the Jellyfin API so that Jellyfin apps and Infuse can connect to it.",
    },
    {
      question: "Can I try Caramel without leaving my current server?",
      answer:
        "Yes. Install it next to Plex, Jellyfin or Emby and point it at the same folders. Caramel doesn't rename, move or write into your media, so you can stop it at any time.",
    },
    {
      question: "Which devices can I watch on?",
      answer:
        "Any web browser, with the built-in web app. Apple TV, iPhone and iPad through Infuse. Android TV and Google TV through Jellyfin for Android TV or Wholphin. The Jellyfin app for LG TVs doesn't work with Caramel yet.",
    },
    {
      question: "Do I need an account with Caramel or anyone else?",
      answer:
        "No. You create accounts on your own server, for you and your family. The server sends no usage data. It only asks TMDB for posters and details, and you can turn that off in Settings.",
    },
    {
      question: "Will my 4K HDR files play without transcoding?",
      answer:
        "When your device can read the video, yes: Caramel sends it as it is, or rewraps it, without re-encoding the picture. When a browser or a Jellyfin app can't read it, Caramel converts it to H.264 in software, up to 720p on a computer and 480p on an ARM NAS.",
    },
  ] as FaqItem[],
  sources: [
    { label: "support.plex.tv", url: "https://support.plex.tv/articles/201751006-plex-pass-feature-overview/" },
    { label: "plex.tv/blog", url: "https://plex.tv/blog/important-2025-plex-updates/" },
    { label: "jellyfin.org/docs", url: "https://jellyfin.org/docs/general/administration/hardware-selection" },
    { label: "emby.media", url: "https://emby.media/premiere.html" },
  ] as Source[],
};

export function competitor(slug: Competitor["slug"]): Competitor {
  const c = COMPETITORS.find((x) => x.slug === slug);
  if (!c) throw new Error(`unknown competitor ${slug}`);
  return c;
}

