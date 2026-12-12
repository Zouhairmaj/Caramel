// One-line installer served at https://caramel.video/install (CAR-145).
// The scripts are bundled into the Worker, so the site always serves the version
// that was deployed with it.
//   curl -fsSL https://caramel.video/install | sh      -> install.sh (macOS; Linux: not yet)
//   irm https://caramel.video/install | iex             -> install.ps1 (Windows: not yet)
import installScript from "./install.sh?raw";
import installPowerShell from "./install.ps1?raw";

const INSTALL_PATHS = new Set(["/install", "/install.sh", "/install.ps1"]);

export function isInstallPath(pathname: string): boolean {
  return INSTALL_PATHS.has(pathname);
}

/** PowerShell's Invoke-RestMethod sends "WindowsPowerShell/5.1" or "PowerShell/7.x". */
export function wantsPowerShell(request: Request, pathname: string): boolean {
  if (pathname === "/install.ps1") return true;
  if (pathname === "/install.sh") return false;
  return /PowerShell\//i.test(request.headers.get("user-agent") ?? "");
}

export function handleInstallScript(request: Request): Response {
  const pathname = new URL(request.url).pathname;
  const powershell = wantsPowerShell(request, pathname);
  const headers = {
    "content-type": powershell ? "text/plain; charset=utf-8" : "text/x-shellscript; charset=utf-8",
    "cache-control": "public, max-age=300",
    "x-content-type-options": "nosniff",
    vary: "User-Agent",
  };
  if (request.method === "HEAD") {
    return new Response(null, { headers });
  }
  if (request.method !== "GET") {
    return new Response("Method Not Allowed", { status: 405, headers: { allow: "GET, HEAD" } });
  }
  return new Response(powershell ? installPowerShell : installScript, { headers });
}
