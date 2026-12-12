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
// carries nothing new: the system, processor and version in the path, which
// the User-Agent already gave. One data point per request goes to Workers
// Analytics Engine (kept 3 months by Cloudflare). It holds no IP address and
// no identifier: only the path fields and a 16-bit bucket of a hash of the
// day and the address. A bucket stands for about 65,000 IPv4 addresses and
// changes every day, so it can't point at anyone or follow anyone from one day
// to the next; counting distinct buckets per day still estimates how many
// different places asked (linear counting, accurate up to tens of thousands).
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

/**
 * 16-bit bucket (4 hex digits) of SHA-256("<UTC day>:<address>"). Not an
 * identifier: about 65,000 IPv4 addresses share each bucket, and the same
 * address lands in another bucket the next day.
 */
export async function dailyBucket(address: string, now: Date = new Date()): Promise<string> {
  const day = now.toISOString().slice(0, 10);
  const digest = await crypto.subtle.digest(
    "SHA-256",
    new TextEncoder().encode(`${day}:${address}`),
  );
  const bytes = new Uint8Array(digest);
  return [bytes[0], bytes[1]].map((b) => b.toString(16).padStart(2, "0")).join("");
}

/** Records one request. Never throws: counting must not break an answer. */
export async function recordUsage(
  dataset: UsageDataset | undefined,
  request: Request,
  kind: UsageKind,
  fields: { os: string; arch: string; version: string; channel?: string },
): Promise<void> {
  if (!dataset) return;
  try {
    const address = request.headers.get("cf-connecting-ip") ?? "";
    const bucket = address ? await dailyBucket(address) : "none";
    dataset.writeDataPoint({
      // blob1..blob6: kind, os, arch, version, channel, daily bucket.
      blobs: [kind, fields.os, fields.arch, fields.version, fields.channel ?? "", bucket],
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
  await recordUsage(dataset, request, "app", fields);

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
    return new Response("Bad Gateway", { status: 502 });
  }
  if (!upstream.ok) {
    // The app then asks GitHub itself.
    return new Response("Bad Gateway", { status: 502 });
  }
  const body = await upstream.text();
  return new Response(request.method === "HEAD" ? null : body, {
    headers: {
      "content-type": "application/json; charset=utf-8",
      "cache-control": "no-store",
      "x-content-type-options": "nosniff",
    },
  });
}
