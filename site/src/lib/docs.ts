// Pages of the documentation, caramel.video/docs (CAR-218). Texts come from the
// Kite page « Site caramel.video », section 6, checked against the alpha code.
// Order here = order of the sidebar and of the Previous / Next links.

export const DOCS_CHECKED_VERSION = "0.4.0-beta.2";
/** When the texts were last checked against the code (sitemap, JSON-LD). */
export const DOCS_CHECKED_ON = "2026-12-10";

export interface DocPage {
  path: string;
  /** The overview page this one sits under (breadcrumb, JSON-LD). */
  parent?: string;
  /** Name in the sidebar, the breadcrumb and Previous / Next. */
  nav: string;
  /** <title>, unique per page, aimed at what people search. */
  title: string;
  /** Meta description, unique per page, under 160 characters. */
  description: string;
}

export interface DocSection {
  title: string;
  pages: DocPage[];
}

export const DOCS: DocSection[] = [
  {
    title: "Get started",
    pages: [
      {
        path: "/docs",
        nav: "Introduction",
        title: "Caramel docs: install and set up your media server",
        description:
          "How to install Caramel on a Mac or a Synology NAS, add your films and series, create accounts and connect Infuse, Jellyfin apps and Kodi.",
      },
      {
        path: "/docs/about",
        nav: "What is Caramel",
        title: "What is Caramel? A light media server in Rust · Caramel docs",
        description:
          "Caramel is a free, open-source media server written in Rust: why it exists, who it is for, what it plays today and what it does not do yet.",
      },
      {
        path: "/docs/architecture",
        nav: "How Caramel is built",
        title: "How Caramel is built: architecture · Caramel docs",
        description:
          "Inside Caramel: one Rust binary with its web app, Jellyfin API, SQLite database, scanner and streamer. What happens when you press Play.",
      },
    ],
  },
  {
    title: "Install",
    pages: [
      {
        path: "/docs/install",
        nav: "Overview",
        title: "Install Caramel: pick your machine · Caramel docs",
        description:
          "Where Caramel runs and how to install it: macOS in one line, Synology NAS from Package Center, Windows, Linux and Docker in beta, or from source.",
      },
      {
        path: "/docs/install/macos",
        parent: "/docs/install",
        nav: "macOS",
        title: "Install Caramel on a Mac (macOS 12 or later)",
        description:
          "Install the Caramel media server on macOS in one Terminal line or from the GitHub download. Apple Silicon and Intel, runs in the menu bar.",
      },
      {
        path: "/docs/install/synology",
        parent: "/docs/install",
        nav: "Synology NAS",
        title: "Install Caramel on a Synology NAS (DSM 7, no Docker)",
        description:
          "Install Caramel on a Synology NAS from Package Center, without Docker, and give it access to your shared folders of films and series.",
      },
      {
        path: "/docs/install/linux",
        parent: "/docs/install",
        nav: "Linux",
        title: "Install Caramel on Linux (x86_64, arm64, systemd) · Caramel docs",
        description:
          "Install the Caramel media server on Linux in one line: a static binary, a systemd service, SHA-256 checked. x86_64 and arm64, beta for now.",
      },
      {
        path: "/docs/install/docker",
        parent: "/docs/install",
        nav: "Docker",
        title: "Run Caramel with Docker (amd64, arm64) · Caramel docs",
        description:
          "Run the Caramel media server in Docker: docker run or Compose, the /config volume, ports 8096 and 7359, Jellyfin app discovery. Beta image.",
      },
      {
        path: "/docs/install/windows",
        parent: "/docs/install",
        nav: "Windows",
        title: "Install Caramel on Windows · Caramel docs",
        description:
          "Install the Caramel media server on Windows 10 or 11 with one PowerShell line or the installer: per user, no administrator rights, in the notification area.",
      },
      {
        path: "/docs/install/source",
        parent: "/docs/install",
        nav: "From source",
        title: "Build Caramel from source (Rust, Node.js) · Caramel docs",
        description:
          "Build the Caramel media server from source on macOS, Linux or Windows: Rust 1.99, Node.js 24 and pnpm, three commands.",
      },
    ],
  },
  {
    title: "Set up",
    pages: [
      {
        path: "/docs/first-launch",
        nav: "First launch",
        title: "First launch: admin account and folders · Caramel docs",
        description:
          "Set up Caramel the first time it opens: create the admin account, add your media folders and let the first scan fetch posters from TMDB.",
      },
      {
        path: "/docs/libraries",
        nav: "Libraries and file names",
        title: "Libraries: how to name films and series · Caramel docs",
        description:
          "Add media folders to Caramel and name your films, series, episodes and .srt subtitle files so the right poster and details are found.",
      },
      {
        path: "/docs/accounts",
        nav: "Accounts for family and friends",
        title: "Accounts for family and friends · Caramel docs",
        description:
          "Give each person in your home a Caramel profile with their own watch history and resume points, in the web app, Infuse and Jellyfin apps.",
      },
      {
        path: "/docs/remote-access",
        nav: "Remote access",
        title: "Watch away from home: remote access · Caramel docs",
        description:
          "Reach your Caramel media server away from home with Tailscale or a reverse proxy with HTTPS. What is built in today and what is not.",
      },
    ],
  },
  {
    title: "Players",
    pages: [
      {
        path: "/docs/players",
        nav: "Overview",
        title: "Infuse, Jellyfin apps and Kodi with Caramel · Caramel docs",
        description:
          "Caramel speaks the Jellyfin API: connect Infuse on Apple TV, Jellyfin for Android TV, Wholphin, Swiftfin, Findroid or Streamyfin. What is tested.",
      },
      {
        path: "/docs/players/infuse",
        parent: "/docs/players",
        nav: "Infuse",
        title: "Connect Infuse to Caramel (Jellyfin server) · Caramel docs",
        description:
          "How to connect Infuse on Apple TV, iPhone, iPad or Mac to Caramel: add it as a Jellyfin media server, type its address and sign in. Tested.",
      },
      {
        path: "/docs/players/android-tv",
        parent: "/docs/players",
        nav: "Jellyfin for Android TV",
        title: "Connect Jellyfin for Android TV to Caramel · Caramel docs",
        description:
          "Use the official Jellyfin app on Android TV and Google TV with Caramel: enter the server address, then sign in with your Caramel account. Tested.",
      },
      {
        path: "/docs/players/wholphin",
        parent: "/docs/players",
        nav: "Wholphin",
        title: "Connect Wholphin to Caramel on Android TV · Caramel docs",
        description:
          "Wholphin, the open-source Jellyfin app for Android TV, works with Caramel. Add the server by its address and log in with your username and password.",
      },
      {
        path: "/docs/players/swiftfin",
        parent: "/docs/players",
        nav: "Swiftfin",
        title: "Connect Swiftfin to Caramel (Jellyfin app) · Caramel docs",
        description:
          "Use Swiftfin, the official Jellyfin app for Apple devices, with Caramel: connect to the server by URL and sign in. Steps from Swiftfin's own screens.",
      },
      {
        path: "/docs/players/findroid",
        parent: "/docs/players",
        nav: "Findroid",
        title: "Connect Findroid to Caramel on Android · Caramel docs",
        description:
          "Use Findroid, a Jellyfin app for Android phones and tablets, with Caramel: add the server address and log in. Steps from Findroid's own screens.",
      },
      {
        path: "/docs/players/streamyfin",
        parent: "/docs/players",
        nav: "Streamyfin",
        title: "Connect Streamyfin to Caramel (Jellyfin app) · Caramel docs",
        description:
          "Use Streamyfin, a Jellyfin app for iPhone, iPad and Android, with Caramel: enter the server URL and log in. Steps from Streamyfin's own screens.",
      },
      {
        path: "/docs/players/kodi",
        parent: "/docs/players",
        nav: "Kodi",
        title: "Kodi with Caramel: JellyCon and Jellyfin for Kodi",
        description:
          "Play your Caramel library in Kodi with the Jellyfin for Kodi or JellyCon add-on. Setup steps and what does not work yet.",
      },
      {
        path: "/docs/players/samsung",
        parent: "/docs/players",
        nav: "Samsung TVs",
        title: "Caramel on Samsung TVs (Tizen): what we know · Caramel docs",
        description:
          "The Jellyfin app for Samsung Tizen TVs has not been tried with Caramel yet. What we know, and which tested apps to use on your TV today.",
      },
      {
        path: "/docs/players/lg",
        parent: "/docs/players",
        nav: "LG TVs",
        title: "Caramel on LG TVs (webOS): what works · Caramel docs",
        description:
          "The Jellyfin app for LG webOS TVs does not work with Caramel yet. Why, and which tested apps to use instead on your TV.",
      },
    ],
  },
  {
    title: "Reference",
    pages: [
      {
        path: "/docs/formats",
        nav: "Formats and codecs",
        title: "Supported formats: Dolby Vision, Atmos, DTS · Caramel docs",
        description:
          "Which video, HDR, audio and subtitle formats Caramel plays in the web app and in Infuse or Jellyfin apps: Dolby Vision 7 and 8, Atmos, TrueHD, DTS, PGS.",
      },
    ],
  },
];

export const DOC_PAGES: DocPage[] = DOCS.flatMap((s) => s.pages);

export function docPage(path: string): DocPage {
  const page = DOC_PAGES.find((p) => p.path === path);
  if (!page) throw new Error(`Unknown docs page: ${path}`);
  return page;
}

export function docSection(path: string): DocSection {
  return DOCS.find((s) => s.pages.some((p) => p.path === path))!;
}

export function neighbours(path: string): { prev?: DocPage; next?: DocPage } {
  const i = DOC_PAGES.findIndex((p) => p.path === path);
  return { prev: DOC_PAGES[i - 1], next: DOC_PAGES[i + 1] };
}
