// WebMCP tools (https://webmachinelearning.github.io/webmcp/, CAR-217): what a
// visitor can do on caramel.video, offered to an AI agent working in their
// browser. Read-only: each tool answers what the page already shows.
// The data of the comparison pages and of the changelog is loaded only when an
// agent calls the tool, so the pages stay as light as before.
import LATEST from "../data/latest.json";
import { GITHUB_URL, INSTALL_TARGETS, SITE_URL } from "./site";

interface ModelContextTool {
  name: string;
  title?: string;
  description: string;
  inputSchema?: object;
  execute: (input: Record<string, unknown>) => Promise<unknown>;
  annotations?: { readOnlyHint?: boolean };
}

interface ModelContext {
  registerTool(tool: ModelContextTool, options?: { signal?: AbortSignal }): Promise<void> | void;
}

/** document.modelContext, or navigator.modelContext in older Chrome builds. */
function modelContext(): ModelContext | null {
  const fromDocument = (document as Document & { modelContext?: ModelContext }).modelContext;
  const fromNavigator = (navigator as Navigator & { modelContext?: ModelContext }).modelContext;
  return fromDocument ?? fromNavigator ?? null;
}

const SYSTEMS = INSTALL_TARGETS.map((t) => t.id);
const SERVERS = ["plex", "jellyfin", "emby"] as const;

const TOOLS: ModelContextTool[] = [
  {
    name: "get_install_command",
    title: "Install command",
    description:
      "Returns the one line that installs the Caramel media server on macOS, Windows or Linux, or the Package Center source for a Synology NAS, with how to use it and whether that system is published yet.",
    inputSchema: {
      type: "object",
      properties: { system: { type: "string", enum: SYSTEMS, description: "The user's system." } },
      required: ["system"],
    },
    annotations: { readOnlyHint: true },
    async execute(input) {
      const target = INSTALL_TARGETS.find((t) => t.id === input.system);
      if (!target) return { error: `Unknown system. Use one of: ${SYSTEMS.join(", ")}.` };
      return {
        system: target.label,
        kind: target.id === "synology" ? "package-source" : "command",
        value: target.command,
        howTo: target.note,
        available: !target.comingSoon,
        ...(target.comingSoon ? { status: target.comingSoon } : {}),
      };
    },
  },
  {
    name: "get_releases",
    title: "Caramel releases",
    description:
      "Lists the newest Caramel releases with their date, title and notes, newest first. The latest stable version is given first.",
    inputSchema: {
      type: "object",
      properties: {
        limit: { type: "integer", minimum: 1, maximum: 20, description: "How many releases to list (default 3)." },
        includeBetas: { type: "boolean", description: "Include beta releases (default true)." },
      },
    },
    annotations: { readOnlyHint: true },
    async execute(input) {
      const { default: releases } = await import("../data/releases.json");
      const limit = Math.min(Math.max(Number(input.limit) || 3, 1), 20);
      const list = releases
        .filter((r) => input.includeBetas !== false || !r.prerelease)
        .slice(0, limit)
        .map((r) => ({
          version: r.version,
          channel: r.prerelease ? "beta" : "stable",
          date: r.date,
          title: r.title,
          url: r.url,
          notes: [...r.intro, ...r.sections.flatMap((s) => s.items.map((item) => `${s.heading}: ${item}`))],
        }));
      return {
        latestStable: LATEST.version,
        changelog: `${SITE_URL}/changelog`,
        allReleases: `${GITHUB_URL}/releases`,
        releases: list,
      };
    },
  },
  {
    name: "compare_caramel",
    title: "Compare Caramel",
    description:
      "Compares Caramel with Plex, Jellyfin or Emby, line by line (price, picture, sound, apps, footprint), with who should pick which and the sources checked.",
    inputSchema: {
      type: "object",
      properties: { server: { type: "string", enum: SERVERS, description: "The media server to compare with." } },
      required: ["server"],
    },
    annotations: { readOnlyHint: true },
    async execute(input) {
      const { COMPETITORS, COMPARED_ON } = await import("./alternatives");
      const c = COMPETITORS.find((x) => x.slug === input.server);
      if (!c) return { error: `Unknown server. Use one of: ${SERVERS.join(", ")}.` };
      return {
        page: `${SITE_URL}/alternative/${c.slug}`,
        checkedOn: COMPARED_ON,
        pickCaramelIf: c.pickCaramel,
        [`stayWith${c.name}If`]: c.stay,
        comparison: c.groups.map((g) => ({
          group: g.title,
          rows: g.rows.map((r) => ({ topic: r.label, caramel: r.caramel, [c.slug]: r.other })),
        })),
        sources: c.sources,
      };
    },
  },
];

/** Registers the tools once per page load. Returns a function that removes them. */
export function registerWebMcpTools(): () => void {
  const context = modelContext();
  if (!context) return () => {};
  const controller = new AbortController();
  for (const tool of TOOLS) {
    try {
      Promise.resolve(context.registerTool(tool, { signal: controller.signal })).catch(() => {});
    } catch {
      // A browser with an older WebMCP shape: the site works the same without it.
    }
  }
  return () => controller.abort();
}
