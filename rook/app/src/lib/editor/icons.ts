// The editor's own drawings, on a 24 × 24 grid as Rook's other icons are.
export const editorIcons = {
  folder: "M2 5h8l2 3h10v12H2z",
  down: "M6 9l6 6 6-6",
  right: "M9 6l6 6-6 6",
  up: "M6 15l6-6 6 6",
  close: "M6 6l12 12M18 6 6 18",
  search: "M17 10a7 7 0 1 1-14 0 7 7 0 1 1 14 0M15 15l6 6",
  collapse: "M7 4l5 5 5-5M7 20l5-5 5 5",
  save: "M4 3h13l4 4v14H3V3h1m3 0v6h9V3M7 21v-8h10v8",
  file: "M5 3h9l5 5v13H5zM14 3v6h5",
  code: "M8 6l-6 6 6 6m8-12 6 6-6 6m-2-15-4 18",
  rust: "M12 2l2 2 3-1 1 3 3 1-1 3 2 2-2 2 1 3-3 1-1 3-3-1-2 2-2-2-3 1-1-3-3-1 1-3-2-2 2-2-1-3 3-1 1-3 3 1zM9 16V8h4a2 2 0 0 1 0 4H9m4 0 3 4",
  type: "M12 5l7 7-7 7-7-7z",
  function: "M17 4q-4-2-5 3L10 18q-1 5-5 3M7 11h9",
} as const;

export type EditorIconName = keyof typeof editorIcons;

const CODE = /\.(c|cc|cpp|css|go|h|hpp|html|java|js|json|jsx|mjs|py|rb|sh|svelte|toml|ts|tsx|xml|ya?ml)$/i;

/** The drawing beside a file's name. */
export function iconOf(name: string): EditorIconName {
  if (name.endsWith(".rs")) return "rust";
  return CODE.test(name) ? "code" : "file";
}
