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
  // Any properties: what a view takes is between it and whoever opens it.
  view: () => Promise<{ default: Component<any> }>;
}

/** A chat's files. Not in the sidebar: it is opened from the chat it belongs to. */
export const filesPage: Section = {
  id: "files",
  label: "Files",
  fills: true,
  view: () => import("../editor/EditorPage.svelte"),
};

// Parallel branches add lines here: one section per line, new ones at the end.
export const sections: Section[] = [
  { id: "git", label: "Git", icon: "git", fills: true, view: () => import("../git/frame/GitView.svelte") },
  { id: "apps", label: "Apps", icon: "apps", view: () => import("../apps/Apps.svelte") },
  { id: "models", label: "Models", icon: "models", view: () => import("../models/Models.svelte") },
  { id: "team", label: "Team", icon: "team", view: () => import("../team/Team.svelte") },
  { id: "drives", label: "Drives", icon: "storage", view: () => import("../hub/drives/DrivesView.svelte") },
  { id: "server", label: "Server", icon: "server", view: () => import("../hub/server/ServerView.svelte") },
  { id: "doctor", label: "Doctor", icon: "security", view: () => import("../doctor/Doctor.svelte") },
  { id: "storage", label: "Storage", icon: "storage", view: () => import("../storage/Storage.svelte") },
  { id: "memory", label: "Memory", icon: "storage", view: () => import("../memory/Memory.svelte") },
  { id: "settings", label: "Settings", icon: "settings", view: () => import("../settings/Settings.svelte") },
];
