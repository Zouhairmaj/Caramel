// Update check of the Caramel apps, through the site (CAR-282).
//
//   GET /api/updates/v1/<os>/<arch>/<version>
//
// The app (crates/caramel-server/src/updates.rs) used to ask GitHub for the
// releases list directly. It now asks here first: the answer is GitHub's list,
// unchanged (cached 5 minutes), and the app falls back to GitHub if this fails.
// Download and release-page addresses are still checked by the app against
// GitHub's own hosts.
//
// Why: counting how many Caramel apps run, without telemetry. The request
// carries the system, processor and version in the path (the version was
// already in the User-Agent) and, on an app's first check of each UTC day
// only, `?daily=1`. One data point per request goes to Workers Analytics
// Engine (kept 3 months by Cloudflare): kind, system, processor, version,
// channel and that daily flag. No IP address, no hash of it, no identifier:
// every app sends the same thing. Apps running on a given day = points with
// the daily flag that day (an app restarted during the day counts again).
//
// The Synology feed (synology.ts) and /install (install.ts) record the same
// kind of point, so the three ways Caramel is reached are counted alike.

const GITHUB_RELEASES_URL =
  "https://api.github.com/repos/Zouhairmaj/caramel/releases?per_page=30";

const PREFIX = "/api/updates/v1/";

/** Workers Analytics Engine binding (wrangler.jsonc, "analytics_engine_datasets"). */
export interface UsageDataset {
  writeDataPoint(point: { blobs?: string[]; doubles?: number[]; indexes?: string[] }): void;
}

export type UsageKind = "app" | "synology" | "install";

export function isUpdatesPath(pathname: string): boolean {
  return pathname.startsWith(PREFIX);
}

/** Keeps a path field short and plain: letters, digits, `.`, `-`, `_`, `+`. */
export function cleanField(raw: string | null | undefined): string {
  return (raw ?? "").replace(/[^A-Za-z0-9._+-]/g, "").slice(0, 40) || "unknown";
}

/** `<os>/<arch>/<version>` from the path, `undefined` when it has another shape. */
export function parseUpdatesPath(
  pathname: string,
): { os: string; arch: string; version: string } | undefined {
  const parts = pathname.slice(PREFIX.length).split("/");
  if (parts.length !== 3 || parts.some((part) => part === "")) {
    return undefined;
  }
  const [os, arch, version] = parts.map((part) => cleanField(decodeURIComponentSafe(part)));
  return { os, arch, version };
}

function decodeURIComponentSafe(raw: string): string {
  try {
    return decodeURIComponent(raw);
  } catch {
    return raw;
  }
}

/** Records one request. Never throws: counting must not break an answer. */
export function recordUsage(
  dataset: UsageDataset | undefined,
  kind: UsageKind,
  fields: { os: string; arch: string; version: string; channel?: string; daily?: boolean },
): void {
  if (!dataset) return;
  try {
    dataset.writeDataPoint({
      // blob1..blob6: kind, os, arch, version, channel, "daily" or "".
      blobs: [
        kind,
        fields.os,
        fields.arch,
        fields.version,
        fields.channel ?? "",
        fields.daily ? "daily" : "",
      ],
      doubles: [1],
      indexes: [kind],
    });
  } catch {
    // Analytics Engine unavailable: the answer still goes out.
  }
}

export async function handleUpdates(
  request: Request,
  url: URL,
  dataset: UsageDataset | undefined,
): Promise<Response> {
  if (request.method !== "GET" && request.method !== "HEAD") {
    return new Response("Method Not Allowed", { status: 405, headers: { allow: "GET, HEAD" } });
  }
  const fields = parseUpdatesPath(url.pathname);
  if (!fields) {
    return new Response("Not Found", { status: 404 });
  }
  const daily = url.searchParams.get("daily") === "1";

  let upstream: Response;
  try {
    upstream = await fetch(GITHUB_RELEASES_URL, {
      headers: {
        "User-Agent": "caramel-update-proxy",
        Accept: "application/vnd.github+json",
      },
      cf: { cacheTtl: 300, cacheEverything: true },
    } as RequestInit);
  } catch {
    recordUsage(dataset, "app", { ...fields, daily: false });
    return new Response("Bad Gateway", { status: 502 });
  }
  if (!upstream.ok) {
    // The app then asks GitHub itself and sends `daily=1` again next time: the
    // request is counted, the daily flag only once an answer goes back.
    recordUsage(dataset, "app", { ...fields, daily: false });
    return new Response("Bad Gateway", { status: 502 });
  }
  // Read the whole answer before counting the daily flag: if reading fails, the app
  // gets no list and sends `daily=1` again, so it must not be counted twice.
  let body: string;
  try {
    body = await upstream.text();
  } catch {
    recordUsage(dataset, "app", { ...fields, daily: false });
    return new Response("Bad Gateway", { status: 502 });
  }
  recordUsage(dataset, "app", { ...fields, daily });
  return new Response(request.method === "HEAD" ? null : body, {
    headers: {
      "content-type": "application/json; charset=utf-8",
      "cache-control": "no-store",
      "x-content-type-options": "nosniff",
    },
  });
}
