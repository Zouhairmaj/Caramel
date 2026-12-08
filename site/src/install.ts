// One-line installer served at https://caramel.video/install (CAR-145).
// The script is bundled into the Worker, so the site always serves the version
// that was deployed with it.
import installScript from "./install.sh?raw";

const INSTALL_PATHS = new Set(["/install", "/install.sh"]);

export function isInstallPath(pathname: string): boolean {
  return INSTALL_PATHS.has(pathname);
}

export function handleInstallScript(request: Request): Response {
  const headers = {
    "content-type": "text/x-shellscript; charset=utf-8",
    "cache-control": "public, max-age=300",
    "x-content-type-options": "nosniff",
  };
  if (request.method === "HEAD") {
    return new Response(null, { headers });
  }
  if (request.method !== "GET") {
    return new Response("Method Not Allowed", { status: 405, headers: { allow: "GET, HEAD" } });
  }
  return new Response(installScript, { headers });
}
