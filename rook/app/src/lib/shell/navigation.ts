// The sections in Rook's sidebar, in one list, so a new section is one line.
import type { Component } from "svelte";

export interface Section {
  /** Unique; lowercase letters, digits and dashes. */
  id: string;
  /** Shown in the sidebar and the breadcrumb. */
  label: string;
  /** Loads the section's view the first time it is opened. */
  view: () => Promise<{ default: Component }>;
}

// Parallel branches add lines here: one section per line, new ones at the end.
// A line looks like this, and needs no import:
//   { id: "doctor", label: "Doctor", view: () => import("../doctor/Doctor.svelte") },
export const sections: Section[] = [];
