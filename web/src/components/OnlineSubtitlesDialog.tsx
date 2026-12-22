import { useMutation, useQuery } from '@tanstack/react-query';
import { Check, Folder, Hourglass, Plus, SearchX, X } from 'lucide-react';
import { type RefObject, useMemo, useRef, useState } from 'react';
import { apiErrorMessage, caramelApi } from '@/api/client';
import { queryKeys } from '@/api/queries';
import type { OnlineSubtitleCandidate, OnlineSubtitleSaved } from '@/api/types';
import {
  type DownloadFailure,
  SUBTITLE_LANGUAGE_CHOICES,
  defaultSubtitleLanguage,
  downloadFailure,
  downloadsLabel,
  languageName,
  providerName,
  remainingLabel,
} from '@/lib/onlineSubtitles';
import { useDialogFocus } from '@/lib/useDialogFocus';

interface OnlineSubtitlesDialogProps {
  mediaId: string;
  /** Film or episode title, shown in the header. */
  title: string;
  /** `2024 · Dune.Part.Two.2024.2160p.REMUX.mkv` */
  detail?: string;
  onClose: () => void;
  /** The new track is saved and listed: the player turns it on. */
  onAdded: (trackId: string) => void;
  /** Gets the keyboard focus back on close: the menu entry that opened the window is gone. */
  returnFocus: RefObject<HTMLElement | null>;
}

/**
 * « Find subtitles online… » from Audio & Subtitles (CAR-169, Kite page « Sous-titres en
 * ligne »): searches OpenSubtitles.com and SubDL for this video, saves the chosen file next
 * to it, and the player turns it on. Admins only: it writes in the library folder.
 */
export function OnlineSubtitlesDialog({
  mediaId,
  title,
  detail,
  onClose,
  onAdded,
  returnFocus,
}: OnlineSubtitlesDialogProps) {
  const dialogRef = useRef<HTMLDivElement>(null);
  useDialogFocus(dialogRef, onClose, returnFocus);
  const [languages, setLanguages] = useState<string[]>(() => [
    defaultSubtitleLanguage(typeof navigator === 'undefined' ? [] : navigator.languages),
  ]);
  const [adding, setAdding] = useState(false);
  const [saved, setSaved] = useState<OnlineSubtitleSaved & { language: string }>();
  const [failure, setFailure] = useState<DownloadFailure>();
  const [subDlOnly, setSubDlOnly] = useState(false);
  const [remaining, setRemaining] = useState<number | null>(null);

  const search = useQuery({
    queryKey: queryKeys.onlineSubtitles(mediaId, languages),
    // Cancelled when the languages change or the window closes.
    queryFn: ({ signal }) => caramelApi.searchOnlineSubtitles(mediaId, languages, signal),
    staleTime: 5 * 60_000,
    retry: false,
  });
  const download = useMutation({
    mutationFn: (candidate: OnlineSubtitleCandidate) =>
      caramelApi.downloadOnlineSubtitle(mediaId, candidate),
    onSuccess: (result, candidate) => {
      setFailure(undefined);
      setSaved({ ...result, language: candidate.language });
      if (result.remaining != null) setRemaining(result.remaining);
      onAdded(result.trackId);
    },
    onError: (err, candidate) => setFailure(downloadFailure(err, candidate.provider)),
  });

  const candidates = useMemo(
    () =>
      (search.data?.candidates ?? []).filter((c) => !subDlOnly || c.provider === 'subdl'),
    [search.data, subDlOnly],
  );
  const hasSubDl = (search.data?.candidates ?? []).some((c) => c.provider === 'subdl');
  const providers = search.data?.providers;
  const noService = providers && !providers.openSubtitles && !providers.subDl;
  const searched = [
    providers?.openSubtitles ? 'OpenSubtitles' : undefined,
    providers?.subDl ? 'SubDL' : undefined,
  ]
    .filter(Boolean)
    .join(' and ');
  const firstLanguage = languageName(languages[0] ?? 'en');
  const pending = download.isPending ? download.variables : undefined;

  let body: React.ReactNode;
  let footerLeft: React.ReactNode = (
    <span className="flex items-center gap-1.5">
      <Folder className="h-3.5 w-3.5" aria-hidden />
      Saved next to the film, for every app
    </span>
  );
  let showLanguages = true;

  if (saved) {
    showLanguages = false;
    footerLeft = 'Out of sync? Use Sync Offset in Audio & Subtitles.';
    body = (
      <StateMessage
        icon={<Check className="h-5 w-5 text-[#5BC883]" />}
        iconClass="bg-[#5BC883]/15"
        heading={`${languageName(saved.language)} subtitles added`}
        text={`Saved as ${saved.fileName} next to the film. They are on now, and every app will list them.`}
      >
        <button
          type="button"
          onClick={() => setSaved(undefined)}
          className="rounded-full bg-white/10 px-4 py-2 text-[13px] font-semibold text-white hover:bg-white/15"
        >
          Pick another
        </button>
        <button
          type="button"
          data-autofocus
          onClick={onClose}
          className="rounded-full bg-[#E25B13] px-4 py-2 text-[13px] font-semibold text-white hover:bg-[#F0854C]"
        >
          Back to the film
        </button>
      </StateMessage>
    );
  } else if (failure?.kind === 'limit' && !subDlOnly) {
    showLanguages = false;
    footerLeft = 'The limit resets every 24 hours.';
    body = (
      <StateMessage
        icon={<Hourglass className="h-5 w-5 text-[#F0854C]" />}
        iconClass="bg-[#E25B13]/15"
        heading={`${providerName(failure.provider)} limit reached for today`}
        text={
          failure.provider === 'opensubtitles'
            ? `OpenSubtitles allows a few downloads a day from this network.${hasSubDl ? ' Files from SubDL still work.' : ''}`
            : `SubDL allows a few downloads a day from this network. Try again tomorrow.`
        }
      >
        {failure.provider === 'opensubtitles' && hasSubDl ? (
          <button
            type="button"
            data-autofocus
            onClick={() => {
              setSubDlOnly(true);
              setFailure(undefined);
            }}
            className="rounded-full bg-[#E25B13] px-4 py-2 text-[13px] font-semibold text-white hover:bg-[#F0854C]"
          >
            Show SubDL only
          </button>
        ) : (
          <button
            type="button"
            data-autofocus
            onClick={onClose}
            className="rounded-full bg-white/10 px-4 py-2 text-[13px] font-semibold text-white hover:bg-white/15"
          >
            Back to the film
          </button>
        )}
      </StateMessage>
    );
  } else if (search.isPending) {
    body = <p className="px-6 py-14 text-center text-[13px] text-white/55">Searching…</p>;
  } else if (search.isError) {
    body = (
      <StateMessage
        icon={<SearchX className="h-5 w-5 text-white/70" />}
        iconClass="bg-white/10"
        heading="The search did not work"
        text={apiErrorMessage(search.error, 'Caramel could not ask the subtitle services.')}
      />
    );
  } else if (noService) {
    body = (
      <StateMessage
        icon={<SearchX className="h-5 w-5 text-white/70" />}
        iconClass="bg-white/10"
        heading="No subtitle service in this build"
        text="This copy of Caramel was built without OpenSubtitles or SubDL keys."
      />
    );
  } else if (candidates.length === 0) {
    footerLeft = searched ? `Searched ${searched}` : footerLeft;
    const failed = search.data?.errors ?? [];
    body = (
      <StateMessage
        icon={<SearchX className="h-5 w-5 text-white/70" />}
        iconClass="bg-white/10"
        heading={
          failed.length
            ? 'A subtitle service did not answer'
            : `No ${languages.length === 1 ? firstLanguage : ''} subtitles yet`.replace('  ', ' ')
        }
        text={
          failed.length
            ? failed.map((error) => error.message).join(' · ')
            : `${searched || 'The services'} have none for this ${languages.length === 1 ? 'language' : 'video'}. Try another language, or come back later: new files are added every day.`
        }
      />
    );
  } else {
    const failed = search.data?.errors ?? [];
    if (failed.length) {
      footerLeft = (
        <span className="line-clamp-2" title={failed.map((error) => error.message).join('\n')}>
          {failed.map((error) => providerName(error.provider)).join(' and ')} did not answer: only the other
          results are shown.
        </span>
      );
    }
    body = (
      <ul className="max-h-[min(52vh,420px)] divide-y divide-white/[0.07] overflow-y-auto overscroll-contain">
        {candidates.map((candidate, index) => {
          const busy = pending === candidate;
          const meta = [providerName(candidate.provider), downloadsLabel(candidate.downloads)]
            .filter(Boolean)
            .join(' · ');
          return (
            <li
              key={`${candidate.provider}-${candidate.downloadId}`}
              className="flex items-center gap-3 px-6 py-3"
            >
              <span className="flex h-9 min-w-9 shrink-0 items-center justify-center rounded-[8px] border border-white/15 px-1.5 font-mono text-[11px] font-semibold text-white/80">
                {candidate.language.toUpperCase()}
              </span>
              <div className="min-w-0 flex-1">
                <p
                  className="truncate text-[13px] font-semibold text-white"
                  title={candidate.release}
                >
                  {candidate.release || languageName(candidate.language)}
                </p>
                <p className="mt-1 flex flex-wrap items-center gap-x-2 gap-y-1 text-[11px] text-white/45">
                  {candidate.hashMatch && (
                    <span className="flex items-center gap-1 rounded-full bg-[#5BC883]/15 px-2 py-0.5 font-semibold text-[#5BC883]">
                      <Check className="h-3 w-3" aria-hidden />
                      Fits your file
                    </span>
                  )}
                  {candidate.hearingImpaired && (
                    <span className="rounded-full border border-white/20 px-1.5 py-0.5 text-white/70">
                      SDH
                    </span>
                  )}
                  <span>{meta}</span>
                </p>
              </div>
              <button
                type="button"
                disabled={download.isPending}
                aria-label={`Add ${candidate.release || languageName(candidate.language)}`}
                onClick={() => {
                  setFailure(undefined);
                  download.mutate(candidate);
                }}
                className={`shrink-0 rounded-full px-5 py-2 text-[12px] font-semibold text-white transition disabled:cursor-default ${
                  index === 0
                    ? 'bg-[#E25B13] hover:bg-[#F0854C] disabled:bg-[#E25B13]/60'
                    : 'bg-white/10 hover:bg-white/15 disabled:text-white/50'
                }`}
              >
                {busy ? 'Adding…' : 'Add'}
              </button>
            </li>
          );
        })}
      </ul>
    );
  }

  return (
    <div
      className="fixed inset-0 z-[60] flex items-end justify-center bg-[#0A0807]/70 backdrop-blur-sm sm:items-start sm:px-4 sm:pt-[12vh]"
      onClick={onClose}
    >
      <div
        ref={dialogRef}
        role="dialog"
        aria-modal="true"
        aria-label={`Subtitles for ${title}`}
        className="flex max-h-[92dvh] w-full flex-col overflow-hidden rounded-t-[24px] border border-white/10 bg-[#1C1816] pb-[env(safe-area-inset-bottom)] shadow-[0_24px_64px_rgba(0,0,0,0.72)] sm:max-w-[720px] sm:rounded-[18px] sm:pb-0"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-start justify-between gap-4 px-6 pt-5">
          <div className="min-w-0">
            <h2 className="truncate text-[20px] font-semibold text-white">Subtitles for {title}</h2>
            {detail && <p className="mt-0.5 truncate text-[12px] text-white/45">{detail}</p>}
          </div>
          <button
            type="button"
            aria-label="Close"
            onClick={onClose}
            className="flex h-8 w-8 shrink-0 items-center justify-center rounded-full bg-white/10 text-white/80 hover:bg-white/15 hover:text-white"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        {showLanguages && (
          <div className="flex flex-wrap items-center gap-2 px-6 pt-4">
            {languages.map((code) => (
              <button
                key={code}
                type="button"
                aria-label={
                  languages.length > 1 ? `Remove ${languageName(code)}` : languageName(code)
                }
                disabled={languages.length === 1}
                onClick={() => setLanguages((all) => all.filter((c) => c !== code))}
                className="flex items-center gap-1.5 rounded-full bg-[#E25B13]/20 px-3 py-1.5 text-[12px] font-semibold text-[#F0854C] disabled:cursor-default"
              >
                {languageName(code)}
                {languages.length > 1 && <X className="h-3 w-3" aria-hidden />}
              </button>
            ))}
            {adding ? (
              <select
                autoFocus
                aria-label="Add a language"
                defaultValue=""
                onBlur={() => setAdding(false)}
                onChange={(e) => {
                  const code = e.target.value;
                  if (code) setLanguages((all) => (all.includes(code) ? all : [...all, code]));
                  setAdding(false);
                }}
                className="rounded-full border border-white/15 bg-[#1C1816] px-3 py-1.5 text-[12px] text-white"
              >
                <option value="" disabled>
                  Choose a language
                </option>
                {SUBTITLE_LANGUAGE_CHOICES.filter((code) => !languages.includes(code))
                  .map((code) => ({ code, name: languageName(code) }))
                  .sort((a, b) => a.name.localeCompare(b.name))
                  .map(({ code, name }) => (
                    <option key={code} value={code}>
                      {name}
                    </option>
                  ))}
              </select>
            ) : (
              <button
                type="button"
                onClick={() => setAdding(true)}
                className="flex items-center gap-1 rounded-full bg-white/10 px-3 py-1.5 text-[12px] font-semibold text-white hover:bg-white/15"
              >
                <Plus className="h-3 w-3" aria-hidden />
                Add a language
              </button>
            )}
            {subDlOnly && (
              <button
                type="button"
                onClick={() => setSubDlOnly(false)}
                className="rounded-full border border-white/15 px-3 py-1.5 text-[12px] text-white/70 hover:text-white"
              >
                SubDL only · show all
              </button>
            )}
          </div>
        )}

        <div className="mt-4 min-h-0 flex-1 border-t border-white/[0.07]">{body}</div>

        {failure?.kind === 'other' && (
          <p role="alert" className="px-6 pb-1 text-[12px] text-[#F0854C]">
            {failure.message}
          </p>
        )}

        <div className="flex flex-wrap items-center justify-between gap-x-4 gap-y-1 border-t border-white/[0.07] px-6 py-3.5 text-[11px] text-white/45">
          <span className="min-w-0">{footerLeft}</span>
          {remainingLabel(remaining) && (
            <span>
              {providerName('opensubtitles')}: {remainingLabel(remaining)}
            </span>
          )}
        </div>
      </div>
    </div>
  );
}

function StateMessage({
  icon,
  iconClass,
  heading,
  text,
  children,
}: {
  icon: React.ReactNode;
  iconClass: string;
  heading: string;
  text: string;
  children?: React.ReactNode;
}) {
  return (
    <div className="flex flex-col items-center px-6 py-10 text-center">
      <span className={`flex h-12 w-12 items-center justify-center rounded-full ${iconClass}`}>
        {icon}
      </span>
      <p className="mt-3 text-[15px] font-semibold text-white">{heading}</p>
      <p className="mt-1.5 max-w-[440px] text-[12px] leading-relaxed text-white/55">{text}</p>
      {children && <div className="mt-5 flex flex-wrap justify-center gap-2">{children}</div>}
    </div>
  );
}
