import {
  HeadContent,
  Outlet,
  Scripts,
  createRootRoute,
} from "@tanstack/react-router";
import appCss from "../styles/app.css?url";

export const Route = createRootRoute({
  head: () => ({
    meta: [
      { charSet: "utf-8" },
      { name: "viewport", content: "width=device-width, initial-scale=1" },
      { title: "Caramel — Fast, open-source media server" },
      {
        name: "description",
        content:
          "A fast, lightweight, open-source media server written in Rust — built for Synology NAS, macOS, and Docker.",
      },
      { name: "theme-color", content: "#0A0A0B" },
      { property: "og:title", content: "Caramel" },
      {
        property: "og:description",
        content:
          "A fast, lightweight, open-source media server written in Rust.",
      },
      { property: "og:type", content: "website" },
      { property: "og:url", content: "https://caramel.video" },
    ],
    links: [
      { rel: "stylesheet", href: appCss },
      { rel: "icon", type: "image/png", href: "/favicon.png" },
    ],
  }),
  component: RootDocument,
});

function RootDocument() {
  return (
    <html lang="en" className="dark">
      <head>
        <HeadContent />
      </head>
      <body className="min-h-screen bg-[#0A0A0B] text-[#F5F5F7] selection:bg-[#F0A04B]/30 selection:text-white">
        <Outlet />
        <Scripts />
      </body>
    </html>
  );
}
