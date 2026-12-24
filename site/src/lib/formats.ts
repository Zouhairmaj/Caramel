// The Formats and codecs page (CAR-218), from the Kite frame « Docs — Formats
// and codecs ». Checked against crates/probe, the scanner (extensions),
// mkv_reader, video_transcode and hls on the alpha branch.

export type Verdict = "Works" | "Converted" | "Not yet" | "Not tested";

export interface Cell {
  verdict: Verdict;
  note?: string;
}

export interface FormatRow {
  name: string;
  detail?: string;
  web: Cell;
  apps: Cell;
}

export interface FormatGroup {
  id: string;
  title: string;
  rows: FormatRow[];
  box?: { title: string; text: string };
}

const works = (note?: string): Cell => ({ verdict: "Works", note });
const converted = (note?: string): Cell => ({ verdict: "Converted", note });
const notYet = (note?: string): Cell => ({ verdict: "Not yet", note });

export const FORMAT_GROUPS: FormatGroup[] = [
  {
    id: "files",
    title: "Files",
    rows: [
      { name: "MKV", detail: ".mkv", web: works("Repackaged for the browser. The picture is copied, not re-encoded."), apps: works("Sent as is.") },
      {
        name: "MP4, M4V, MOV",
        web: works("Played directly by the browser. An iPhone video in HEVC is converted to H.264 when the browser doesn't play HEVC. Since 0.6.0-beta.2, so is a ProRes video."),
        apps: works(),
      },
      { name: "WebM", web: works("Played directly by the browser. Its other audio tracks and its subtitles since 0.6.0-beta.2."), apps: works() },
      {
        name: "TS, M2TS, MTS",
        detail: "TV recordings, camcorders, Blu-ray streams",
        web: works(
          "Repackaged for the browser like MKV, since 0.6.0-beta.1. MPEG-2 TV channels are converted to H.264, MP2, MP3 and Blu-ray LPCM sound to Opus; a Blu-ray TrueHD track plays as its Dolby Digital core.",
        ),
        apps: { verdict: "Not tested", note: "Sent as is to apps that say they play TS." },
      },
      {
        name: "AVI, DIVX",
        detail: "DivX and Xvid films",
        web: notYet("The film is in the library, and the player says why it can't play it."),
        apps: { verdict: "Not tested", note: "Added to the library since 0.6.0-beta.2. Sent as is." },
      },
      { name: "MPG, VOB, WMV, FLV", web: notYet(), apps: notYet("The scan sees them but doesn't add them.") },
      {
        name: "Blu-ray folders",
        detail: "BDMV",
        web: works(
          "The film of the disc, since 0.6.0-beta.1: the longest clip of its longest playlist, with the disc's track languages. A film cut over several clips plays as one, since 0.6.0-beta.2. Not yet: menus.",
        ),
        apps: { verdict: "Not tested", note: "The film's .m2ts file is sent as is. The parts of a film cut over several are sent one after the other, as one file." },
      },
      {
        name: "Blu-ray images",
        detail: ".iso",
        web: works("The film of an unprotected disc, chosen as in a Blu-ray folder, since 0.6.0-beta.2. A copy-protected disc is left out, and the scan says so."),
        apps: { verdict: "Not tested", note: "The film is sent as a .m2ts file, not the whole image." },
      },
      { name: "DVD images and folders", detail: ".iso, VIDEO_TS", web: notYet("The scan reports a DVD image and doesn't add it."), apps: notYet() },
    ],
  },
  {
    id: "video",
    title: "Video",
    rows: [
      { name: "H.264", detail: "AVC, 8 bit", web: works(), apps: works() },
      { name: "HEVC", detail: "H.265, 8 and 10 bit", web: works("When the browser plays HEVC. Otherwise converted to H.264."), apps: works("Sent as is. An app that says it can't decode it gets it converted to H.264.") },
      {
        name: "AV1, VP9",
        web: works("Copied as is when the browser plays it. Otherwise converted to H.264, or a clear message instead of a black screen."),
        apps: works("Sent as is. An app that says it can't decode it gets it converted to H.264."),
      },
      { name: "H.264 10 bit", web: converted("To H.264 8 bit. Browsers don't play 10 bit H.264."), apps: works("If the app decodes it.") },
      { name: "MPEG-2", detail: "DVD rips in MKV", web: converted("To H.264, interlacing and wide pixels fixed."), apps: works("Sent as is. An app that says it can't decode it gets it converted to H.264.") },
      {
        name: "ProRes",
        detail: "cameras and editing software",
        web: converted("To H.264, since 0.6.0-beta.2. Speed on a NAS not measured."),
        apps: works("If the app decodes it. An app that says it can't decode it gets it converted to H.264."),
      },
      {
        name: "VP8",
        detail: "older WebM",
        web: works("As is from a WebM. Converted to H.264 from an MKV, or to play another audio track, since 0.6.0-beta.2."),
        apps: works("If the app decodes it. An app that says it can't decode it gets it converted to H.264."),
      },
      { name: "VC-1, Xvid, DivX", detail: "inside an MKV or AVI", web: notYet(), apps: { verdict: "Not tested", note: "Sent as is." } },
    ],
    box: {
      title: "Limits of video conversion",
      text: "Up to 720p on a PC and 480p on an ARM NAS. On a Mac, the video chip encodes: films up to 1080p stay in 1080p, 4K films come out in 720p. The same goes for an NVIDIA, Intel or AMD chip on a Linux or Windows PC, for an NVIDIA or Intel chip in the x86-64 Docker image and for the Intel chip of a Synology NAS, once you turn it on (experimental, see the Linux, Windows, Docker and Synology install pages). On an ARM NAS, films above 1080p are not converted. Dolby Vision Profile 5 is never converted. HDR films (HDR10, HDR10+, HLG, Dolby Vision 7 and 8) come out in SDR, with their colours kept. Apps only get a conversion when they say what they can't decode; one that says nothing gets the original file.",
    },
  },
  {
    id: "hdr",
    title: "HDR and Dolby Vision",
    rows: [
      {
        name: "HDR10, HLG",
        web: works("When the browser and screen handle HDR. When the video has to be converted, it comes out in SDR with its colours kept."),
        apps: works(),
      },
      {
        name: "HDR10+",
        web: works("Plays as HDR10."),
        apps: works("Players with Dolby Vision but no HDR10+ get it converted to Dolby Vision 8.1. Not tried on a TV yet."),
      },
      { name: "Dolby Vision Profile 8", web: works("When the browser plays HEVC."), apps: works() },
      {
        name: "Dolby Vision Profile 7",
        detail: "UHD Blu-ray remux",
        web: works("When the browser plays HEVC."),
        apps: works("Sent as Profile 8.1, without re-encoding. Infuse and apps such as Wholphin play the file directly; the others through a repackaged stream."),
      },
      { name: "Dolby Vision Profile 5", web: notYet(), apps: works("If the app and TV do Dolby Vision.") },
    ],
    box: {
      title: "TVs without Dolby Vision",
      text: "When a player says it does HDR10 but not Dolby Vision, Caramel removes the Dolby Vision layer so the film plays as clean HDR10, without green or purple pictures.",
    },
  },
  {
    id: "sound",
    title: "Sound",
    rows: [
      { name: "AAC", web: works("Copied as is."), apps: works() },
      {
        name: "MP3, FLAC, Opus, Vorbis, PCM",
        web: works("As is from an MP4 or WebM. From an MKV, converted to Opus, since 0.6.0-beta.2."),
        apps: works(),
      },
      {
        name: "ALAC",
        detail: "Apple Lossless",
        web: converted("To Opus, since 0.6.0-beta.2. As is where the browser plays it, like Safari."),
        apps: works("If the app decodes it."),
      },
      { name: "MP2", detail: "TV recordings", web: converted("To Opus, since 0.6.0-beta.1."), apps: works() },
      {
        name: "AAC LATM, MP3, Blu-ray LPCM",
        detail: "TV recordings and .m2ts files",
        web: converted("AAC is copied as is, the others go to Opus. Since 0.6.0-beta.2."),
        apps: { verdict: "Not tested", note: "Sent as is to apps that say they play TS." },
      },
      {
        name: "Dolby Digital, Dolby Digital Plus",
        detail: "AC-3, E-AC-3",
        web: converted("To Opus 5.1 in Chrome and Firefox. As is where the browser plays Dolby."),
        apps: works(),
      },
      {
        name: "Dolby Atmos",
        detail: "in Dolby Digital Plus",
        web: converted("5.1, without Atmos."),
        apps: works("Atmos kept, even when Caramel repackages the film."),
      },
      {
        name: "Dolby TrueHD, TrueHD Atmos",
        web: converted("To Opus 7.1, or 5.1 for a 5.1 track. Checked with test files, not a full Blu-ray yet."),
        apps: works("Sent bit for bit to the app and your amplifier."),
      },
      {
        name: "DTS, DTS-HD MA, DTS:X",
        web: converted("The DTS 5.1 core, to Opus 5.1."),
        apps: works("As is. A TV or soundbar that reads DTS but not DTS-HD gets the DTS 5.1 core."),
      },
      {
        name: "7.1 in the browser",
        web: converted("TrueHD and Atmos stay 7.1, in Opus 7.1. DTS-HD MA 7.1 and Dolby Digital Plus 7.1 still become 5.1. A 6.1 track keeps its back centre channel, in 7.1 or folded into 5.1 and stereo."),
        apps: works(),
      },
    ],
    box: {
      title: "Night mode",
      text: "Every soundtrack can also play in Night mode: stereo, clearer voices, quieter explosions. It shows up as an extra audio track in the web app and in the apps.",
    },
  },
  {
    id: "subtitles",
    title: "Subtitles",
    rows: [
      { name: "SRT, WebVTT, MP4 text", detail: "inside the file", web: works(), apps: works("The app reads them from the file.") },
      { name: "ASS, SSA", detail: "styled, often anime", web: works("With their styles and the fonts stored in the MKV."), apps: works("The app draws them.") },
      { name: "PGS", detail: "Blu-ray picture subtitles", web: works("Drawn over the video, without re-encoding it. In a .m2ts file since 0.6.0-beta.2."), apps: works("The app draws them.") },
      { name: "VobSub", detail: "DVD picture subtitles, in an MKV", web: works("Drawn over the video, since 0.6.0-beta.1."), apps: works("If the app reads them.") },
      { name: "DVB", detail: "TV recordings, picture subtitles", web: works("Drawn over the video, every language of the recording, since 0.6.0-beta.2."), apps: works("If the app reads them.") },
      {
        name: "Teletext",
        detail: "TV recordings",
        web: works("As plain text, since 0.6.0-beta.2: Latin, Cyrillic, Greek and Hebrew alphabets, not Arabic yet."),
        apps: works("If the app reads them."),
      },
      { name: ".srt and .vtt files", detail: "next to the film", web: works(), apps: works("Since 0.4.0-beta.2.") },
      { name: ".ass and .ssa files", detail: "next to the film", web: works("With their styles, since 0.6.0-beta.1."), apps: works("As plain text, since 0.6.0-beta.1.") },
    ],
  },
];
