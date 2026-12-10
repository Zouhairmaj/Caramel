// Build-time data for caramel.video (CAR-213).
//
// 1. Fetches the GitHub releases and keeps the English part of each note
//    (everything before the `---` that opens the French <details> block).
//    The result is written to src/data/releases.json, which is committed: when
//    GitHub cannot be reached, the build keeps the last snapshot.
// 2. Writes src/data/latest.json (newest stable version, for the home page).
// 3. Writes public/sitemap.xml with the date of the newest release.
//
// Run by `pnpm build` (prebuild). Set GITHUB_TOKEN to avoid the anonymous rate limit,
// or CARAMEL_RELEASES_FILE to read a saved copy of the API answer instead.
import { readFile, writeFile, mkdir, rename, rm } from "node:fs/promises";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { DOC_PAGES, DOCS_CHECKED_ON } from "../src/lib/docs.ts";

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..");
const DATA_FILE = join(ROOT, "src/data/releases.json");
const LATEST_FILE = join(ROOT, "src/data/latest.json");
const SITEMAP_FILE = join(ROOT, "public/sitemap.xml");
// Keep in step with COMPARED_ON in src/lib/alternatives.ts.
const ALTERNATIVES_CHECKED = "2026-12-10";

const API = "https://api.github.com/repos/Zouhairmaj/caramel/releases?per_page=100";
const SITE = "https://caramel.video";

/** Splits a release body into title, intro and sections. */
export function parseNotes(body) {
  const english = (body ?? "").replace(/\r\n/g, "\n").split(/\n---\s*\n|\n<details/)[0];
  const lines = english.split("\n");
  let title = "";
  const intro = [];
  const sections = [];
  let current = null;
  let paragraph = [];

  const flushParagraph = () => {
    if (!paragraph.length) return;
    const text = paragraph.join(" ").trim();
    paragraph = [];
    if (!text) return;
    if (current) current.items.push(text);
    else intro.push(text);
  };

  for (const raw of lines) {
    const line = raw.trimEnd();
    const h2 = /^##\s+(.*)$/.exec(line);
    const h3 = /^###\s+(.*)$/.exec(line);
    const bullet = /^\s*[-*]\s+(.*)$/.exec(line);
    if (h2 && !line.startsWith("###")) {
      flushParagraph();
      if (!title) title = h2[1].trim();
      continue;
    }
    if (h3) {
      flushParagraph();
      current = { heading: h3[1].trim(), items: [] };
      sections.push(current);
      continue;
    }
    if (bullet) {
      flushParagraph();
      paragraph = [bullet[1]];
      continue;
    }
    if (!line.trim()) {
      flushParagraph();
      continue;
    }
    paragraph.push(line.trim());
  }
  flushParagraph();
  return { title, intro, sections };
}

async function fetchReleases() {
  const list = process.env.CARAMEL_RELEASES_FILE
    ? JSON.parse(await readFile(process.env.CARAMEL_RELEASES_FILE, "utf8"))
    : await fetchFromGitHub();
  return list
    .filter((r) => !r.draft)
    .map((r) => {
      const notes = parseNotes(r.body);
      return {
        version: r.tag_name.replace(/^v/, ""),
        tag: r.tag_name,
        prerelease: Boolean(r.prerelease),
        date: r.published_at,
        url: r.html_url,
        title: notes.title || r.name || r.tag_name,
        intro: notes.intro,
        sections: notes.sections,
      };
    })
    .sort((a, b) => b.date.localeCompare(a.date));
}

async function fetchFromGitHub() {
  const headers = { accept: "application/vnd.github+json", "user-agent": "caramel-site-build" };
  if (process.env.GITHUB_TOKEN) headers.authorization = `Bearer ${process.env.GITHUB_TOKEN}`;
  // Follow every page: past 100 releases the first page alone would drop the oldest.
  const all = [];
  for (let page = 1; page <= 20; page++) {
    const res = await fetch(`${API}&page=${page}`, { headers, signal: AbortSignal.timeout(15000) });
    if (!res.ok) throw new Error(`GitHub answered ${res.status}`);
    const batch = await res.json();
    all.push(...batch);
    if (batch.length < 100) break;
  }
  return all;
}

// Write next to the file then rename, so a failed write never damages the saved snapshot.
async function writeAtomic(file, text) {
  const tmp = `${file}.tmp`;
  try {
    await writeFile(tmp, text);
    await rename(tmp, file);
  } catch (error) {
    await rm(tmp, { force: true });
    throw error;
  }
}

function sitemap(lastmod) {
  const urls = [
    { loc: `${SITE}/`, priority: "1.0" },
    { loc: `${SITE}/changelog`, priority: "0.7" },
    // Comparison pages (CAR-215). Their own date: when the facts were last checked.
    { loc: `${SITE}/alternative`, priority: "0.8", lastmod: ALTERNATIVES_CHECKED },
    { loc: `${SITE}/alternative/plex`, priority: "0.8", lastmod: ALTERNATIVES_CHECKED },
    { loc: `${SITE}/alternative/jellyfin`, priority: "0.8", lastmod: ALTERNATIVES_CHECKED },
    { loc: `${SITE}/alternative/emby`, priority: "0.8", lastmod: ALTERNATIVES_CHECKED },
    // Documentation (CAR-218): when the pages were last checked against the code.
    ...DOC_PAGES.map((p) => ({ loc: `${SITE}${p.path}`, priority: p.path.startsWith("/docs/install") ? "0.9" : "0.7", lastmod: DOCS_CHECKED_ON })),
  ];
  const body = urls
    .map(
      (u) =>
        `  <url>\n    <loc>${u.loc}</loc>\n    <lastmod>${u.lastmod ?? lastmod}</lastmod>\n    <priority>${u.priority}</priority>\n  </url>`,
    )
    .join("\n");
  return `<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n${body}\n</urlset>\n`;
}

async function main() {
  let releases;
  try {
    releases = await fetchReleases();
    await mkdir(dirname(DATA_FILE), { recursive: true });
    await writeAtomic(DATA_FILE, `${JSON.stringify(releases, null, 2)}\n`);
    console.log(`build-data: ${releases.length} releases from GitHub`);
  } catch (error) {
    releases = JSON.parse(await readFile(DATA_FILE, "utf8"));
    console.warn(`build-data: GitHub unreachable (${error.message}), keeping ${releases.length} saved releases`);
  }
  // The home page only needs the newest stable version (JSON-LD): a tiny file, so
  // the full notes stay out of its JavaScript.
  const stable = releases.find((r) => !r.prerelease);
  await writeFile(
    LATEST_FILE,
    `${JSON.stringify({ version: stable?.version ?? null, date: stable?.date ?? null, updated: releases[0]?.date ?? null }, null, 2)}\n`,
  );
  const lastmod = (releases[0]?.date ?? new Date().toISOString()).slice(0, 10);
  await writeFile(SITEMAP_FILE, sitemap(lastmod));
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  await main();
}
