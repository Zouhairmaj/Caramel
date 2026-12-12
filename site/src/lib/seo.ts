import { OG_IMAGE, SITE_NAME, SITE_URL } from "./site";

interface PageSeo {
  title: string;
  description: string;
  /** Path of the page, starting with "/". */
  path: string;
  /** Structured data (schema.org), written as JSON-LD. */
  jsonLd?: unknown;
}

/** Everything a page puts in <head> for search engines and link previews. */
export function seo({ title, description, path, jsonLd }: PageSeo) {
  const url = `${SITE_URL}${path === "/" ? "/" : path}`;
  return {
    meta: [
      { title },
      { name: "description", content: description },
      { name: "robots", content: "index, follow, max-image-preview:large" },
      { property: "og:type", content: "website" },
      { property: "og:site_name", content: SITE_NAME },
      { property: "og:locale", content: "en_US" },
      { property: "og:title", content: title },
      { property: "og:description", content: description },
      { property: "og:url", content: url },
      { property: "og:image", content: OG_IMAGE },
      { property: "og:image:type", content: "image/png" },
      { property: "og:image:width", content: "1200" },
      { property: "og:image:height", content: "630" },
      { property: "og:image:alt", content: "Caramel, the media server that runs anywhere. Built in Rust." },
      { name: "twitter:card", content: "summary_large_image" },
      { name: "twitter:title", content: title },
      { name: "twitter:description", content: description },
      { name: "twitter:image", content: OG_IMAGE },
    ],
    links: [{ rel: "canonical", href: url }],
    scripts: jsonLd
      ? [{ type: "application/ld+json", children: JSON.stringify(jsonLd).replace(/</g, "\\u003c") }]
      : [],
  };
}
