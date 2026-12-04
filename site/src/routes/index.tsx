import { createFileRoute } from "@tanstack/react-router";

export const Route = createFileRoute("/")({
  component: HomePage,
});

function HomePage() {
  return (
    <main className="flex min-h-screen flex-col items-center justify-center px-6 py-16 text-center">
      <div className="flex max-w-md flex-col items-center">
        <img
          src="/caramel-icon.png"
          alt="Caramel logo"
          width={96}
          height={96}
          className="h-24 w-24 select-none drop-shadow-[0_12px_32px_rgba(0,0,0,0.65)]"
        />

        <h1 className="mt-7 text-4xl font-semibold tracking-tight text-white sm:text-5xl">
          Caramel
        </h1>

        <p className="mt-4 text-base leading-relaxed text-[#A1A1AA] sm:text-lg">
          A fast, open-source media server in Rust — built for Synology NAS,
          macOS, and Docker.
        </p>

        <div className="mt-8 flex items-center gap-4 text-sm">
          <span className="inline-flex items-center gap-2 rounded-full border border-white/10 bg-white/[0.04] px-3.5 py-1.5 text-[#D4D4D8]">
            <span className="h-1.5 w-1.5 rounded-full bg-[#F0A04B]" />
            Coming soon
          </span>

          <a
            href="https://github.com/Zouhairmaj/caramel"
            target="_blank"
            rel="noreferrer"
            className="inline-flex items-center gap-1.5 rounded-full border border-white/10 px-3.5 py-1.5 text-[#A1A1AA] transition-colors hover:border-white/25 hover:text-white"
          >
            GitHub
            <span aria-hidden="true">↗</span>
          </a>
        </div>
      </div>
    </main>
  );
}
