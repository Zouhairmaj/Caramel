import handler from "@tanstack/react-start/server-entry";
import { handleInstallScript, isInstallPath, wantsPowerShell } from "./install";
import { handleSynologyFeed, isSynologyFeedPath, readRequestParams } from "./synology";
import { handleWellKnown, isWellKnownPath, serveAsset } from "./agents";
import { handleUpdates, isUpdatesPath, recordUsage, cleanField, type UsageDataset } from "./updates";

interface Env {
  /** Prerendered pages and public files (cloudflare.config.ts, "assets"). */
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
      if (request.method === "GET" || request.method === "POST") {
        // DSM sends its processor and channel (query or form); nothing else it
        // sends is kept. A copy is read so the feed still gets the body.
        const params = await readRequestParams(request.clone(), url);
        recordUsage(env.USAGE, "synology", {
          os: "synology",
          arch: cleanField(params.get("arch")),
          version: "unknown",
          channel: cleanField(params.get("package_update_channel")),
        });
      }
      return handleSynologyFeed(request, url);
    }
    if (isInstallPath(url.pathname)) {
      if (request.method === "GET") {
        // Counts script downloads, browsers and bots included.
        recordUsage(env.USAGE, "install", {
          os: wantsPowerShell(request, url.pathname) ? "windows" : "unix",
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
