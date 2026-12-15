import { useEffect, useRef, useState } from 'react';
import { Info } from 'lucide-react';
import { useNetworkAddresses } from '@/api/queries';
import { copyText } from '@/lib/copyText';
import { hasPort, withoutPort } from '@/lib/urlPort';

/** Where the docs explain how to drop the port on each install (CAR-360). */
const WITHOUT_PORT_DOCS = 'https://caramel.video/docs/install#without-the-port';

/**
 * « Open Caramel on this network » in Settings › About Caramel (CAR-360, Kite mockup
 * of the caramel.local address): the `caramel.local` name and the IP address, each with Copy.
 * Admins only; left out when the server announces nothing and has no home network address.
 */
export function NetworkAddressesCard() {
  const { data } = useNetworkAddresses();
  if (!data || (!data.nameUrl && !data.ipUrl)) return null;
  return (
    <div>
      <p className="mb-2.5 text-[12px] font-medium text-white/45">Open Caramel on this network</p>
      <div className="kite-settings-card divide-y divide-white/[0.07]">
        {data.nameUrl && (
          <AddressRow
            title="Home network name"
            hint="Any phone, Mac or PC at home. Easier to remember than the IP."
            url={data.nameUrl}
            accent
          />
        )}
        {data.ipUrl && (
          <AddressRow title="IP address" hint="For TVs and players that do not know .local names." url={data.ipUrl} />
        )}
        {data.nameUrl && !data.port80 && hasPort(data.nameUrl) && (
          <div className="flex items-center gap-3 px-5 py-3">
            <Info className="h-4 w-4 shrink-0 text-white/45" aria-hidden />
            <p className="min-w-0 flex-1 text-[12.5px] text-white/50">
              Want <span className="font-mono text-white/85">{withoutPort(data.nameUrl)}</span> without the port?
              It depends on how Caramel is installed.
            </p>
            <a
              href={WITHOUT_PORT_DOCS}
              target="_blank"
              rel="noreferrer"
              className="shrink-0 text-[12.5px] whitespace-nowrap text-[#F0854C] hover:underline"
            >
              How to →
            </a>
          </div>
        )}
      </div>
    </div>
  );
}

function AddressRow({ title, hint, url, accent = false }: { title: string; hint: string; url: string; accent?: boolean }) {
  const [copied, setCopied] = useState<boolean | null>(null);
  // One reset at a time: a second copy keeps its label for the full 1.5 s.
  const resetTimer = useRef<number | undefined>(undefined);
  useEffect(() => () => window.clearTimeout(resetTimer.current), []);
  const copy = () => {
    void copyText(url).then((ok) => {
      setCopied(ok);
      window.clearTimeout(resetTimer.current);
      resetTimer.current = window.setTimeout(() => setCopied(null), 1500);
    });
  };
  return (
    <div className="flex flex-wrap items-center gap-x-4 gap-y-2 px-5 py-4">
      <div className="min-w-0 flex-1 basis-[220px]">
        <p className="text-[14px] font-medium text-white">{title}</p>
        <p className="mt-0.5 text-[12.5px] text-white/45">{hint}</p>
      </div>
      <a
        href={url}
        className={`min-w-0 font-mono text-[14px] break-all ${accent ? 'text-[#F0854C]' : 'text-white/85'}`}
      >
        {url}
      </a>
      <button
        type="button"
        onClick={copy}
        aria-label={`Copy ${url}`}
        className="w-[86px] shrink-0 rounded-full border border-white/15 px-3 py-1.5 text-[12.5px] text-white transition-colors hover:bg-white/[0.06]"
      >
        {copied === null ? 'Copy' : copied ? 'Copied' : 'Failed'}
      </button>
    </div>
  );
}
