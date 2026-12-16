/**
 * The answer of `request`, or `undefined` when it fails or takes longer than `ms`.
 *
 * For an answer that is worth a short wait but must never hold the screen: the player waits
 * for the tracks remembered for a series before it starts an episode, and starts anyway if
 * the server is slow to say.
 */
export function answerWithin<T>(request: Promise<T>, ms: number): Promise<T | undefined> {
  return new Promise((resolve) => {
    const timer = setTimeout(() => resolve(undefined), ms);
    request.then(
      (answer) => {
        clearTimeout(timer);
        resolve(answer);
      },
      () => {
        clearTimeout(timer);
        resolve(undefined);
      },
    );
  });
}
