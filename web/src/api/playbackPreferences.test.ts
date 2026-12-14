import {
  MutationObserver,
  QueryClient,
  QueryObserver,
} from "@tanstack/react-query";
import { describe, expect, it } from "vitest";
import { playbackPreferencesMutationOptions, queryKeys } from "./queries";
import type { PlaybackPreferences, SessionUser } from "./types";

const account = (
  id: string,
  extra: Partial<SessionUser> = {},
): SessionUser => ({
  id,
  username: id,
  display_name: id,
  role: "member",
  prefer_direct_play: true,
  prefer_original_audio: true,
  auto_subtitles: true,
  created_at: '2026-12-14T00:00:00Z',
  updated_at: '2026-12-14T00:00:00Z',
  ...extra,
});

/** A promise the test settles by hand. */
function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (error: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

describe("Settings playback switches (CAR-353)", () => {
  it("a failed save does not undo another switch saved meanwhile", async () => {
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });
    // What the server stores: only the second switch was saved.
    let stored = account("mama");
    const session = new QueryObserver(queryClient, {
      queryKey: queryKeys.session,
      queryFn: () => Promise.resolve(stored),
    });
    const unsubscribe = session.subscribe(() => undefined);
    await settle();

    const saves: ReturnType<typeof deferred<SessionUser>>[] = [];
    const options = playbackPreferencesMutationOptions(queryClient, () => {
      const save = deferred<SessionUser>();
      saves.push(save);
      return save.promise;
    });
    const first = new MutationObserver(queryClient, options);
    const second = new MutationObserver(queryClient, options);
    const failed = first
      .mutate({ autoSubtitles: false } satisfies Partial<PlaybackPreferences>)
      .catch(() => undefined);
    await settle();
    const saved = second.mutate({ preferDirectPlay: false });
    await settle();

    stored = account("mama", { prefer_direct_play: false });
    saves[1]?.resolve(stored);
    await saved;
    saves[0]?.reject(new Error("offline"));
    await failed;
    await settle();

    const user = queryClient.getQueryData<SessionUser>(queryKeys.session);
    expect(user?.prefer_direct_play).toBe(false);
    expect(user?.auto_subtitles).toBe(true);
    unsubscribe();
  });

  it("a save that ends after another account signed in leaves that account alone", async () => {
    const queryClient = new QueryClient();
    queryClient.setQueryData(queryKeys.session, account("mama"));
    const save = deferred<SessionUser>();
    const mutation = new MutationObserver(
      queryClient,
      playbackPreferencesMutationOptions(queryClient, () => save.promise),
    );
    const done = mutation.mutate({ autoSubtitles: false });
    await settle();

    queryClient.setQueryData(queryKeys.session, account("papa"));
    save.resolve(account("mama", { auto_subtitles: false }));
    await done;
    await settle();

    expect(queryClient.getQueryData<SessionUser>(queryKeys.session)).toEqual(
      account("papa"),
    );
  });
});
