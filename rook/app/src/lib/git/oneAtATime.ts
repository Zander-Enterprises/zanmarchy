// Keeps many reasons to look again (focus, events, clicks) from piling up looks.

/**
 * Runs `work`, which never throws, once at a time. All calls made during a run
 * share one further run, which starts after them and so sees what they are about.
 */
export function oneAtATime(work: () => Promise<void>): () => Promise<void> {
  let running: Promise<void> | null = null;
  let next: Promise<void> | null = null;

  function start(): Promise<void> {
    running = work().finally(() => {
      running = null;
    });
    return running;
  }

  return () => {
    if (next) return next;
    if (!running) return start();
    next = running.then(() => {
      next = null;
      return start();
    });
    return next;
  };
}
