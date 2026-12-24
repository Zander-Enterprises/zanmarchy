// The Git page's views, in one list, which the page's buttons follow.
import type { Component } from "svelte";
import ChangesView from "../changes/ChangesView.svelte";
import HistoryView from "../history/HistoryView.svelte";
import PullsView from "../pulls/PullsView.svelte";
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
  view: Component<PlaceProps>;
}

export const places: Place[] = [
  { id: "changes", label: "Changes", view: ChangesView },
  { id: "history", label: "History", view: HistoryView },
  { id: "pulls", label: "Pull requests", view: PullsView },
];
