import handler from "@tanstack/react-start/server-entry";
import { handleInstallScript, isInstallPath } from "./install";
import { handleSynologyFeed, isSynologyFeedPath } from "./synology";
import { handleWellKnown, isWellKnownPath, serveAsset } from "./agents";

interface Env {
  /** Prerendered pages and public files (wrangler.jsonc, "assets"). */
  ASSETS?: { fetch(request: Request): Promise<Response> };
}

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    const url = new URL(request.url);
    if (url.hostname === "www.caramel.video") {
      url.hostname = "caramel.video";
      return Response.redirect(url.toString(), 301);
    }
    if (isSynologyFeedPath(url.pathname)) {
      return handleSynologyFeed(request, url);
    }
    if (isInstallPath(url.pathname)) {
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
