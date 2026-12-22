// Drawings from the handoff (rook/design/assets). Kept as path data so an icon
// takes the colour of its text; tokens.test.ts compares them with the handoff.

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
  settings: "M3 6H7M11 6H21M3 12H15M19 12H21M3 18H7M11 18H21M7 4H11V8H7ZM15 10H19V14H15ZM7 16H11V20H7Z",
} as const;

export type IconName = keyof typeof icons;

/** The bird and tower, on a 32 × 32 grid; also the left part of the lockup. */
export const mark =
  "M2 30 8 13 5 16 10 6 6 3 20 3Q25 3 27 8Q32 10 31 16Q27 13 22 15L20 19 24 30H17L16 25 18 23V19H15V21H13V19H10V21H8V19H6V23L8 25 7 30Z M18 7 23 8 20 10Z";

/** The word "Rook", right of the mark in the 108 × 32 lockup. */
export const wordmark =
  "M39 26V6H48C57 6 57 17 52 18L57 26H52L48 19H43V26ZM43 10V15H48Q53 12.5 48 10Z M65 11a7.6 7.6 0 1 0 .01 0M65 14.6a3.5 4 0 1 0 .01 0M82 11a7.6 7.6 0 1 0 .01 0M82 14.6a3.5 4 0 1 0 .01 0M92 5H96V17L101 11H106L100 18 106 26H101L96 20V26H92Z";
