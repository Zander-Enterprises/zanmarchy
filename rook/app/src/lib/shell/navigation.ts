// The pages in Rook's sidebar, in one list, so a new page is one line.
import type { Component } from "svelte";
import type { IconName } from "../components/icons";

/** The lines of the sidebar that open a list of their own, with their icons. */
export const groups = { "This PC": "pc", Systems: "systems", Hub: "hub", Settings: "settings" } as const;
export type Group = keyof typeof groups;

export interface Section {
  /** Unique; lowercase letters, digits and dashes. */
  id: string;
  /** Shown in the sidebar and the breadcrumb. */
  label: string;
  /** Shown before the label. */
  icon?: IconName;
  /** The list it is in. Without one it has its own line. */
  group?: Group;
  /** The view takes the whole space beside the sidebar and scrolls by itself. */
  fills?: boolean;
  /** Loads the section's view the first time it is opened. */
  // Any properties: what a view takes is between it and whoever opens it.
  view: () => Promise<{ default: Component<any> }>;
}

/** A chat's files. Opened by "Editor" in the sidebar, or from the chat itself. */
export const filesPage: Section = {
  id: "files",
  label: "Editor",
  fills: true,
  view: () => import("../editor/EditorPage.svelte"),
};

// Parallel branches add lines here: one page per line. Those without a group stand below
// Chat and Editor, but "notifications", which stands at the foot of the sidebar.
export const sections: Section[] = [
  { id: "git", label: "Git", icon: "git", fills: true, view: () => import("../git/frame/GitView.svelte") },
  { id: "doctor", group: "This PC", label: "Overview", icon: "chart", view: () => import("../doctor/Doctor.svelte") },
  { id: "apps", group: "This PC", label: "Apps", icon: "apps", view: () => import("../apps/Apps.svelte") },
  { id: "models", group: "This PC", label: "Models", icon: "models", view: () => import("../models/Models.svelte") },
  { id: "storage", group: "This PC", label: "Storage", icon: "storage", view: () => import("../storage/Storage.svelte") },
  { id: "security", group: "This PC", label: "Security", icon: "security", view: () => import("../security/Security.svelte") },
  { id: "server", group: "Systems", label: "Server", icon: "server", view: () => import("../hub/server/ServerView.svelte") },
  { id: "drives", group: "Systems", label: "Drives", icon: "storage", view: () => import("../hub/drives/DrivesView.svelte") },
  { id: "hub", group: "Hub", label: "Web apps", icon: "apps", view: () => import("../hub/WebApps.svelte") },
  { id: "notifications", label: "Notifications", icon: "bell", view: () => import("../settings/Notifications.svelte") },
  { id: "appearance", group: "Settings", label: "Appearance", icon: "moon", view: () => import("../settings/Appearance.svelte") },
  { id: "editor", group: "Settings", label: "Editor look", icon: "editor", view: () => import("../settings/EditorSettings.svelte") },
  { id: "settings", group: "Settings", label: "Accounts", icon: "person", view: () => import("../settings/Settings.svelte") },
  { id: "team", group: "Settings", label: "Team", icon: "team", view: () => import("../team/Team.svelte") },
  { id: "memory", group: "Settings", label: "Memory", icon: "bookmark", view: () => import("../memory/Memory.svelte") },
];
