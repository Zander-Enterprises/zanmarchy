// The chat's news is said in one of two live regions: in the chat while it is in
// sight, else in the strip. This keeps one from repeating what the other said.

/**
 * What one region says of `news`: nothing while the other has the word, and not
 * what the other said last. Call it while a component is set up.
 */
export function unheard(news: () => string, hasTheWord: () => boolean): () => string {
  let elsewhere = $state("");
  $effect.pre(() => {
    const now = news();
    if (!hasTheWord()) elsewhere = now;
    else if (now !== elsewhere) elsewhere = "";
  });
  return () => (hasTheWord() && news() !== elsewhere ? news() : "");
}
