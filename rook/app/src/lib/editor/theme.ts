// CodeMirror's look, on Rook's design tokens. Custom properties reach into the
// editor's shadow root; the rest of Rook's CSS does not.
import { HighlightStyle, syntaxHighlighting } from "@codemirror/language";
import { EditorView } from "@codemirror/view";
import { tags } from "@lezer/highlight";

const frame = EditorView.theme(
  {
    "&": { height: "100%", color: "var(--primary)", backgroundColor: "var(--surface)", fontSize: "var(--sm)" },
    "&.cm-focused": { outline: "none" },
    ".cm-scroller": { fontFamily: "var(--mono)", lineHeight: "var(--mono-leading)" },
    ".cm-gutters": { color: "var(--secondary)", backgroundColor: "var(--surface)", borderRight: "var(--line)" },
    // Only the number: a background on the line itself would cover the selection.
    ".cm-activeLineGutter": { color: "var(--primary)", backgroundColor: "var(--soft)" },
    ".cm-cursor": { borderLeftColor: "var(--primary)" },
    // A frame, not a background, which would cover the selection. The words are
    // only for a screen reader: the sign beside the line says it to the eye.
    ".cm-marked": { boxShadow: "var(--chosen)" },
    ".cm-marks": { color: "var(--primary)", paddingInline: "var(--a)" },
    ".cm-markWords": {
      position: "absolute",
      width: "var(--hidden)",
      height: "var(--hidden)",
      overflow: "hidden",
      clipPath: "inset(50%)",
      whiteSpace: "nowrap",
    },
    // As specific as CodeMirror's own rule, which would win otherwise.
    "&.cm-focused > .cm-scroller > .cm-selectionLayer .cm-selectionBackground, .cm-selectionBackground": {
      backgroundColor: "var(--edge)",
    },
  },
  { dark: true },
);

// The design has no colours for code, so weight, slant and shade tell it apart.
const code = HighlightStyle.define([
  { tag: [tags.keyword, tags.modifier], fontWeight: "var(--strong-weight)" },
  { tag: [tags.string, tags.number, tags.bool], color: "var(--secondary)" },
  { tag: tags.comment, color: "var(--secondary)", fontStyle: "italic" },
]);

export const theme = [frame, syntaxHighlighting(code)];
