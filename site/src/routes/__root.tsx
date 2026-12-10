import { HeadContent, Link, Outlet, Scripts, createRootRoute } from "@tanstack/react-router";
import { useEffect } from "react";
import appCss from "../styles/app.css?url";
import { SiteFooter, SiteNav } from "../components/Layout";
import { registerWebMcpTools } from "../lib/webmcp";

export const Route = createRootRoute({
  head: () => ({
    meta: [
      { charSet: "utf-8" },
      { name: "viewport", content: "width=device-width, initial-scale=1" },
      { name: "theme-color", content: "#ffffff" },
      { name: "color-scheme", content: "light" },
      { name: "format-detection", content: "telephone=no" },
    ],
    links: [
      { rel: "preload", href: "/fonts/plus-jakarta-sans-latin.woff2", as: "font", type: "font/woff2", crossOrigin: "anonymous" },
      { rel: "stylesheet", href: appCss },
      { rel: "icon", type: "image/png", sizes: "32x32", href: "/favicon-32.png" },
      { rel: "icon", type: "image/png", sizes: "16x16", href: "/favicon-16.png" },
      { rel: "icon", type: "image/png", sizes: "192x192", href: "/favicon.png" },
      { rel: "apple-touch-icon", href: "/apple-touch-icon.png" },
      { rel: "manifest", href: "/site.webmanifest" },
      { rel: "alternate", type: "application/atom+xml", title: "Caramel releases", href: "https://github.com/Zouhairmaj/caramel/releases.atom" },
    ],
    // Ahrefs Web Analytics (asked by Zouhair, 10/12/2026): visits of this
    // site only. The Caramel server itself still sends nothing anywhere.
    scripts: [{ src: "https://analytics.ahrefs.com/analytics.js", "data-key": "LFxAU68PWiboM0MVnYEFnw", async: true }],
  }),
  component: RootDocument,
  notFoundComponent: NotFound,
});

function RootDocument() {
  // Tools for AI agents in the visitor's browser (WebMCP), when it has them.
  useEffect(() => registerWebMcpTools(), []);
  return (
    <html lang="en">
      <head>
        <HeadContent />
      </head>
      <body className="min-h-screen bg-white text-ink">
        <a
          href="#main"
          className="sr-only focus:not-sr-only focus:fixed focus:top-3 focus:left-3 focus:z-50 focus:rounded-lg focus:bg-ink focus:px-4 focus:py-2 focus:text-white"
        >
          Skip to content
        </a>
        <SiteNav />
        <Outlet />
        <SiteFooter />
        <Scripts />
      </body>
    </html>
  );
}

function NotFound() {
  return (
    <main id="main" className="mx-auto flex max-w-[640px] flex-col items-center px-5 py-28 text-center">
      <title>Page not found · Caramel</title>
      <meta name="robots" content="noindex" />
      <p className="eyebrow">404</p>
      <h1 className="mt-3 text-4xl font-extrabold tracking-[-1.2px] sm:text-5xl">This page does not exist.</h1>
      <p className="mt-5 text-lg leading-relaxed text-body">The link may be old. Everything about Caramel starts on the home page.</p>
      <Link to="/" className="mt-8 rounded-[10px] bg-ink px-5 py-3 text-sm font-bold text-white hover:bg-black">
        Go to the home page
      </Link>
    </main>
  );
}
