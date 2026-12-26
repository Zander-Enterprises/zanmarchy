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
