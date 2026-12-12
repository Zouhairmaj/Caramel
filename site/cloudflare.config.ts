// Cloudflare Worker of caramel.video, read by @cloudflare/vite-plugin 2 and by
// `cf deploy` (it replaces wrangler.jsonc, which the plugin no longer reads).
import { bindings, defineConfig } from "cf/config";

export default defineConfig({
  accountId: "41b9b9ff2137fd7df2381353c507f439",
  worker: {
    name: "caramel-site",
    compatibilityDate: "2026-12-04",
    compatibilityFlags: ["nodejs_compat"],
    entrypoint: "./src/server.ts",
    // The Worker runs first so www.caramel.video is redirected before any page is
    // served; it then hands prerendered pages and files to the ASSETS binding.
    assets: {
      runWorkerFirst: true,
      htmlHandling: "auto-trailing-slash",
      notFoundHandling: "none",
    },
    domains: ["caramel.video", "www.caramel.video"],
    env: {
      ASSETS: bindings.assets(),
      // Counts update checks, Synology feed reads and /install downloads, without
      // IP addresses, hashes of them or identifiers (src/updates.ts, CAR-282).
      // Created on first write.
      USAGE: bindings.analyticsEngineDataset({ name: "caramel_usage" }),
    },
  },
});
