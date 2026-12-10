import { defineConfig } from "vite";
import { cloudflare } from "@cloudflare/vite-plugin";
import { tanstackStart } from "@tanstack/react-start/plugin/vite";
import viteReact from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";
import { DOC_PAGES } from "./src/lib/docs";

export default defineConfig({
  plugins: [
    cloudflare({ viteEnvironment: { name: "ssr" } }),
    tanstackStart({
      // Every page is rendered to static HTML at build time (SEO, speed). The
      // Worker still answers /install, /synology and anything not prerendered.
      prerender: {
        enabled: true,
        crawlLinks: true,
        autoSubfolderIndex: false,
        failOnError: true,
      },
      pages: [
        { path: "/" },
        { path: "/changelog" },
        { path: "/alternative" },
        { path: "/alternative/plex" },
        { path: "/alternative/jellyfin" },
        { path: "/alternative/emby" },
        // Documentation (CAR-218).
        ...DOC_PAGES.map((p) => ({ path: p.path })),
      ],
    }),
    tailwindcss(),
    viteReact(),
  ],
});
