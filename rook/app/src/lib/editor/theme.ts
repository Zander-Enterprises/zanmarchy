// CodeMirror's look, on Rook's design tokens. Custom properties reach into the
// editor's shadow root; the rest of Rook's CSS does not.
import { HighlightStyle, syntaxHighlighting } from "@codemirror/language";
import { EditorView } from "@codemirror/view";
import { tags } from "@lezer/highlight";

const frame = EditorView.theme(
  {
    "&": {
      height: "100%",
      color: "var(--primary)",
      backgroundColor: "var(--canvas)",
      fontSize: "var(--editor-code-size)",
    },
    "&.cm-focused": { outline: "none" },
    ".cm-scroller": { fontFamily: "var(--mono)", lineHeight: "var(--mono-leading)" },
    ".cm-gutters": { color: "var(--editor-gutter)", backgroundColor: "var(--canvas)", border: "none" },
    ".cm-activeLineGutter": { color: "var(--primary)", backgroundColor: "var(--editor-line)" },
    // See-through: the selection is drawn under the line.
    ".cm-activeLine": { backgroundColor: "var(--editor-line)" },
    ".cm-cursor": { borderLeftColor: "var(--primary)" },
    ".cm-foldGutter .cm-gutterElement": { cursor: "pointer", paddingInline: "var(--a)" },
    ".cm-foldPlaceholder": {
      marginInline: "var(--a)",
      paddingInline: "var(--a)",
      border: "var(--line)",
      color: "var(--secondary)",
      backgroundColor: "var(--soft)",
    },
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
      backgroundColor: "var(--editor-selection)",
    },
  },
  { dark: true },
);

const code = HighlightStyle.define([
  { tag: [tags.keyword, tags.modifier, tags.operator], color: "var(--syntax-keyword)" },
  { tag: [tags.typeName, tags.className, tags.namespace], color: "var(--syntax-type)" },
  {
    tag: [tags.function(tags.variableName), tags.function(tags.propertyName), tags.macroName],
    color: "var(--syntax-name)",
  },
  { tag: [tags.string, tags.bool], color: "var(--syntax-text)" },
  { tag: tags.number, color: "var(--syntax-number)" },
  { tag: tags.comment, color: "var(--syntax-comment)", fontStyle: "italic" },
]);

export const theme = [frame, syntaxHighlighting(code)];
