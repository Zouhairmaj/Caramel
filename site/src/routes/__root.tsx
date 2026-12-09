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
      { name: "theme-color", content: "#141110" },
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
      { rel: "icon", type: "image/png", sizes: "16x16", href: "/favicon-16.png" },
      { rel: "icon", type: "image/png", sizes: "32x32", href: "/favicon-32.png" },
      { rel: "icon", type: "image/png", sizes: "192x192", href: "/favicon.png" },
      { rel: "apple-touch-icon", href: "/apple-touch-icon.png" },
      { rel: "preconnect", href: "https://fonts.googleapis.com" },
      { rel: "preconnect", href: "https://fonts.gstatic.com", crossOrigin: "anonymous" },
      {
        rel: "stylesheet",
        href: "https://fonts.googleapis.com/css2?family=Plus+Jakarta+Sans:wght@400;500;600;700;800&display=swap",
      },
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
      <body className="min-h-screen bg-[#141110] text-[#FAF5EC] selection:bg-[#E25B13]/30 selection:text-white">
        <Outlet />
        <Scripts />
      </body>
    </html>
  );
}
