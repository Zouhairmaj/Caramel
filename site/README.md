# Caramel Companion Site (`site/` — `caramel.video`)

Landing page, changelog and one-line installers of Caramel, built with **TanStack Start** on **Cloudflare Workers**.

- Pages (`src/routes/`): `/` and `/changelog`, prerendered to static HTML at build time (`vite.config.ts`).
- `/changelog` shows the English part of the GitHub release notes. `scripts/build-data.mjs` fetches them
  before each build and keeps the last snapshot in `src/data/releases.json` when GitHub cannot be reached.
- `/install`: `install.sh` for `curl … | sh` (macOS), `install.ps1` for PowerShell's `irm … | iex` (Windows, coming soon).
- `/synology`: Synology Package Center source (`src/synology.ts`).
- AI agents (`src/agents.ts`, `scripts/build-agent-files.mjs`): a Markdown copy of each page
  (`/changelog.md`…, also answered to `Accept: text/markdown`), `Link` headers to it and to `/llms.txt`,
  Content Signals in `robots.txt`, the skill index `/.well-known/agent-skills/index.json`
  (skill in `src/agent-skills/`) and read-only WebMCP tools (`src/lib/webmcp.ts`).
  Every other `/.well-known/` address is a 404: no API, MCP server or OAuth to describe.
- SEO: per-page title, description, canonical, Open Graph and Twitter tags (`src/lib/seo.ts`), JSON-LD,
  `public/robots.txt`, `public/sitemap.xml` (written by `build-data.mjs`), share image `public/og/caramel-home.png`.
- Texts and figures live in `src/lib/site.ts`. No made-up numbers: check a figure before adding it.

```sh
pnpm install
pnpm dev        # http://localhost:3000
pnpm build      # data + prerendered pages in .cloudflare/output/
pnpm deploy     # needs the maintainer's go-ahead: the site is public
```
