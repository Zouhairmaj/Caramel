// What caramel.video offers AI agents (CAR-217), next to the pages for people:
//
// - `Accept: text/markdown` on a page answers its Markdown copy (written at
//   build time by scripts/build-agent-files.mjs), HTML stays the default.
// - Every page carries `Link` headers (RFC 8288) to its Markdown copy and to
//   /llms.txt.
// - /.well-known/agent-skills/index.json (Agent Skills Discovery RFC v0.2.0)
//   lists one real skill: installing Caramel and connecting a player.
// - Any other /.well-known/ address answers a plain 404: the site has no API,
//   MCP server or OAuth to describe there.
import installSkill from "./agent-skills/install-caramel/SKILL.md?raw";

interface Assets {
  fetch(request: Request): Promise<Response>;
}

const SKILLS_PREFIX = "/.well-known/agent-skills/";
const SKILLS = [{ name: "install-caramel", text: installSkill }];

/** The `description:` line of a SKILL.md front matter. */
function skillDescription(text: string): string {
  return text.match(/^description:\s*(.+)$/m)?.[1]?.trim() ?? "";
}

async function sha256(text: string): Promise<string> {
  const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(text));
  return Array.from(new Uint8Array(digest), (b) => b.toString(16).padStart(2, "0")).join("");
}

export function isWellKnownPath(pathname: string): boolean {
  return pathname.startsWith("/.well-known/");
}

export async function handleWellKnown(request: Request, url: URL): Promise<Response> {
  const head = request.method === "HEAD";
  if (request.method !== "GET" && !head) {
    return new Response("Method Not Allowed", { status: 405, headers: { allow: "GET, HEAD" } });
  }
  const common = {
    "cache-control": "public, max-age=3600",
    "access-control-allow-origin": "*",
    "x-content-type-options": "nosniff",
  };
  if (url.pathname === `${SKILLS_PREFIX}index.json`) {
    const index = {
      $schema: "https://schemas.agentskills.io/discovery/0.2.0/schema.json",
      skills: await Promise.all(
        SKILLS.map(async (skill) => ({
          name: skill.name,
          type: "skill-md",
          description: skillDescription(skill.text),
          url: `${url.origin}${SKILLS_PREFIX}${skill.name}/SKILL.md`,
          digest: `sha256:${await sha256(skill.text)}`,
        })),
      ),
    };
    return new Response(head ? null : JSON.stringify(index, null, 2), {
      headers: { ...common, "content-type": "application/json; charset=utf-8" },
    });
  }
  const skill = SKILLS.find((s) => url.pathname === `${SKILLS_PREFIX}${s.name}/SKILL.md`);
  if (skill) {
    return new Response(head ? null : skill.text, {
      headers: { ...common, "content-type": "text/markdown; charset=utf-8" },
    });
  }
  return new Response(head ? null : "Not Found", {
    status: 404,
    headers: { "content-type": "text/plain; charset=utf-8", "cache-control": "public, max-age=300" },
  });
}

/** Quality of a media type in an Accept header (0 when absent, wildcards ignored). */
function quality(accept: string, type: string): number {
  for (const part of accept.split(",")) {
    const [name, ...params] = part.trim().split(";");
    if (name.trim().toLowerCase() !== type) continue;
    const q = params.map((p) => p.trim().toLowerCase()).find((p) => p.startsWith("q="));
    const value = q ? Number.parseFloat(q.slice(2)) : 1;
    return Number.isFinite(value) ? value : 0;
  }
  return 0;
}

/** True when the client asks for Markdown at least as much as for HTML. */
export function prefersMarkdown(accept: string | null): boolean {
  if (!accept) return false;
  const markdown = quality(accept, "text/markdown");
  if (markdown === 0) return false;
  // HTML is also accepted through "text/*" or "*/*" when not named.
  const html = accept.toLowerCase().includes("text/html")
    ? quality(accept, "text/html")
    : Math.max(quality(accept, "text/*"), quality(accept, "*/*"));
  return markdown >= html;
}

/** "/" -> "/index.md", "/changelog" -> "/changelog.md"; null for files. */
export function markdownPath(pathname: string): string | null {
  const path = pathname.replace(/\/+$/, "") || "/";
  if (path === "/") return "/index.md";
  if (/\.[a-z0-9]+$/i.test(path)) return null;
  return `${path}.md`;
}

function linkHeader(mdPath: string): string {
  return [
    `<${mdPath}>; rel="alternate"; type="text/markdown"`,
    `</llms.txt>; rel="describedby"; type="text/plain"`,
  ].join(", ");
}

function addVary(headers: Headers, value: string) {
  const current = headers.get("vary");
  if (!current) headers.set("vary", value);
  else if (!current.toLowerCase().split(/\s*,\s*/).includes(value.toLowerCase())) headers.set("vary", `${current}, ${value}`);
}

/**
 * Serves a page or a file from the static assets, with the agent extras.
 * Returns the assets' 404 untouched so the caller can render the 404 page.
 */
export async function serveAsset(request: Request, url: URL, assets: Assets): Promise<Response> {
  const mdPath = markdownPath(url.pathname);

  if (mdPath && prefersMarkdown(request.headers.get("accept"))) {
    // Always GET: the token count needs the body, even for a HEAD request.
    const markdown = await assets.fetch(new Request(new URL(mdPath, url)));
    if (markdown.ok) {
      const text = await markdown.text();
      const headers = new Headers(markdown.headers);
      headers.set("content-type", "text/markdown; charset=utf-8");
      // Same estimate as Cloudflare's Markdown for Agents: bytes / 4.
      headers.set("x-markdown-tokens", String(Math.floor(new TextEncoder().encode(text).length / 4)));
      headers.set("link", linkHeader(mdPath));
      headers.delete("content-length");
      headers.delete("etag");
      addVary(headers, "Accept");
      return new Response(request.method === "HEAD" ? null : text, { status: 200, headers });
    }
  }

  const response = await assets.fetch(request);
  const type = response.headers.get("content-type") ?? "";
  if (mdPath && response.ok && type.startsWith("text/html")) {
    const headers = new Headers(response.headers);
    headers.append("link", linkHeader(mdPath));
    addVary(headers, "Accept");
    return new Response(response.body, { status: response.status, statusText: response.statusText, headers });
  }
  if (response.ok && url.pathname.endsWith(".md")) {
    const headers = new Headers(response.headers);
    headers.set("content-type", "text/markdown; charset=utf-8");
    return new Response(response.body, { status: response.status, statusText: response.statusText, headers });
  }
  return response;
}
