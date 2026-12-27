// Which language a file is coloured as, by its name. The list, and each
// language in it, are loaded only when a file needs them.
import { LanguageDescription } from "@codemirror/language";
import { baseName } from "./tree";

export async function languageOf(path: string): Promise<LanguageDescription | null> {
  const { languages } = await import("@codemirror/language-data");
  // The list has no Svelte: its files are mostly HTML.
  return LanguageDescription.matchFilename(languages, baseName(path).replace(/\.svelte$/, ".html"));
}
