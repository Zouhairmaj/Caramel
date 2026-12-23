// Content and settings of caramel.video (CAR-213). Texts come from the Kite page
// « Site simple — caramel.video », checked against README.md and docs/FEATURES.md.
// No made-up numbers: the RAM figure is the < 50 MB budget at rest (CLAUDE.md §4, checked in CI;
// a DS223j measured under 30 MB on 9/12, before jemalloc; not measured again since), and 14 MB was measured on a DS223j.

export const SITE_URL = "https://caramel.video";
export const SITE_NAME = "Caramel";
export const GITHUB_URL = "https://github.com/Zouhairmaj/caramel";
// The owner's essay on why Rust, linked from the Footprint block.
export const RUST_ESSAY_URL = "https://zouhair.me/essays/the-business-case-for-rust/";
export const ISSUES_URL = `${GITHUB_URL}/issues`;
export const OG_IMAGE = `${SITE_URL}/og/caramel-home.png`;

export type OsId = "macos" | "windows" | "linux" | "synology";

export interface InstallTarget {
  id: OsId;
  label: string;
  /** Text shown before the command, like a shell prompt. */
  prompt: string;
  command: string;
  /** Short help under the line, in the Install section. */
  note: string;
  /** Set while the build for this system is not published yet. */
  comingSoon?: string;
}

export const INSTALL_TARGETS: InstallTarget[] = [
  {
    id: "macos",
    label: "macOS",
    prompt: "$",
    command: "curl -fsSL https://caramel.video/install | sh",
    note: "Paste it in Terminal. macOS 12 or later, Apple Silicon and Intel. Caramel then lives in your menu bar.",
  },
  {
    id: "windows",
    label: "Windows",
    prompt: "PS>",
    command: "irm https://caramel.video/install | iex",
    note: "Paste it in PowerShell. Windows 10 or 11, 64-bit, installed for your account only. In beta: until a stable release has Windows, it installs the newest beta. Caramel then lives in the notification area, next to the clock.",
  },
  {
    id: "linux",
    label: "Linux",
    prompt: "$",
    command: "curl -fsSL https://caramel.video/install | sudo sh",
    note: "Paste it in a terminal. 64-bit Intel, AMD and ARM, with a systemd service. In beta: until a stable release has Linux, it installs the newest beta. Without sudo (| sh), it installs for your account only.",
  },
  {
    id: "synology",
    label: "Synology",
    prompt: "Source",
    command: "https://caramel.video/synology",
    note: "No command line here. In Package Center, open Settings, then Package Sources, and add this address. Caramel then appears under Community. DSM 7, ARMv8 and x86_64.",
  },
];

export const FEATURES: { title: string; text: string }[] = [
  {
    title: "Picture",
    text: "HDR10, HDR10+, Dolby Vision and HLG are detected. Dolby Vision profile 7 is converted to 8.1 for Android TV.",
  },
  {
    title: "Sound",
    text: "Dolby Atmos is kept when the film is rewrapped. TrueHD and DTS-HD tracks are passed through untouched.",
  },
  {
    title: "Subtitles",
    text: "Blu-ray PGS and styled ASS subtitles play in the browser, with the fonts stored in the MKV file.",
  },
  {
    title: "Library",
    text: "Posters and summaries from TMDB with nothing to set up. Films and shows you move on the disk keep their history.",
  },
  {
    title: "Family",
    text: "An account for each person, with their own home page, progress and languages.",
  },
  {
    title: "Private",
    text: "No cloud account and no tracking. The server only calls TMDB for posters, and you can turn that off. The Mac app also checks GitHub for new versions every few hours.",
  },
  {
    title: "Plays almost anything",
    text: "AV1 and VP9 films play as they are. When a browser or a Jellyfin app can't read the video, such as DVD MPEG-2 or 10-bit H.264, Caramel converts it on the fly.",
  },
  {
    title: "Skip Intro",
    text: "A button to skip openings and credits, found from the chapters inside your files.",
  },
  {
    title: "Night Mode",
    text: "Quiet scenes louder and explosions softer, for watching late without waking anyone.",
  },
  {
    title: "Previews on the timeline",
    text: "Small pictures on the progress bar show where you will land before you let go.",
  },
  {
    title: "Pick up where you stopped",
    text: "Continue Watching keeps your place in every film and episode, on every device.",
  },
  {
    title: "Languages per series",
    text: "The audio and subtitle language you pick in one episode is used for the next ones.",
  },
  {
    title: "Browse by genre",
    text: "Categories on the home page, a home page for each account, and new titles in the order they reached your disk.",
  },
  {
    title: "Honest ratings",
    text: "TMDB's own score in stars with its number of votes. No made-up badges.",
  },
  {
    title: "Safe with external disks",
    text: "Unplug a drive or lose a network share and your titles and watch history stay put.",
  },
  {
    title: "A real Mac app",
    text: "Caramel lives in the menu bar, shows what is playing, and installs its own updates, signed.",
  },
  {
    title: "Native on Synology",
    text: "Installs and updates from Package Center, on ARM and x86 models, without Docker.",
  },
  {
    title: "Ready in three steps",
    text: "Create the admin account, pick your folders with a Browse button, and the posters arrive.",
  },
];

export interface PlayerApp {
  name: string;
  icon: string;
  platforms: string;
  status: "Tested" | "Built in" | "Should work";
}

export const PLAYER_APPS: PlayerApp[] = [
  { name: "Infuse", icon: "infuse", platforms: "Apple TV, iPhone, iPad", status: "Tested" },
  { name: "Jellyfin", icon: "jellyfin", platforms: "Android TV, Google TV", status: "Tested" },
  { name: "Web app", icon: "web-app", platforms: "Any browser", status: "Built in" },
  { name: "Wholphin", icon: "wholphin", platforms: "Android TV", status: "Tested" },
  { name: "Findroid", icon: "findroid", platforms: "Android", status: "Should work" },
  { name: "Streamyfin", icon: "streamyfin", platforms: "iPhone, Android", status: "Should work" },
  { name: "Kodi", icon: "kodi", platforms: "Fire TV, Android TV, PC", status: "Should work" },
];

export const FAQ: { question: string; answer: string }[] = [
  {
    question: "Is Caramel a good alternative to Plex?",
    answer:
      "If you watch films and shows at home and care about picture and sound, yes. It is free, needs no Plex account and plays Dolby Vision and Atmos files without converting them. It doesn't do music, photos or live TV.",
  },
  {
    question: "Does it work with Infuse and Jellyfin apps?",
    answer:
      "Yes. Add Caramel in the app as a Jellyfin server. Infuse, Jellyfin for Android TV, Wholphin and the web app are tested.",
  },
  {
    question: "Can it run on a Synology NAS?",
    answer:
      "Yes, on DSM 7 with ARMv8 or x86_64. Caramel has its own package source, so it installs and updates from Package Center without Docker.",
  },
  {
    question: "Does Caramel transcode video?",
    answer:
      "Only when it has to. When a browser or a Jellyfin app can't read the video, Caramel converts it to H.264: up to 720p on a PC and 480p on an ARM NAS, in software. On a Mac the video chip encodes, and films up to 1080p stay in 1080p. On Linux, an NVIDIA, Intel or AMD chip (in Docker, NVIDIA or Intel) can do the same as an experiment you turn on.",
  },
  {
    question: "Can I watch away from home?",
    answer:
      "Not out of the box yet. Every page and stream needs a signed-in user, so you can put Caramel behind a reverse proxy or Tailscale Funnel.",
  },
];
