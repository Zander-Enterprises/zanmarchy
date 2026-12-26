// The sections in Rook's sidebar, in one list, so a new section is one line.
import type { Component } from "svelte";
import type { IconName } from "../components/icons";

export interface Section {
  /** Unique; lowercase letters, digits and dashes. */
  id: string;
  /** Shown in the sidebar and the breadcrumb. */
  label: string;
  /** Shown before the label. The handoff draws one for each of its sections. */
  icon?: IconName;
  /** The view takes the whole space beside the sidebar and scrolls by itself. */
  fills?: boolean;
  /** Loads the section's view the first time it is opened. */
  view: () => Promise<{ default: Component }>;
}

// Parallel branches add lines here: one section per line, new ones at the end.
// A line looks like this, and needs no import:
//   { id: "doctor", label: "Doctor", view: () => import("../doctor/Doctor.svelte") },
export const sections: Section[] = [
  { id: "git", label: "Git", icon: "git", fills: true, view: () => import("../git/frame/GitView.svelte") },
  { id: "settings", label: "Settings", icon: "settings", view: () => import("../settings/Settings.svelte") },
];
