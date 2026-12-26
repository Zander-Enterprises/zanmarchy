// A status written as words with a decoration only.
import type { IconName } from "../components/icons";

export interface StatusWords {
  icon: IconName;
  words: string;
  /** What the words mean, when that needs saying. */
  detail: string;
}
