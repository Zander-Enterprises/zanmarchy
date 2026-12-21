// Builds a section's view loader for tests: the stand-in view with a title.
import type { Component } from "svelte";
import Section from "./Section.svelte";

/** A loader like a navigation entry's, whose view shows `title`. */
export function viewOf(title: string): () => Promise<{ default: Component }> {
  // A Svelte 5 component is a function, so wrapping it fixes the title prop.
  const titled: Component = (internals, props) => Section(internals, { ...props, title });
  return async () => ({ default: titled });
}
