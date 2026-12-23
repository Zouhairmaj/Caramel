import type { ReactNode } from "react";
import { InstallButton } from "./InstallButton";
import { GITHUB_URL, PLAYER_APPS, RUST_ESSAY_URL } from "../lib/site";

// Sections shared by the home page and the comparison pages (CAR-215).

export function SectionHead({ id, eyebrow, title, children }: { id: string; eyebrow: string; title: string; children?: ReactNode }) {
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

export function Footprint() {
  const stats = [
    { value: "< 50 MB", label: "RAM budget at rest. Plex and Jellyfin recommend 4 to 8 GB.", accent: true },
    { value: "14 MB", label: "for the whole media server package, server and web app included" },
    {
      value: "No FFmpeg",
      label: (
        <>
          to install. Reading and converting video is{" "}
          <a href={RUST_ESSAY_URL} rel="noopener" className="underline decoration-dot underline-offset-2 hover:text-ink">
            written in Rust
          </a>
          , inside Caramel.
        </>
      ),
    },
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

export function Players() {
  return (
    <section aria-labelledby="players" className="flex flex-col items-center border-t border-line px-5 py-16 sm:px-10 sm:py-[50px] xl:px-[120px]">
      <SectionHead id="players" eyebrow="Players" title="Keep the apps you already use.">
        Caramel speaks the Jellyfin API. Add it in Infuse or a Jellyfin app and sign in with your Caramel account.
      </SectionHead>
      <ul className="mt-12 grid grid-cols-2 gap-x-4 gap-y-8 sm:mt-14 sm:grid-cols-3 lg:flex lg:flex-wrap lg:justify-center lg:gap-6">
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
        Should work: Caramel answers every call the app makes, but we have not watched a film with it yet. Kodi should connect through the
        JellyCon or Jellyfin for Kodi add-on; with Jellyfin for Kodi, new films should show up after you run “Update libraries”. The Jellyfin
        app for LG TVs does not work today.
      </p>
    </section>
  );
}

export function FinalCall() {
  return (
    <section aria-labelledby="try" className="flex flex-col items-center border-t border-line px-5 py-20 sm:px-10 sm:py-24 xl:px-[120px]">
      <h2 id="try" className="max-w-[900px] text-center text-[34px] leading-[1.08] font-extrabold tracking-[-1.1px] text-balance sm:text-[44px] sm:tracking-[-1.6px]">
        Try it on your own films tonight.
      </h2>
      <div className="mt-8">
        <InstallButton />
      </div>
      <a href={GITHUB_URL} className="mt-5 text-[15px] font-semibold text-body underline underline-offset-4 hover:text-ink">
        or view the source on GitHub
      </a>
    </section>
  );
}

export function FaqSection({ id, title, items }: { id: string; title: string; items: { question: string; answer: string }[] }) {
  return (
    <section aria-labelledby={id} className="flex flex-col items-center border-t border-line px-5 py-20 sm:px-10 sm:py-28 xl:px-[120px]">
      <SectionHead id={id} eyebrow="FAQ" title={title} />
      <div className="mt-12 w-full max-w-[760px] border-b border-line-2">
        {items.map((f) => (
          <div key={f.question} className="flex flex-col gap-2 border-t border-line-2 py-[26px]">
            <h3 className="text-[19px] font-bold tracking-[-0.3px]">{f.question}</h3>
            <p className="text-base leading-[1.65] text-body">{f.answer}</p>
          </div>
        ))}
      </div>
    </section>
  );
}
