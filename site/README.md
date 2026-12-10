# Caramel Companion Site (`site/` — `caramel.video`)

Landing page, changelog and one-line installers of Caramel, built with **TanStack Start** on **Cloudflare Workers**.

- Pages (`src/routes/`): `/` and `/changelog`, prerendered to static HTML at build time (`vite.config.ts`).
- `/changelog` shows the English part of the GitHub release notes. `scripts/build-data.mjs` fetches them
  before each build and keeps the last snapshot in `src/data/releases.json` when GitHub cannot be reached.
- `/install`: `install.sh` for `curl … | sh` (macOS), `install.ps1` for PowerShell's `irm … | iex` (Windows, coming soon).
- `/synology`: Synology Package Center source (`src/synology.ts`).
- SEO: per-page title, description, canonical, Open Graph and Twitter tags (`src/lib/seo.ts`), JSON-LD,
  `public/robots.txt`, `public/sitemap.xml` (written by `build-data.mjs`), share image `public/og/caramel.png`.
- Texts and figures live in `src/lib/site.ts`. No made-up numbers: check a figure before adding it.

```sh
pnpm install
pnpm dev        # http://localhost:3000
pnpm build      # data + prerendered pages in dist/
pnpm deploy     # needs Zouhair's go-ahead: the site is public
```
