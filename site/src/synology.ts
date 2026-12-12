const GITHUB_RELEASES_URL =
  "https://api.github.com/repos/Zouhairmaj/caramel/releases?per_page=30";
// GitHub's newest stable release, whatever the number of betas published after it.
const GITHUB_LATEST_URL =
  "https://api.github.com/repos/Zouhairmaj/caramel/releases/latest";

const PACKAGE_DESCRIPTION =
  "Fast, lightweight open-source media server in Rust (low memory footprint, Direct Play, native MKV/MP4 probe, zero telemetry).";

const PACKAGE_THUMBNAIL = "https://caramel.video/caramel-icon.png";

const ARMV8_ARCHS = new Set([
  "rtd1619b",
  "armv8",
  "armada37xx",
  "rtd1296",
  "aarch64",
]);

const X86_64_ARCHS = new Set([
  "x86_64",
  "apollolake",
  "geminilake",
  "v1000",
  "r1000",
  "epyc7002",
  "broadwell",
  "broadwellnk",
  "denverton",
  "purley",
  "cedarview",
  "avoton",
  "braswell",
  "bromolow",
  "grantley",
]);

type SpkArch = "armv8" | "x86_64";

interface GitHubAsset {
  name: string;
  size: number;
  download_count?: number;
  browser_download_url: string;
}

interface GitHubRelease {
  tag_name: string;
  name?: string | null;
  body?: string | null;
  html_url: string;
  draft: boolean;
  prerelease: boolean;
  assets: GitHubAsset[];
}

// Never add a `beta` key: DSM 7.2 Package Center silently drops any
// third-party entry with `"beta": true` (no Community listing, no update
// offer), even when the user opted into beta versions. Verified on DS223j /
// DSM 7.2.1-69057 Update 14 with A/B feeds. SynoCommunity omits it as well.
interface SynologyPackage {
  package: string;
  version: string;
  dname: string;
  desc: string;
  link: string;
  md5: string;
  size: number;
  maintainer: string;
  maintainer_url: string;
  distributor: string;
  distributor_url: string;
  deppkgs: string | null;
  conflictpkgs: string | null;
  snapshot: string[];
  thumbnail: string[];
  thumbnail_retina: string[];
  startable: string;
  qinst: boolean;
  qstart: boolean;
  qupgrade: boolean;
  download_count: number;
  recent_download_count: number;
  changelog: string;
}

interface SynologyFeedResponse {
  packages: SynologyPackage[];
}

type CloudflareRequestInit = RequestInit & {
  cf?: {
    cacheTtl?: number;
    cacheEverything?: boolean;
  };
};

export function isSynologyFeedPath(pathname: string): boolean {
  return (
    pathname === "/synology" ||
    pathname === "/synology/" ||
    pathname === "/synology/packages.json"
  );
}

export function toDsmVersion(tagName: string): string {
  const raw = tagName.replace(/^v/, "");
  const baseVer = raw.split("-")[0] || raw;
  const betaMatch = raw.match(/-beta\.(\d+)$/);
  if (betaMatch) {
    return `${baseVer}-${betaMatch[1].padStart(4, "0")}`;
  }
  if (/-alpha\.(\d+)$/.test(raw)) {
    return `${baseVer}-0000`;
  }
  return `${baseVer}-1000`;
}

/**
 * Orders two releases newest first by their DSM version (`0.1.0-0010` before
 * `0.1.0-0009`). GitHub's release list is not in version order: it put
 * v0.1.0-beta.10 after v0.1.0-beta.5, so the feed kept serving beta.9.
 */
export function compareDsmVersionsDesc(a: string, b: string): number {
  const parse = (v: string) => {
    const [base, build] = v.split("-");
    const parts = (base ?? "").split(".").map((n) => Number.parseInt(n, 10) || 0);
    return [...parts, Number.parseInt(build ?? "0", 10) || 0];
  };
  const pa = parse(a);
  const pb = parse(b);
  for (let i = 0; i < Math.max(pa.length, pb.length); i += 1) {
    const diff = (pb[i] ?? 0) - (pa[i] ?? 0);
    if (diff !== 0) {
      return diff;
    }
  }
  return 0;
}

function resolveTargetArch(archParam: string): SpkArch | "any" | null {
  const normalized = archParam.trim().toLowerCase();
  if (!normalized) {
    return "any";
  }
  if (ARMV8_ARCHS.has(normalized)) {
    return "armv8";
  }
  if (X86_64_ARCHS.has(normalized)) {
    return "x86_64";
  }
  return null;
}

function findMatchingAsset(
  assets: GitHubAsset[],
  targetArch: SpkArch | "any",
): GitHubAsset | undefined {
  if (targetArch === "armv8") {
    return assets.find((asset) => asset.name.endsWith("-armv8.spk"));
  }
  if (targetArch === "x86_64") {
    return assets.find((asset) => asset.name.endsWith("-x86_64.spk"));
  }
  return (
    assets.find((asset) => asset.name.endsWith("-armv8.spk")) ??
    assets.find((asset) => asset.name.endsWith("-x86_64.spk")) ??
    assets.find((asset) => asset.name.endsWith(".spk"))
  );
}

async function fetchAssetMd5(
  assets: GitHubAsset[],
  spkAsset: GitHubAsset,
): Promise<string> {
  const md5Asset = assets.find((a) => a.name === `${spkAsset.name}.md5`);
  if (!md5Asset) {
    return "";
  }
  try {
    const init: CloudflareRequestInit = {
      headers: { "User-Agent": "caramel-synology-feed" },
      cf: { cacheTtl: 300, cacheEverything: true },
    };
    const resp = await fetch(md5Asset.browser_download_url, init);
    if (!resp.ok) {
      return "";
    }
    const text = (await resp.text()).trim();
    const match = text.match(/^[0-9a-fA-F]{32}/);
    return match ? match[0].toLowerCase() : "";
  } catch {
    return "";
  }
}

function formatChangelog(release: GitHubRelease): string {
  const raw = (release.body ?? "").trim();
  if (!raw) {
    return release.html_url;
  }
  const plain = raw
    .replace(/^#{1,6}\s+/gm, "")
    .replace(/\[([^\]]+)\]\([^)]+\)/g, "$1")
    .replace(/[`*_~]/g, "")
    .replace(/\r\n/g, "\n")
    .replace(/\n{2,}/g, "\n")
    .trim();

  if (!plain) {
    return release.html_url;
  }
  if (plain.length <= 320) {
    return plain;
  }
  return `${plain.slice(0, 317).trimEnd()}...`;
}

export async function readRequestParams(
  request: Request,
  url: URL,
): Promise<URLSearchParams> {
  const params = new URLSearchParams(url.searchParams);
  if (request.method !== "POST") {
    return params;
  }

  const contentType = (request.headers.get("content-type") ?? "").toLowerCase();
  if (contentType.includes("multipart/form-data")) {
    try {
      const formData = await request.formData();
      for (const [key, value] of formData.entries()) {
        if (typeof value === "string") {
          params.set(key, value);
        }
      }
    } catch {
      // Ignore malformed multipart body and fall back to query params.
    }
    return params;
  }

  try {
    const bodyText = await request.text();
    if (bodyText.trim()) {
      const bodyParams = new URLSearchParams(bodyText);
      for (const [key, value] of bodyParams.entries()) {
        params.set(key, value);
      }
    }
  } catch {
    // Ignore unreadable body and fall back to query params.
  }

  return params;
}

function jsonResponse(payload: SynologyFeedResponse, status = 200): Response {
  return new Response(JSON.stringify(payload, null, 2), {
    status,
    headers: {
      "Content-Type": "application/json; charset=utf-8",
      "Cache-Control": "no-cache",
    },
  });
}

async function fetchLatestStable(
  init: CloudflareRequestInit,
  targetArch: SpkArch | "any",
): Promise<{ release: GitHubRelease; asset: GitHubAsset } | undefined> {
  try {
    const upstream = await fetch(GITHUB_LATEST_URL, init);
    if (!upstream.ok) {
      return undefined;
    }
    const release = (await upstream.json()) as GitHubRelease;
    if (!release || release.draft || release.prerelease) {
      return undefined;
    }
    const asset = findMatchingAsset(release.assets ?? [], targetArch);
    return asset ? { release, asset } : undefined;
  } catch {
    return undefined;
  }
}

export async function handleSynologyFeed(
  request: Request,
  url: URL,
): Promise<Response> {
  if (request.method !== "GET" && request.method !== "POST") {
    return new Response(JSON.stringify({ error: "Method Not Allowed" }), {
      status: 405,
      headers: {
        Allow: "GET, POST",
        "Content-Type": "application/json; charset=utf-8",
      },
    });
  }

  const params = await readRequestParams(request, url);
  const archParam = params.get("arch") ?? "";
  const channel = (params.get("package_update_channel") ?? "")
    .trim()
    .toLowerCase();

  const targetArch = resolveTargetArch(archParam);
  if (!targetArch) {
    return jsonResponse({ packages: [] });
  }

  const init: CloudflareRequestInit = {
    headers: {
      "User-Agent": "caramel-synology-feed",
      Accept: "application/vnd.github+json",
    },
    cf: {
      cacheTtl: 300,
      cacheEverything: true,
    },
  };

  let releases: GitHubRelease[];
  try {
    const upstream = await fetch(GITHUB_RELEASES_URL, init);
    if (!upstream.ok) {
      return jsonResponse({ packages: [] }, 502);
    }
    const data: unknown = await upstream.json();
    if (!Array.isArray(data)) {
      return jsonResponse({ packages: [] }, 502);
    }
    releases = data as GitHubRelease[];
  } catch {
    return jsonResponse({ packages: [] }, 502);
  }

  const published = releases
    .filter((release) => !release.draft)
    .sort((a, b) =>
      compareDsmVersionsDesc(toDsmVersion(a.tag_name), toDsmVersion(b.tag_name)),
    );

  const candidates = published
    .map((release) => ({
      release,
      asset: findMatchingAsset(release.assets ?? [], targetArch),
    }))
    .filter(
      (
        entry,
      ): entry is { release: GitHubRelease; asset: GitHubAsset } =>
        Boolean(entry.asset),
    );

  const stableCandidates = candidates.filter(
    ({ release }) => !release.prerelease,
  );

  // Prereleases only reach NAS units that opted into beta versions in
  // Package Center (package_update_channel=beta). Since DSM hides entries
  // flagged `beta`, the feed itself must not serve them to stable devices.
  const includePrereleases = channel === "beta";

  let selected: { release: GitHubRelease; asset: GitHubAsset } | undefined =
    includePrereleases ? candidates[0] : stableCandidates[0];
  if (!selected && !includePrereleases) {
    // More than 30 betas since the last stable: it is not in the list above (CAR-31).
    selected = await fetchLatestStable(init, targetArch);
  }
  if (!selected) {
    return jsonResponse({ packages: [] });
  }

  const { release, asset } = selected;
  const md5 = await fetchAssetMd5(release.assets ?? [], asset);
  const downloads = asset.download_count ?? 0;

  const pkg: SynologyPackage = {
    package: "Caramel",
    version: toDsmVersion(release.tag_name),
    dname: "Caramel",
    desc: PACKAGE_DESCRIPTION,
    link: asset.browser_download_url,
    md5,
    size: asset.size,
    maintainer: "Caramel",
    maintainer_url: "https://caramel.video",
    distributor: "Caramel",
    distributor_url: "https://github.com/Zouhairmaj/caramel",
    deppkgs: null,
    conflictpkgs: null,
    snapshot: [],
    thumbnail: [PACKAGE_THUMBNAIL, PACKAGE_THUMBNAIL],
    thumbnail_retina: [PACKAGE_THUMBNAIL, PACKAGE_THUMBNAIL],
    startable: "yes",
    qinst: true,
    qstart: true,
    qupgrade: true,
    download_count: downloads,
    recent_download_count: downloads,
    changelog: formatChangelog(release),
  };

  return jsonResponse({ packages: [pkg] });
}
