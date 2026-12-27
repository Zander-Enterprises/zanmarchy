// How the editor looks: the owner's choices, shared by the editor and its settings page.

/** The colour themes, with the names the settings page shows. The first is the usual one. */
export const THEMES = { dark: "Dark", rook: "Rook", dim: "Dim", contrast: "High contrast" } as const;
export type Theme = keyof typeof THEMES;

/** The sizes of code there are, in pixels. */
export const FONT_SIZES = [11, 12, 13, 14, 15, 16, 18, 20] as const;
/** How wide a tab character is drawn, in spaces. */
export const TAB_WIDTHS = [2, 4, 8] as const;

/** Named as the backend names them. */
export interface Look {
  theme: Theme;
  font_size: number;
  tab_width: number;
  /** Long lines go on in the next one instead of scrolling sideways. */
  wrap: boolean;
  line_numbers: boolean;
  indent_guides: boolean;
}

export const USUAL: Readonly<Look> = {
  theme: "dark",
  font_size: 13,
  tab_width: 4,
  wrap: false,
  line_numbers: true,
  indent_guides: true,
};

/** The look now. The editor follows it; only the settings change it. */
export const look = $state<Look>({ ...USUAL });
