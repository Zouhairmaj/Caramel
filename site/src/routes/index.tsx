import { Link, createFileRoute } from "@tanstack/react-router";
import { InstallButton } from "../components/InstallButton";
import LATEST_STABLE from "../data/latest.json";
import { seo } from "../lib/seo";
import { FAQ, FEATURES, GITHUB_URL, OG_IMAGE, SITE_URL } from "../lib/site";
import { FaqSection, FinalCall, Footprint, Players, SectionHead } from "../components/Sections";

const TITLE = "Caramel: free Plex and Jellyfin alternative, built in Rust";
const DESCRIPTION =
  "Free, open-source media server built in Rust. A light Plex and Jellyfin alternative for Mac and Synology: Dolby Vision, HDR10+ and Atmos played intact.";

const jsonLd = {
  "@context": "https://schema.org",
  "@graph": [
    {
      "@type": "Organization",
      "@id": `${SITE_URL}/#organization`,
      name: "Caramel",
      url: `${SITE_URL}/`,
      logo: `${SITE_URL}/caramel-icon.png`,
      sameAs: [GITHUB_URL],
    },
    {
      "@type": "WebSite",
      "@id": `${SITE_URL}/#website`,
      url: `${SITE_URL}/`,
      name: "Caramel",
      inLanguage: "en",
      publisher: { "@id": `${SITE_URL}/#organization` },
    },
    {
      "@type": "SoftwareApplication",
      "@id": `${SITE_URL}/#software`,
      name: "Caramel",
      description: DESCRIPTION,
      url: `${SITE_URL}/`,
      applicationCategory: "MultimediaApplication",
      applicationSubCategory: "Media server",
      operatingSystem: "macOS 12 or later, Synology DSM 7",
      softwareVersion: LATEST_STABLE.version ?? undefined,
      datePublished: LATEST_STABLE.date?.slice(0, 10),
      license: "https://opensource.org/licenses/MIT",
      isAccessibleForFree: true,
      offers: { "@type": "Offer", price: "0", priceCurrency: "USD" },
      screenshot: `${SITE_URL}/img/home-open-movies-1600.webp`,
      image: OG_IMAGE,
      downloadUrl: `${SITE_URL}/docs/install`,
      installUrl: `${SITE_URL}/docs/install`,
      releaseNotes: `${SITE_URL}/changelog`,
      codeRepository: GITHUB_URL,
      programmingLanguage: "Rust",
      publisher: { "@id": `${SITE_URL}/#organization` },
    },
    {
      "@type": "FAQPage",
      "@id": `${SITE_URL}/#faq`,
      mainEntity: FAQ.map((f) => ({
        "@type": "Question",
        name: f.question,
        acceptedAnswer: { "@type": "Answer", text: f.answer },
      })),
    },
  ],
};

export const Route = createFileRoute("/")({
  head: () => seo({ title: TITLE, description: DESCRIPTION, path: "/", jsonLd }),
  component: HomePage,
});

function HomePage() {
  return (
    <main id="main">
        <Hero />
        <Footprint />
        <Players />
        <Features />
        <Install />
        <FaqSection id="faq" title="Questions people ask." items={FAQ} />
        <FinalCall />
    </main>
  );
}

function Hero() {
  return (
    <section aria-labelledby="hero-title" className="flex flex-col items-center px-5 sm:px-10">
      <p className="mt-9 flex items-center gap-2 rounded-full border border-line-2 bg-soft px-[14px] py-1.5 text-[12px] font-medium text-nav sm:text-[13px]">
        <span aria-hidden="true" className="h-[7px] w-[7px] rounded-full bg-caramel" />
        Free · Open source ·{" "}
        <Link to="/alternative" className="underline decoration-dot underline-offset-[3px] hover:text-ink hover:decoration-ink">
          Plex and Jellyfin alternative
        </Link>
      </p>
      <h1
        id="hero-title"
        className="mt-7 max-w-[1000px] text-center text-[44px] leading-[1.04] font-extrabold tracking-[-1.4px] text-balance sm:text-[64px] sm:tracking-[-2px] lg:text-[76px] lg:tracking-[-2.4px]"
      >
        The media server that runs anywhere. <span className="text-caramel">Built in Rust.</span>
      </h1>
      <p className="mt-7 max-w-[640px] text-center text-[17px] leading-relaxed text-body text-pretty sm:text-xl">
        Caramel plays your films and shows at full quality. Dolby Vision, HDR10+ and Atmos arrive intact, nothing is re-encoded unless
        it must be. <strong className="font-bold text-ink">Under 30 MB of RAM at rest on a Synology DS223j.</strong> No cloud account.
      </p>
      <div className="mt-10 flex flex-col items-center gap-3.5">
        <InstallButton />
        <p className="text-center text-sm text-muted">Step-by-step guide for macOS, Synology, Linux, Docker and Windows.</p>
      </div>

      <figure className="mt-14 mb-20 w-full max-w-[1200px] overflow-hidden rounded-xl bg-ink shadow-[0_40px_80px_rgba(20,17,16,0.18),0_0_0_1px_rgba(20,17,16,0.08)] sm:mt-[72px] sm:mb-[120px] sm:rounded-2xl">
        <div aria-hidden="true" className="flex items-center gap-2 bg-ink-2 px-3 py-2.5 sm:px-[18px] sm:py-[14px]">
          <span className="h-2 w-2 rounded-full bg-[#FF5F57] sm:h-3 sm:w-3" />
          <span className="h-2 w-2 rounded-full bg-[#FEBC2E] sm:h-3 sm:w-3" />
          <span className="h-2 w-2 rounded-full bg-[#28C840] sm:h-3 sm:w-3" />
          <span className="flex flex-1 justify-center">
            <span className="rounded-[7px] bg-[#2A2421] px-4 py-1 font-mono text-[10px] text-[#9C9088] sm:text-xs">Caramel</span>
          </span>
          <span className="w-6 sm:w-[52px]" />
        </div>
        <picture className="block w-full">
          <source
            type="image/avif"
            srcSet="/img/home-open-movies-640.avif 640w, /img/home-open-movies-960.avif 960w, /img/home-open-movies-1280.avif 1280w, /img/home-open-movies-1600.avif 1600w, /img/home-open-movies-2400.avif 2400w"
            sizes="(min-width: 1280px) 1200px, calc(100vw - 40px)"
          />
          <img
            src="/img/home-open-movies-1280.webp"
            srcSet="/img/home-open-movies-640.webp 640w, /img/home-open-movies-960.webp 960w, /img/home-open-movies-1280.webp 1280w, /img/home-open-movies-1600.webp 1600w, /img/home-open-movies-2400.webp 2400w"
            sizes="(min-width: 1280px) 1200px, calc(100vw - 40px)"
            width={1600}
            height={1000}
            alt="Caramel's home screen in a web browser: the Blender Studio open movie Tears of Steel at the top, and a row of other Blender open movies below"
            fetchPriority="high"
            decoding="async"
            className="block h-auto w-full"
          />
        </picture>
        <figcaption className="bg-ink-2 px-3 py-2 text-center font-mono text-[10px] text-[#9C9088] sm:px-[18px] sm:py-3 sm:text-xs">
          <span className="sr-only">The Caramel web app, built into the server. </span>
          Open movies by the{" "}
          <a href="https://studio.blender.org/films/" className="underline underline-offset-2 hover:text-[#C9BDB4]">
            Blender Studio
          </a>
          <span className="whitespace-nowrap"> (CC BY).</span>
        </figcaption>
      </figure>
    </section>
  );
}

function Features() {
  return (
    <section id="features" aria-labelledby="features-title" className="flex flex-col items-center border-t border-line px-5 py-16 sm:px-10 sm:py-[60px] xl:px-[120px]">
      <SectionHead id="features-title" eyebrow="What it does" title="Your films, the way they were made.">
        Caramel sends each file as it is, or rewraps it for your device. It only converts when your browser or app cannot read the video.
      </SectionHead>
      <ul className="mt-12 grid w-full max-w-[1200px] grid-cols-1 gap-4 sm:mt-14 md:grid-cols-2 md:gap-6 lg:grid-cols-3">
        {FEATURES.map((f) => (
          <li key={f.title} className="flex flex-col gap-2.5 rounded-2xl border border-line-2 bg-white p-6 sm:p-8">
            <h3 className="text-[19px] font-bold tracking-[-0.3px]">{f.title}</h3>
            <p className="text-base leading-relaxed text-body">{f.text}</p>
          </li>
        ))}
      </ul>
    </section>
  );
}

function Install() {
  return (
    <section id="install" aria-labelledby="install-title" className="flex flex-col items-center border-t border-line bg-soft px-5 py-20 sm:px-10 sm:py-28 xl:px-[120px]">
      <SectionHead id="install-title" eyebrow="Install" title="On your Mac or your NAS.">
        One line in Terminal on a Mac, a package source on a Synology NAS. On first launch you pick your folders and Caramel fetches the
        posters.
      </SectionHead>
      <div className="mt-10 flex flex-col items-center gap-3.5">
        <InstallButton label="Open the install guide" dark />
        <p className="text-center text-sm text-muted">macOS 12 or later · Synology DSM 7 · Linux, Docker and Windows 10/11 (beta)</p>
      </div>
    </section>
  );
}

