import { createFileRoute } from "@tanstack/react-router";
import type { ReactNode } from "react";
import { Installer, OsProvider } from "../components/Installer";
import LATEST_STABLE from "../data/latest.json";
import { seo } from "../lib/seo";
import { FAQ, FEATURES, GITHUB_URL, PLAYER_APPS, SITE_URL } from "../lib/site";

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
      screenshot: `${SITE_URL}/img/caramel-home-1600.webp`,
      image: `${SITE_URL}/og/caramel.png`,
      downloadUrl: `${SITE_URL}/#install`,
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
    <OsProvider>
      <main id="main">
        <Hero />
        <Footprint />
        <Players />
        <Features />
        <Install />
        <Faq />
        <FinalCall />
      </main>
    </OsProvider>
  );
}

function SectionHead({ id, eyebrow, title, children }: { id: string; eyebrow: string; title: string; children?: ReactNode }) {
  return (
    <>
      <p className="eyebrow mb-[14px]">{eyebrow}</p>
      <h2 id={id} className="max-w-[900px] text-center text-[34px] leading-[1.08] font-extrabold tracking-[-1.1px] text-balance sm:text-5xl sm:tracking-[-1.6px]">
        {title}
      </h2>
      {children && (
        <p className="mt-[18px] max-w-[640px] text-center text-[17px] leading-relaxed text-body text-pretty sm:text-[19px]">{children}</p>
      )}
    </>
  );
}

function Hero() {
  return (
    <section aria-labelledby="hero-title" className="flex flex-col items-center px-5 sm:px-10">
      <p className="mt-9 flex items-center gap-2 rounded-full border border-line-2 bg-soft px-[14px] py-1.5 text-[12px] font-medium text-nav sm:text-[13px]">
        <span aria-hidden="true" className="h-[7px] w-[7px] rounded-full bg-caramel" />
        Free · Open source · Plex and Jellyfin alternative
      </p>
      <h1
        id="hero-title"
        className="mt-7 max-w-[1000px] text-center text-[44px] leading-[1.04] font-extrabold tracking-[-1.4px] text-balance sm:text-[64px] sm:tracking-[-2px] lg:text-[76px] lg:tracking-[-2.4px]"
      >
        The media server that runs anywhere. <span className="text-caramel">Built in Rust.</span>
      </h1>
      <p className="mt-7 max-w-[640px] text-center text-[17px] leading-relaxed text-body text-pretty sm:text-xl">
        Caramel plays your films and shows at full quality. Dolby Vision, HDR10+ and Atmos arrive intact, nothing is re-encoded unless
        it must be. <strong className="font-bold text-ink">Under 30 MB of RAM at rest.</strong> No cloud account.
      </p>
      <div className="mt-10 w-full">
        <Installer variant="dark" />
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
            srcSet="/img/caramel-home-640.avif 640w, /img/caramel-home-960.avif 960w, /img/caramel-home-1280.avif 1280w, /img/caramel-home-1600.avif 1600w"
            sizes="(min-width: 1280px) 1200px, calc(100vw - 40px)"
          />
          <img
            src="/img/caramel-home-1280.webp"
            srcSet="/img/caramel-home-640.webp 640w, /img/caramel-home-960.webp 960w, /img/caramel-home-1280.webp 1280w, /img/caramel-home-1600.webp 1600w"
            sizes="(min-width: 1280px) 1200px, calc(100vw - 40px)"
            width={1600}
            height={925}
            alt="Caramel's home screen in a web browser: Avengers: Endgame in 4K with Dolby Vision and Dolby Atmos, and a row of films and shows below"
            fetchPriority="high"
            decoding="async"
            className="block h-auto w-full"
          />
        </picture>
        <figcaption className="sr-only">The Caramel web app, built into the server.</figcaption>
      </figure>
    </section>
  );
}

function Footprint() {
  const stats = [
    { value: "< 30 MB", label: "of RAM at rest. Plex and Jellyfin recommend 4 to 8 GB.", accent: true },
    { value: "14 MB", label: "for the whole media server package, server and web app included" },
    { value: "No FFmpeg", label: "to install. Reading and converting video is written in Rust, inside Caramel." },
  ];
  return (
    <section aria-labelledby="footprint" className="flex flex-col items-center border-t border-line bg-soft px-5 py-16 sm:px-10 sm:py-[60px] xl:px-[120px]">
      <SectionHead id="footprint" eyebrow="Footprint" title="Small enough to forget it is running.">
        One program, no database server, no Docker needed. It runs happily on a small NAS.
      </SectionHead>
      <dl className="mt-12 flex w-full max-w-[1100px] flex-col divide-y divide-line-2 rounded-[20px] border border-line-2 bg-white sm:mt-14 md:flex-row md:divide-x md:divide-y-0">
        {stats.map((s) => (
          <div key={s.value} className="flex flex-1 flex-col-reverse items-center justify-end gap-2 px-6 py-8 text-center md:py-10">
            <dt className="max-w-[260px] text-base leading-normal text-body">{s.label}</dt>
            <dd className={`text-[44px] font-extrabold tracking-[-1.6px] whitespace-nowrap lg:text-[56px] lg:tracking-[-2px] ${s.accent ? "text-caramel" : "text-ink"}`}>
              {s.value}
            </dd>
          </div>
        ))}
      </dl>
    </section>
  );
}

function Players() {
  return (
    <section aria-labelledby="players" className="flex flex-col items-center border-t border-line px-5 py-16 sm:px-10 sm:py-[50px] xl:px-[120px]">
      <SectionHead id="players" eyebrow="Players" title="Keep the apps you already use.">
        Caramel speaks the Jellyfin API. Add it in Infuse or a Jellyfin app and sign in with your Caramel account.
      </SectionHead>
      <ul className="mt-12 grid grid-cols-2 gap-x-4 gap-y-8 sm:mt-14 sm:grid-cols-3 lg:flex lg:gap-6">
        {PLAYER_APPS.map((app) => (
          <li key={app.name} className="flex w-[150px] flex-col items-center gap-2.5 text-center">
            <picture>
              <source type="image/avif" srcSet={`/img/apps/${app.icon}.avif`} />
              <img
                src={`/img/apps/${app.icon}.webp`}
                width={80}
                height={80}
                alt=""
                loading="lazy"
                decoding="async"
                className="h-20 w-20 rounded-[20px] shadow-[0_6px_16px_rgba(20,17,16,0.10)]"
              />
            </picture>
            <h3 className="text-base font-bold">{app.name}</h3>
            <p className="-mt-1.5 text-[13px] text-muted">{app.platforms}</p>
            <p
              className={`rounded-full px-2.5 py-1 text-xs font-bold whitespace-nowrap ${
                app.status === "Should work" ? "bg-chip text-tab" : "bg-ok-bg text-ok"
              }`}
            >
              {app.status}
            </p>
          </li>
        ))}
      </ul>
      <p className="mt-8 max-w-[640px] text-center text-sm leading-relaxed text-muted">
        Should work: Caramel answers every call the app makes, but we have not watched a film with it yet. The Jellyfin app for LG TVs
        does not work today.
      </p>
    </section>
  );
}

function Features() {
  return (
    <section id="features" aria-labelledby="features-title" className="flex flex-col items-center border-t border-line px-5 py-16 sm:px-10 sm:py-[60px] xl:px-[120px]">
      <SectionHead id="features-title" eyebrow="What it does" title="Your films, the way they were made.">
        Caramel sends each file as it is, or rewraps it for your device. It only converts when a browser cannot read the video.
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
      <SectionHead id="install-title" eyebrow="Install" title="One line, then open your browser.">
        Copy the line for your machine. On first launch you pick your folders and Caramel fetches the posters.
      </SectionHead>
      <div className="mt-11 w-full max-w-[640px]">
        <Installer variant="light" showNote />
      </div>
    </section>
  );
}

function Faq() {
  return (
    <section aria-labelledby="faq" className="flex flex-col items-center border-t border-line px-5 py-20 sm:px-10 sm:py-28 xl:px-[120px]">
      <SectionHead id="faq" eyebrow="FAQ" title="Questions people ask." />
      <div className="mt-12 w-full max-w-[760px] border-b border-line-2">
        {FAQ.map((f) => (
          <div key={f.question} className="flex flex-col gap-2 border-t border-line-2 py-[26px]">
            <h3 className="text-[19px] font-bold tracking-[-0.3px]">{f.question}</h3>
            <p className="text-base leading-[1.65] text-body">{f.answer}</p>
          </div>
        ))}
      </div>
    </section>
  );
}

function FinalCall() {
  return (
    <section aria-labelledby="try" className="flex flex-col items-center border-t border-line px-5 py-20 sm:px-10 sm:py-24 xl:px-[120px]">
      <h2 id="try" className="max-w-[900px] text-center text-[34px] leading-[1.08] font-extrabold tracking-[-1.1px] text-balance sm:text-[44px] sm:tracking-[-1.6px]">
        Try it on your own films tonight.
      </h2>
      <div className="mt-8 w-full">
        <Installer variant="dark" />
      </div>
      <a href={GITHUB_URL} className="mt-5 text-[15px] font-semibold text-body underline underline-offset-4 hover:text-ink">
        or view the source on GitHub
      </a>
    </section>
  );
}
