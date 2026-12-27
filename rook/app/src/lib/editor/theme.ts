// CodeMirror's look, on Rook's design tokens. Custom properties reach into the
// editor's shadow root; the rest of Rook's CSS does not.
import { HighlightStyle, syntaxHighlighting } from "@codemirror/language";
import { EditorView } from "@codemirror/view";
import { tags } from "@lezer/highlight";
import { GUIDE_LEVELS, GUIDE_STEPS } from "./guides";

/** A thin line at each step of a line's indent, behind its text. */
function guideLines(): Record<string, Record<string, string>> {
  const line = "var(--editor-guide) 0 var(--editor-guide-width), transparent var(--editor-guide-width)";
  return Object.fromEntries(
    GUIDE_STEPS.flatMap((step) =>
      Array.from({ length: GUIDE_LEVELS }, (_, at) => [
        `.cm-line.cm-guides-${step}-${at + 1}`,
        {
          backgroundImage: `repeating-linear-gradient(to right, ${line} ${step}ch)`,
          backgroundSize: `${step * (at + 1)}ch 100%`,
          backgroundRepeat: "no-repeat",
          backgroundOrigin: "content-box",
        },
      ]),
    ),
  );
}

const frame = EditorView.theme(
  {
    "&": {
      height: "100%",
      color: "var(--primary)",
      backgroundColor: "var(--editor-bg)",
      fontSize: "var(--editor-code-size)",
    },
    "&.cm-focused": { outline: "none" },
    ".cm-scroller": { fontFamily: "var(--mono)", lineHeight: "var(--mono-leading)" },
    ".cm-gutters": { color: "var(--editor-gutter)", backgroundColor: "var(--editor-bg)", border: "none" },
    ".cm-activeLineGutter": { color: "var(--primary)", backgroundColor: "var(--editor-line)" },
    // See-through: the selection is drawn under the line.
    ".cm-activeLine": { backgroundColor: "var(--editor-line)" },
    ".cm-cursor": { borderLeftColor: "var(--primary)" },
    "&.cm-focused .cm-matchingBracket, .cm-matchingBracket": {
      backgroundColor: "var(--editor-bracket)",
      boxShadow: "var(--chosen)",
    },
    "&.cm-focused .cm-nonmatchingBracket, .cm-nonmatchingBracket": {
      backgroundColor: "transparent",
      textDecoration: "underline wavy",
    },
    ...guideLines(),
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

// The first rule that fits a tag wins, and a narrower tag is looked at first.
const code = HighlightStyle.define([
  { tag: [tags.keyword, tags.modifier, tags.operator], color: "var(--syntax-keyword)" },
  { tag: [tags.typeName, tags.className, tags.namespace], color: "var(--syntax-type)" },
  {
    tag: [tags.function(tags.variableName), tags.function(tags.propertyName), tags.macroName],
    color: "var(--syntax-name)",
  },
  { tag: tags.propertyName, color: "var(--syntax-property)" },
  { tag: [tags.attributeName, tags.meta], color: "var(--syntax-attribute)" },
  { tag: tags.tagName, color: "var(--syntax-tag)" },
  { tag: [tags.string, tags.attributeValue], color: "var(--syntax-text)" },
  { tag: [tags.regexp, tags.escape, tags.special(tags.string)], color: "var(--syntax-regexp)" },
  { tag: tags.number, color: "var(--syntax-number)" },
  { tag: [tags.bool, tags.null, tags.atom, tags.constant(tags.variableName)], color: "var(--syntax-constant)" },
  { tag: tags.comment, color: "var(--syntax-comment)", fontStyle: "italic" },
  { tag: tags.heading, color: "var(--syntax-heading)", fontWeight: "bold" },
  { tag: [tags.link, tags.url], color: "var(--syntax-link)", textDecoration: "underline" },
  { tag: [tags.punctuation, tags.separator, tags.bracket], color: "var(--syntax-punctuation)" },
  { tag: tags.emphasis, fontStyle: "italic" },
  { tag: tags.strong, fontWeight: "bold" },
]);

export const theme = [frame, syntaxHighlighting(code)];
