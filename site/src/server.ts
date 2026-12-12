import handler from "@tanstack/react-start/server-entry";
import { handleInstallScript, isInstallPath } from "./install";
import { handleSynologyFeed, isSynologyFeedPath } from "./synology";
import { handleWellKnown, isWellKnownPath, serveAsset } from "./agents";
import { handleUpdates, isUpdatesPath, recordUsage, cleanField, type UsageDataset } from "./updates";

interface Env {
  /** Prerendered pages and public files (wrangler.jsonc, "assets"). */
  ASSETS?: { fetch(request: Request): Promise<Response> };
  /** Count of update checks, feed reads and installs (updates.ts, CAR-282). */
  USAGE?: UsageDataset;
}

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    const url = new URL(request.url);
    if (url.hostname === "www.caramel.video") {
      url.hostname = "caramel.video";
      return Response.redirect(url.toString(), 301);
    }
    if (isUpdatesPath(url.pathname)) {
      return handleUpdates(request, url, env.USAGE);
    }
    if (isSynologyFeedPath(url.pathname)) {
      // DSM sends its processor and channel; nothing else it sends is kept.
      await recordUsage(env.USAGE, request, "synology", {
        os: "synology",
        arch: cleanField(url.searchParams.get("arch")),
        version: "unknown",
        channel: cleanField(url.searchParams.get("package_update_channel")),
      });
      return handleSynologyFeed(request, url);
    }
    if (isInstallPath(url.pathname)) {
      if (request.method === "GET") {
        const windows =
          url.pathname === "/install.ps1" ||
          (url.pathname === "/install" && /PowerShell\//i.test(request.headers.get("user-agent") ?? ""));
        await recordUsage(env.USAGE, request, "install", {
          os: windows ? "windows" : "unix",
          arch: "unknown",
          version: "unknown",
        });
      }
      return handleInstallScript(request);
    }
    if (isWellKnownPath(url.pathname)) {
      return handleWellKnown(request, url);
    }
    // Static first: prerendered HTML, images, fonts, sitemap. Anything else
    // (an unknown path) is rendered by TanStack Start, which answers the 404 page.
    if (env.ASSETS && (request.method === "GET" || request.method === "HEAD")) {
      // Pages also answer Markdown to agents and carry Link headers (agents.ts).
      const asset = await serveAsset(request, url, env.ASSETS);
      if (asset.status !== 404) return asset;
    }
    return handler.fetch(request);
  },
};
