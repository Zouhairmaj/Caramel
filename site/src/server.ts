import handler from "@tanstack/react-start/server-entry";
import { handleInstallScript, isInstallPath } from "./install";
import { handleSynologyFeed, isSynologyFeedPath } from "./synology";

export default {
  async fetch(request: Request): Promise<Response> {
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
    return handler.fetch(request);
  },
};
