import { createFileRoute } from "@tanstack/react-router";
import { B, Questions, Callout, DocLink, DocsLayout, H1, H2, Lead, P, docJsonLd } from "../components/docs/Docs";
import { docPage } from "../lib/docs";
import { FORMAT_GROUPS, type Cell, type FormatRow, type Verdict } from "../lib/formats";
import { seo } from "../lib/seo";

const PATH = "/docs/formats";
const page = docPage(PATH);

const faq = [
  {
    question: "Does Caramel play Dolby Vision Profile 7 from UHD Blu-ray remuxes?",
    answer:
      "Yes. Caramel turns Profile 7 into Profile 8.1 on the fly, without re-encoding the picture. Infuse and Jellyfin apps that take the file as is, such as Wholphin, play it straight from the disk. The others get the same picture in a stream the server repackages.",
  },
  {
    question: "Does Caramel keep Dolby Atmos?",
    answer:
      "In Infuse and Jellyfin apps, yes: TrueHD Atmos is sent bit for bit and Atmos in Dolby Digital Plus is kept, even when Caramel repackages the film. In a browser the sound is converted to 5.1 without Atmos.",
  },
  {
    question: "Does Caramel need FFmpeg?",
    answer: "No. Reading files, repackaging and converting are done inside the server, in Rust.",
  },
  {
    question: "Does Caramel do hardware transcoding or HDR to SDR tone mapping?",
    answer:
      "HDR to SDR, yes: when the web app or a Jellyfin app needs a film converted, HDR10, HDR10+, HLG and Dolby Vision 7 and 8 come out in SDR with their colours kept. Hardware transcoding, on a Mac: the video chip encodes the converted video, so films up to 1080p stay in 1080p. On a PC or NAS it is done in software, up to 720p on a PC and 480p on an ARM NAS. On a Linux or Windows PC an NVIDIA, Intel or AMD chip can encode too (in the x86-64 Docker image, NVIDIA or Intel; in the Synology package, Intel), but this is experimental: off until you turn it on in Settings › Playback (or set CARAMEL_TRANSCODE_HW=1), and not tried on a real chip yet. That Settings card also shows the chip, processor and memory Caramel found, and whether it uses each.",
  },
];

export const Route = createFileRoute("/docs_/formats")({
  head: () => seo({ title: page.title, description: page.description, path: PATH, jsonLd: docJsonLd({ path: PATH, faq }) }),
  component: FormatsPage,
});

const PILL: Record<Verdict, string> = {
  Works: "bg-[#e7f4ec] text-ok",
  Converted: "bg-[#fff1e8] text-[#b4470e]",
  "Not yet": "bg-[#f1ece6] text-tab",
  "Not tested": "border border-[#e3dbd2] bg-white text-body",
};

function Pill({ verdict }: { verdict: Verdict }) {
  return <span className={`inline-block rounded-full px-2.5 py-[3px] text-[12.5px] font-bold whitespace-nowrap ${PILL[verdict]}`}>{verdict}</span>;
}

function CellView({ label, cell }: { label: string; cell: Cell }) {
  return (
    <div className="flex min-w-0 flex-col items-start gap-1.5">
      <span aria-hidden="true" className="font-mono text-[10.5px] font-semibold tracking-[0.8px] text-[#8a7d74] uppercase">
        {label}
      </span>
      <Pill verdict={cell.verdict} />
      {cell.note && <span className="text-sm leading-[1.55] text-text">{cell.note}</span>}
    </div>
  );
}

/**
 * One table per group: a real <table> for search engines, screen readers and
 * the Markdown copy, laid out as rows of cards (name on top, two columns).
 */
function FormatTable({ title, rows }: { title: string; rows: FormatRow[] }) {
  return (
    <table className="mt-3.5 block w-full border-t border-line-2">
      <caption className="sr-only">{title}: Web app and Apps</caption>
      <thead className="sr-only">
        <tr>
          <th scope="col">Format</th>
          <th scope="col">Web app</th>
          <th scope="col">Apps</th>
        </tr>
      </thead>
      <tbody className="block">
        {rows.map((r) => (
          <tr key={r.name} className="grid grid-cols-2 gap-x-4 gap-y-2.5 border-b border-line py-4">
            <th scope="row" className="col-span-2 flex flex-wrap items-baseline gap-x-2.5 gap-y-0.5 text-left font-normal">
              <span className="text-[15px] leading-[1.4] font-bold text-ink">{r.name}</span>
              {r.detail && <span className="text-[13px] leading-[1.45] text-muted">{r.detail}</span>}
            </th>
            <td className="min-w-0">
              <CellView label="Web app" cell={r.web} />
            </td>
            <td className="min-w-0">
              <CellView label="Apps" cell={r.apps} />
            </td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}

const toc = [...FORMAT_GROUPS.map((g) => ({ id: g.id, label: g.title })), { id: "questions", label: "Questions" }];

function FormatsPage() {
  return (
    <DocsLayout path={PATH} toc={toc}>
      <H1>Formats and codecs</H1>
      <Lead>What Caramel plays today, what it converts, and what it doesn't read yet.</Lead>
      <P>
        Two columns, because it depends on where you watch. <B>Web app</B> is Caramel in a browser. <B>Apps</B> are Infuse, the Jellyfin
        apps and Kodi (see <DocLink to="/docs/players">Players</DocLink>): Caramel sends them the original file and the app decodes it, so
        what they show also depends on the app and the TV. When a Jellyfin app says it can't decode the video, Caramel converts it to
        H.264 instead.
      </P>
      <aside className="mt-[22px] flex flex-col gap-2 rounded-[14px] border border-line-2 bg-soft px-5 py-[18px]">
        <p className="text-sm font-bold text-ink">How to read the badges</p>
        {(
          [
            ["Works", "Plays without changing the picture or sound."],
            ["Converted", "Converted while you watch, inside the server. No FFmpeg."],
            ["Not yet", "Not supported in this version."],
            ["Not tested", "Should work, but nobody has tried it with Caramel yet."],
          ] as [Verdict, string][]
        ).map(([v, text]) => (
          <p key={v} className="flex flex-wrap items-center gap-x-3 gap-y-1.5 text-sm leading-[1.55] text-text">
            <Pill verdict={v} />
            <span>{text}</span>
          </p>
        ))}
      </aside>

      {FORMAT_GROUPS.map((g) => (
        <section key={g.id} aria-labelledby={g.id}>
          <H2 id={g.id}>{g.title}</H2>
          <FormatTable title={g.title} rows={g.rows} />
          {g.box && <Callout title={g.box.title}>{g.box.text}</Callout>}
        </section>
      ))}

      <Questions items={faq} />
      <P>
        How Caramel compares on these formats: <DocLink to="/alternative/plex">vs Plex</DocLink>,{" "}
        <DocLink to="/alternative/jellyfin">vs Jellyfin</DocLink>, <DocLink to="/alternative/emby">vs Emby</DocLink>.
      </P>
    </DocsLayout>
  );
}
