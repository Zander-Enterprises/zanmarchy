// A stand-in for the backend of the clone dialog in tests, with made-up
// repositories on both hosts.
import { GitBackend, MOONSEED, screenOf } from "../../frame/fixtures/backend";
import type { Host, Repository, ScreenView } from "../../frame/protocol";
import type { Choice, Entry, Listed, Offer } from "../protocol";

export const ROCKET: Repository = { ...MOONSEED, id: "id-rocket", name: "rocket" };

export const entryOf = (full_name: string, more: Partial<Entry> = {}): Entry => ({
  full_name,
  description: { text: `About ${full_name}`, cut: false },
  private: true,
  here: null,
  ...more,
});

export const listOf = (entries: Entry[], more: { whole?: boolean } = {}): Listed => ({
  number: 1,
  repositories: entries,
  whole: true,
  ...more,
});

export const offerOf = (host: Host, more: Partial<Offer> = {}): Offer => ({
  host,
  full_name: "o/rocket",
  target: "~/Documents/Projects/rocket",
  here: null,
  refused: null,
  ...more,
});

export const choiceOf = (offers: Offer[], unsure: string | null = null): Choice => ({ number: 7, offers, unsure });

export class CloneBackend extends GitBackend {
  constructor(view: ScreenView = screenOf([MOONSEED], "forgejo", MOONSEED)) {
    super(view);
    const lists: Record<Host, Listed> = {
      forgejo: listOf([entryOf("o/rocket"), entryOf("o/moonseed", { here: MOONSEED.id, private: false })]),
      github: listOf([entryOf("o/comet")]),
    };
    this.replies.git_clone_list = ({ host }) => lists[host as Host];
    this.replies.git_clone_choose = () => choiceOf([offerOf("forgejo")]);
    this.replies.git_clone_stop = () => null;
  }

  /** A clone that succeeds: the next look has the new repository. */
  clones(hasSubmodules = false): void {
    this.replies.git_clone_start = () => {
      this.replies.git_look = () => screenOf([MOONSEED, ROCKET], "forgejo", MOONSEED);
      return { repository: ROCKET.id, has_submodules: hasSubmodules };
    };
  }

  args(command: string): Record<string, unknown>[] {
    return this.calls.filter((call) => call.command === command).map((call) => call.args);
  }
}
