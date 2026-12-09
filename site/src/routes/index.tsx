import { createFileRoute } from "@tanstack/react-router";
import { CaramelLogo } from "../components/BrandMarks";

export const Route = createFileRoute("/")({
  component: HomePage,
});

function HomePage() {
  return (
    <main className="flex min-h-screen flex-col items-center justify-center px-6 py-16 text-center">
      <div className="flex max-w-md flex-col items-center">
        <h1 className="m-0">
          <CaramelLogo className="h-auto w-[260px] select-none drop-shadow-[0_12px_32px_rgba(0,0,0,0.55)] sm:w-[340px]" />
        </h1>

        <p className="mt-8 text-base leading-relaxed text-[#B8AFA6] sm:text-lg">
          A fast, open-source media server in Rust — built for Synology NAS,
          macOS, and Docker.
        </p>

        <div className="mt-8 flex items-center gap-4 text-sm">
          <span className="inline-flex items-center gap-2 rounded-full border border-white/10 bg-white/[0.04] px-3.5 py-1.5 text-[#FAF5EC]/85">
            <span className="h-1.5 w-1.5 rounded-full bg-[#E25B13]" />
            Coming soon
          </span>

          <a
            href="https://github.com/Zouhairmaj/caramel"
            target="_blank"
            rel="noreferrer"
            className="inline-flex items-center gap-1.5 rounded-full border border-white/10 px-3.5 py-1.5 text-[#B8AFA6] transition-colors hover:border-white/25 hover:text-white"
          >
            GitHub
            <span aria-hidden="true">↗</span>
          </a>
        </div>
      </div>
    </main>
  );
}
