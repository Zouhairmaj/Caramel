// Files for AI agents, written after `vite build` (CAR-217).
//
// 1. A Markdown copy of every prerendered page, next to its HTML:
//    index.html -> index.md, changelog.html -> changelog.md…
//    The Worker (src/agents.ts) answers it to `Accept: text/markdown`, and it is
//    also reachable directly (https://caramel.video/changelog.md).
//    Only <main> is converted: navigation and footer are the same on every page.
// 2. llms.txt (https://llmstxt.org): what Caramel is and a link to
//    the Markdown copy of each page.
//
// The text comes from the built HTML, so the Markdown always says the same
// thing as the page. Tabs (the Install page of the docs) are all in the HTML,
// so every system is in the Markdown.
import { access, readFile, readdir, writeFile } from "node:fs/promises";
import { dirname, join, relative } from "node:path";
import { fileURLToPath } from "node:url";
import TurndownService from "turndown";
import { INSTALL_TARGETS, SITE_URL } from "../src/lib/site.ts";

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..");
// Static assets of the Worker in the Build Output written by @cloudflare/vite-plugin 2.
const ASSETS_DIR = join(ROOT, ".cloudflare/output/v1/workers/default/assets");

/** Every .html file of the build, as paths relative to the assets folder of the build. */
async function htmlFiles(dir = ASSETS_DIR) {
  const out = [];
  for (const entry of await readdir(dir, { withFileTypes: true })) {
    const full = join(dir, entry.name);
    if (entry.isDirectory()) out.push(...(await htmlFiles(full)));
    else if (entry.name.endsWith(".html")) out.push(relative(ASSETS_DIR, full));
  }
  return out.sort();
}

/** "/", "/changelog", "/alternative/plex" for index.html, changelog.html… */
export function pagePath(file) {
  const name = file.replace(/\.html$/, "");
  return name === "index" ? "/" : `/${name}`;
}

const decode = (text) =>
  text
    .replace(/&quot;/g, '"')
    .replace(/&#x27;|&#39;/g, "'")
    .replace(/&lt;/g, "<")
    .replace(/&gt;/g, ">")
    .replace(/&amp;/g, "&");

function meta(html, attr, name) {
  const tag = html.match(new RegExp(`<meta[^>]*${attr}="${name}"[^>]*>`))?.[0];
  return tag ? decode(tag.match(/content="([^"]*)"/)?.[1] ?? "") : "";
}

function installList() {
  return INSTALL_TARGETS.map((t) => {
    const status = t.comingSoon ? ` ${t.comingSoon}` : "";
    const line = t.id === "synology" ? `Package source: \`${t.command}\`` : `\`${t.command}\``;
    return `- **${t.label}**: ${line}. ${t.note}${status}`;
  }).join("\n");
}

function converter() {
  const td = new TurndownService({ headingStyle: "atx", codeBlockStyle: "fenced", bulletListMarker: "-" });

  td.remove(["script", "style", "svg", "button", "noscript", "source"]);
  td.addRule("decorative-images", {
    filter: (node) => node.nodeName === "IMG" && !node.getAttribute("alt"),
    replacement: () => "",
  });
  td.addRule("hidden", {
    filter: (node) => node.getAttribute?.("aria-hidden") === "true" || node.classList?.contains("sr-only"),
    replacement: () => "",
  });
  // Badges and dates set side by side with CSS ("0.3.1", "Stable", "Dec 9")
  // need a separator once the CSS is gone.
  td.addRule("side-by-side", {
    filter: (node) => {
      if (node.nodeName !== "SPAN" && node.nodeName !== "TIME") return false;
      let before = node.previousSibling;
      while (before?.nodeType === 1 && before.textContent.trim() === "" && before.getAttribute("aria-hidden") !== "true") {
        before = before.previousSibling;
      }
      return (
        before?.nodeType === 1 &&
        before.getAttribute("aria-hidden") !== "true" &&
        before.textContent.trim() !== "" &&
        !/[,;:]$/.test(before.textContent.trim())
      );
    },
    // A span that starts with its own punctuation (", #190") keeps it.
    replacement: (content) => {
      const text = content.trim();
      if (!text) return "";
      return /^[,;:.)]/.test(text) ? text : ` · ${text}`;
    },
  });
  // Figures (<dl>): the page shows the value above its label, the HTML has
  // the label first. Markdown: "- **value** label".
  td.addRule("figures", {
    filter: ["dl"],
    replacement: (_content, node) => {
      const items = [];
      let label = "";
      for (const child of Array.from(node.querySelectorAll("dt, dd"))) {
        const text = td.turndown(child.innerHTML).replace(/\s+/g, " ").trim();
        if (child.nodeName === "DT") label = text;
        else items.push(`- **${text}** ${label.replace(/^\*\*|\*\*$/g, "")}`);
      }
      return `\n\n${items.join("\n")}\n\n`;
    },
  });
  // Links and pictures with full addresses: the Markdown is read out of the page.
  const absolute = (href) => (href.startsWith("/") ? `${SITE_URL}${href}` : href);
  td.addRule("links", {
    filter: (node) => node.nodeName === "A" && node.getAttribute("href"),
    replacement: (content, node) => (content.trim() ? `[${content.trim()}](${absolute(node.getAttribute("href"))})` : ""),
  });
  td.addRule("images", {
    filter: (node) => node.nodeName === "IMG" && node.getAttribute("alt"),
    replacement: (_content, node) => `![${node.getAttribute("alt")}](${absolute(node.getAttribute("src") ?? "")})`,
  });
  // Tables as GitHub tables. A row with one cell spanning the table (a group
  // title) becomes a bold row.
  const cell = (node) =>
    td
      .turndown(node.innerHTML)
      .replace(/\n+/g, " ")
      .replace(/\|/g, "\\|")
      .trim();
  td.addRule("table", {
    filter: ["table"],
    replacement: (_content, node) => {
      const rows = Array.from(node.querySelectorAll("tr"));
      const width = Math.max(...rows.map((r) => r.children.length));
      const lines = rows.map((row) => {
        const cells = Array.from(row.children);
        if (cells.length === 1 && width > 1) {
          return `| **${cell(cells[0])}** |${" |".repeat(width - 1)}`;
        }
        const texts = cells.map(cell);
        while (texts.length < width) texts.push("");
        return `| ${texts.join(" | ")} |`;
      });
      lines.splice(1, 0, `|${" --- |".repeat(width)}`);
      return `\n\n${lines.join("\n")}\n\n`;
    },
  });
  // "#" links next to the docs titles: only for people. Added last because
  // Turndown tries the newest rule first (it must beat "links").
  td.addRule("anchor-links", {
    filter: (node) => node.hasAttribute?.("data-anchor"),
    replacement: () => "",
  });
  return td;
}

function toMarkdown(html, path) {
  const title = decode(html.match(/<title>([^<]*)<\/title>/)?.[1] ?? "");
  const description = meta(html, "name", "description");
  const main = html.match(/<main[^>]*>([\s\S]*)<\/main>/)?.[1];
  if (!main) throw new Error(`${path}: no <main> element`);
  // Separators hidden from screen readers (breadcrumb "/") would break the
  // numbering of lists: dropped before the conversion.
  const visible = main.replace(/<li[^>]*aria-hidden="true"[^>]*>[\s\S]*?<\/li>/g, "");
  const body = converter()
    .turndown(visible)
    .replace(/\n{3,}/g, "\n\n")
    .trim();
  const url = `${SITE_URL}${path}`;
  const yaml = (s) => JSON.stringify(s);
  return `---\ntitle: ${yaml(title)}\ndescription: ${yaml(description)}\nurl: ${yaml(url)}\n---\n\n${body}\n`;
}

function llmsTxt(pages) {
  const home = pages.find((p) => p.path === "/");
  const others = pages.filter((p) => p.path !== "/");
  const line = (p) => `- [${p.title}](${SITE_URL}${p.mdPath}): ${p.description}`;
  return `# Caramel

> ${home?.description ?? ""}

Caramel is a free, open-source media server written in Rust (MIT licence). It runs on a Mac, a Synology NAS or any computer that builds it from source, and plays films and shows in its own web app and in Jellyfin apps such as Infuse. Every page of this site is also available as Markdown: add \`.md\` to its address or send \`Accept: text/markdown\`.

## Pages

${line(home)}
${others.map(line).join("\n")}

## Install

${installList()}

## Elsewhere

- [Source code and README](https://github.com/Zouhairmaj/caramel): build from source, options, what is not there yet
- [Releases](https://github.com/Zouhairmaj/caramel/releases): downloads and full release notes
- [Feature list, with a page per feature that says where it lives in the code](https://github.com/Zouhairmaj/caramel/blob/alpha/docs/FEATURES.md)
- [Agent skill: install Caramel and connect a player](${SITE_URL}/.well-known/agent-skills/install-caramel/SKILL.md)
`;
}

async function main() {
  try {
    await access(ASSETS_DIR);
  } catch {
    throw new Error(`No build output in ${ASSETS_DIR}: run vite build first, or update this path if the Cloudflare Vite plugin moved it.`);
  }
  const pages = [];
  for (const file of await htmlFiles()) {
    const html = await readFile(join(ASSETS_DIR, file), "utf8");
    if (/<meta name="robots" content="noindex/.test(html)) continue;
    const path = pagePath(file);
    const mdFile = file.replace(/\.html$/, ".md");
    const markdown = toMarkdown(html, path);
    await writeFile(join(ASSETS_DIR, mdFile), markdown);
    pages.push({
      path,
      mdPath: `/${mdFile}`,
      title: decode(html.match(/<title>([^<]*)<\/title>/)?.[1] ?? path),
      description: meta(html, "name", "description"),
    });
    console.log(`[agents] ${path} -> ${mdFile} (${markdown.length} bytes)`);
  }
  await writeFile(join(ASSETS_DIR, "llms.txt"), llmsTxt(pages));
  console.log(`[agents] llms.txt (${pages.length} pages)`);
}

await main();
