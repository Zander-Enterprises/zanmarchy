// The Git page's places for its views, in one list. A later issue fills one by
// adding `view` to its line.
import type { Component } from "svelte";
import ChangesView from "../changes/ChangesView.svelte";
import HistoryView from "../history/HistoryView.svelte";
import type { Frame } from "./frame.svelte";
import type { Host } from "./protocol";

/**
 * What a view gets. The frame makes a new view for each repository and host, so
 * an answer that comes late reaches only the view that asked, which is gone. The
 * ID, name and host never change in a view's life; `frame.repository` does. A
 * view that needs more of its repository takes it from `frame.find(id)`.
 */
export interface PlaceProps {
  frame: Frame;
  /** The repository, as the commands take it. */
  id: string;
  name: string;
  host: Host;
}

export interface Place {
  id: string;
  label: string;
  /** What it will show, said while it isn't built. */
  plan: string;
  view?: Component<PlaceProps>;
}

export const places: Place[] = [
  { id: "changes", label: "Changes", plan: "It shows what changed in the files, and makes commits.", view: ChangesView },
  { id: "history", label: "History", plan: "It lists the commits of the current branch.", view: HistoryView },
  { id: "pulls", label: "Pull requests", plan: "It will list the pull requests on the chosen host." }, // #113
];
