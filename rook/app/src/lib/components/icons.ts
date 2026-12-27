// Drawings from the handoff (rook/design/assets and rook/design/hub/assets).
// Kept as path data so an icon takes the colour of its text; tokens.test.ts
// compares them with the handoff.
import type { Icon as HubIcon } from "../hub/protocol";

/** Outline icons, on a 24 × 24 grid. */
export const icons = {
  chat: "M21 11A9 8 0 1 1 5 6A9 8 0 0 1 21 11M5 16L3 21 10 19",
  folder: "M2 5H10L12 8H22V20H2Z",
  home: "M3 10L12 3 21 10V21H14V14H10V21H3Z",
  plus: "M12 4V20M4 12H20",
  apps: "M3 3H10V10H3ZM14 3H21V10H14ZM3 14H10V21H3ZM14 14H21V21H14Z",
  models: "M2 7L12 2 22 7 12 12ZM2 12L12 17 22 12M2 17L12 22 22 17",
  security: "M12 2L21 6V11Q21 18 12 22Q3 18 3 11V6ZM9 11L11 14 16 9",
  updates: "M21 10A9 9 0 0 0 4 8L3 4M4 8H9M3 14A9 9 0 0 0 20 16L21 20M20 16H15",
  storage: "M3 6C3 1 21 1 21 6S3 11 3 6V18C3 23 21 23 21 18V6M3 12C3 17 21 17 21 12",
  // Its two circles are written as arcs, so it is one path like the others.
  git: "M3 18a3 3 0 1 0 6 0 3 3 0 1 0-6 0M15 6a3 3 0 1 0 6 0 3 3 0 1 0-6 0M6 15V3m0 12Q18 15 18 9",
  team: "M5 7a4 4 0 1 0 8 0 4 4 0 1 0-8 0M2 21V19A4 4 0 0 1 6 15H12A4 4 0 0 1 16 19V21M16 3A4 4 0 0 1 16 11M22 21V19A4 4 0 0 0 19 15",
  settings: "M3 6H7M11 6H21M3 12H15M19 12H21M3 18H7M11 18H21M7 4H11V8H7ZM15 10H19V14H15ZM7 16H11V20H7Z",
  // The hub's drawing, which a hub app can have too.
  server: "M3 3H21V10H3Z M3 14H21V21H3Z M7 6V7M7 17V18",
} as const;

/** The frame's own drawings, on the same grid; the older handoff has no files for them. */
export const frameIcons = {
  editor: "M3 4H21V20H3Z M10 9L7 12 10 15M14 9L17 12 14 15",
  find: "M17 10a7 7 0 1 1-14 0 7 7 0 1 1 14 0M15 15l6 6",
  panel: "M3 4H21V20H3ZM9 4V20",
  next: "M9 6L15 12 9 18",
  back: "M15 6L9 12 15 18",
  pc: "M4 5H20V17H4ZM2 20H22",
  systems: "M3 4H21V10H3ZM3 14H21V20H3ZM7 7H8M7 17H8",
  hub: "M3 7H17V21H3ZM7 3H21V17",
  bell: "M4 17H20L18 14V9A6 6 0 0 0 6 9V14ZM10 20Q12 23 14 20",
  chart: "M3 20H21M6 17V11M12 17V5M18 17V9",
  person: "M16 8a4 4 0 1 1-8 0 4 4 0 1 1 8 0M4 21Q5 14 12 14Q19 14 20 21",
  moon: "M20 14A8 8 0 1 1 10 4Q9 14 20 14Z",
  bookmark: "M6 3H18V21L12 16 6 21Z",
  send: "M12 20V5M5 12L12 5 19 12",
  stop: "M8 8H16V16H8Z",
} as const;

export type IconName = keyof typeof icons | keyof typeof frameIcons;

/** The icons an app of the hub may have, by the names apps.json uses. */
export const appIcons: Record<HubIcon, string> = {
  notes: "M5 3H19V15L13 21H5Z M13 21V15H19M9 8H15M9 11H13",
  mail: "M3 5H21V19H3Z M3 6L12 13L21 6",
  git: "M6 3a2 2 0 1 0 .01 0M6 7V17M6 17a2 2 0 1 0 .01 0M18 5a2 2 0 1 0 .01 0M18 9Q18 16 8 16",
  photos: "M3 3H21V21H3Z M3 18L9 12L13 16L17 11L21 15M9 6a2 2 0 1 0 .01 0",
  books: "M3 4Q8 3 12 6Q16 3 21 4V20Q16 19 12 21Q8 19 3 20Z M12 6V21",
  passwords: "M11 10a5.5 5.5 0 1 1 3 3L11 16H8V19H5V21H3V18Z M17 7h.01",
  shelf: "M3 20H21 M4 16V4H8V16Z M8 16V6H12V16Z M14 5L17.5 4L21 15L17.5 16Z",
  globe: "M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0Z M3 12H21 M12 3C7 7 7 17 12 21C17 17 17 7 12 3Z",
  drives: "M2 14L6 5H18L22 14V20H2Z M2 14H22M6 17H7M10 17H11",
  server: icons.server,
};

/** The bird and tower, on a 32 × 32 grid; also the left part of the lockup. */
export const mark =
  "M2 30 8 13 5 16 10 6 6 3 20 3Q25 3 27 8Q32 10 31 16Q27 13 22 15L20 19 24 30H17L16 25 18 23V19H15V21H13V19H10V21H8V19H6V23L8 25 7 30Z M18 7 23 8 20 10Z";

/** The word "Rook", right of the mark in the 108 × 32 lockup. */
export const wordmark =
  "M39 26V6H48C57 6 57 17 52 18L57 26H52L48 19H43V26ZM43 10V15H48Q53 12.5 48 10Z M65 11a7.6 7.6 0 1 0 .01 0M65 14.6a3.5 4 0 1 0 .01 0M82 11a7.6 7.6 0 1 0 .01 0M82 14.6a3.5 4 0 1 0 .01 0M92 5H96V17L101 11H106L100 18 106 26H101L96 20V26H92Z";
