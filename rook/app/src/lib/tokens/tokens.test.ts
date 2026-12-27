// Keeps raw design values in the token files: every other component and
// stylesheet under src/ may only use tokens. Also checks the tokens and the
// drawings against the handoff, and the text contrast.
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "vitest";
import { appIcons, icons, mark, wordmark } from "../components/icons";

const src = join(import.meta.dirname, "../..");
const design = join(src, "../../design");
const read = (...path: string[]) => readFileSync(join(...path), "utf8");

const withoutComments = (source: string) =>
  source
    .replace(/<!--[\s\S]*?-->/g, "")
    .replace(/\/\*[\s\S]*?\*\//g, "")
    .replace(/^\s*\/\/.*$/gm, "");

const RAW = [
  /#(?:[0-9a-f]{8}|[0-9a-f]{6}|[0-9a-f]{3,4})\b/gi,
  /\b(?:rgba?|hsla?|hwb|lab|lch|oklab|oklch|color|color-mix)\(/gi,
  /(?<!\w)\d*\.?\d+(?:px|r?em|r?ex|r?ch|r?lh|[sld]?v(?:h|w|min|max|b|i)|cq\w+|pt|pc|cm|mm|in|ms|s)\b/gi,
];
// In a declaration that sets a colour, every word must be one of PLAIN_WORDS.
const COLOUR_PROPERTY =
  /(?:^|[;{\s])((?:[\w-]*color|background|border[\w-]*|outline|fill|stroke|box-shadow|text-shadow)\s*:\s*([^;}]+))/gi;
const PLAIN_WORDS = new Set(["none", "transparent", "currentcolor", "inherit", "collapse", "solid", "dashed", "dotted"]);
// These take numbers without a unit.
const NUMBER_PROPERTY = /(?:^|[;{\s])((?:font|font-weight|line-height|z-index)\s*:\s*([^;}]+))/gi;
const BARE_NUMBER = /(?<![\w.%-])-?\d*\.?\d+(?![\w.%])/;

const VALUE = `("[^"]*"|'[^']*'|\\{[^}]*\\}|[^\\s"'{>]+)`;
const COLOUR_ATTRIBUTE = new RegExp(`(?<![\\w:-])(fill|stroke|(?:[\\w-]*-)?color|bgcolor)\\s*=\\s*${VALUE}`, "gi");
const STYLE_ATTRIBUTE = new RegExp(`(?<![\\w:-])style\\s*=\\s*${VALUE}`, "gi");
const STYLE_DIRECTIVE = new RegExp(`(?<![\\w:-])style:([\\w-]+)(?:\\|important)?\\s*=\\s*${VALUE}`, "gi");

/** The fixed text of an attribute: without `{…}`, or the strings inside a `{…}`. */
function fixedText(value: string): string {
  if (value.startsWith("{")) return [...value.matchAll(/(["'`])(.*?)\1/g)].map((match) => match[2]).join(" ");
  return value.replace(/^["']|["']$/g, "").replace(/\{[^}]*\}/g, "");
}

/** Declarations that name a colour, or give a bare number where a token belongs. */
function rawDeclarations(css: string): string[] {
  const withoutTokens = (value: string) => value.replace(/var\(--[\w-]+\)/g, "");
  const colours = [...css.matchAll(COLOUR_PROPERTY)].filter(([, , value = ""]) =>
    (withoutTokens(value).match(/[a-z]+/gi) ?? []).some((word) => !PLAIN_WORDS.has(word.toLowerCase())),
  );
  const numbers = [...css.matchAll(NUMBER_PROPERTY)].filter(([, , value = ""]) => BARE_NUMBER.test(withoutTokens(value)));
  return [...colours, ...numbers].map(([, declaration = ""]) => declaration.trim());
}

/** The raw design values in a component's or stylesheet's source. */
function rawValues(source: string, isCss: boolean): string[] {
  const code = withoutComments(source);
  const found = RAW.flatMap((pattern) => code.match(pattern) ?? []);
  if (isCss) return [...found, ...rawDeclarations(code)];

  const styles = [...code.matchAll(/<style[^>]*>([\s\S]*?)<\/style>/g)].map((match) => match[1] ?? "");
  const markup = code.replace(/<(script|style)\b[\s\S]*?<\/\1>/g, "");
  const attributes = [
    ...[...markup.matchAll(COLOUR_ATTRIBUTE), ...markup.matchAll(STYLE_DIRECTIVE)].map(
      ([, name = "", value = ""]) => `${name}: ${fixedText(value)}`,
    ),
    ...[...markup.matchAll(STYLE_ATTRIBUTE)].map(([, value = ""]) => fixedText(value)),
  ];
  return [...found, ...[...styles, ...attributes].flatMap(rawDeclarations)];
}

/** Custom properties by name, each with the first value it is given. */
function properties(css: string): Map<string, string> {
  const found = new Map<string, string>();
  for (const [, name = "", value = ""] of withoutComments(css).matchAll(/(--[\w-]+)\s*:\s*([^;}]+)/g)) {
    if (!found.has(name)) found.set(name, value.trim());
  }
  return found;
}

/** Everything inside the `@media (query)` blocks, with the optional spaces gone. */
function inMedia(css: string, query: string): string {
  const text = withoutComments(css)
    .replace(/\s+/g, " ")
    .replace(/ ?([{}:;,]) ?/g, "$1")
    .replace(/@media /g, "@media");
  const opening = `@media(${query}){`;
  let inside = "";
  for (let at = text.indexOf(opening); at >= 0; at = text.indexOf(opening, at + 1)) {
    const start = at + opening.length;
    let end = start;
    for (let depth = 1; depth > 0 && end < text.length; end++) {
      if (text[end] === "{") depth++;
      if (text[end] === "}") depth--;
    }
    inside += text.slice(start, end - 1);
  }
  return inside;
}

const TOKEN_FILES = ["tokens.css", "treemap.css", "fonts.css"].map((file) => `lib/tokens/${file}`);
const tokensCss = read(src, "lib/tokens/tokens.css");
const treemap = properties(read(src, "lib/tokens/treemap.css"));
const tokens = new Map([...properties(tokensCss), ...treemap]);
const handoffCss = read(design, "rook.css");
const sources = readdirSync(src, { recursive: true, encoding: "utf8" }).filter(
  (file) => /\.(svelte|css)$/.test(file) && !TOKEN_FILES.includes(file),
);

test("the scan covers the app, the shell, the components and the base rules", () => {
  expect(sources).toEqual(
    expect.arrayContaining(["App.svelte", "lib/shell/Shell.svelte", "lib/components/Button.svelte", "lib/tokens/base.css"]),
  );
});

test.each([
  ["a { color: #fff }", "#fff"],
  ["a { width: 12px }", "12px"],
  ["a { height: 100vh }", "100vh"],
  ["a { margin: -.04em }", ".04em"],
  ["a { transition: color 140ms }", "140ms"],
  ["a { color: white }", "color: white"],
  ["a { border: var(--x, 1px) }", "1px"],
  ["a { background: rgb(0 0 0) }", "rgb("],
  ["a { font-weight: 600 }", "font-weight: 600"],
  ["a { line-height: 1.5 }", "line-height: 1.5"],
  ["a { z-index: 10 }", "z-index: 10"],
])("finds the raw value in the stylesheet %s", (css, expected) => {
  expect(rawValues(css, true)).toContain(expected);
});

test.each([
  ['<path fill="white" />', "fill: white"],
  ["<path stroke={on ? 'red' : 'none'} />", "stroke: red none"],
  ['<p style="color: red">x</p>', "color: red"],
  ['<p style="font-weight: 600">x</p>', "font-weight: 600"],
  ['<p style:color="red">x</p>', "color: red"],
  ["<style>p { color: red }</style>", "color: red"],
])("finds the raw value in the component %s", (component, expected) => {
  expect(rawValues(component, false)).toContain(expected);
});

test("allows tokens, fractions, percentages and plain keywords", () => {
  const css =
    "a { color: var(--primary); border: 0; border-style: dashed; width: 100%; grid-template-columns: 1fr; background: none; font-weight: var(--strong-weight) } /* #fff 1px */";
  expect(rawValues(css, true)).toEqual([]);
  expect(rawValues('<path fill="none" stroke="currentColor" fill-rule="evenodd" style:color={colour} />', false)).toEqual([]);
});

test.each(sources)("%s has no raw design value", (file) => {
  expect(rawValues(read(src, file), file.endsWith(".css"))).toEqual([]);
});

test.each(sources)("%s uses only tokens that exist", (file) => {
  const used = [...read(src, file).matchAll(/var\((--[\w-]+)/g)].map((match) => match[1] ?? "");
  expect(used.filter((name) => !tokens.has(name))).toEqual([]);
});

// A list keeps the browser's indent after its markers are taken away.
test.each(sources)("%s gives every list without markers its own indent", (file) => {
  const rules = withoutComments(read(src, file)).match(/\{[^{}]*list-style:\s*none[^{}]*\}/g) ?? [];
  for (const rule of rules) expect(rule).toMatch(/[\s;{]padding(-left|-inline|-inline-start)?:/);
});

test("on a narrow Git page the left pane stays wide enough for its tabs", () => {
  expect(tokensCss).toContain("--git-side: max(min(var(--git-wish, 220px), 40cqi), 220px);");
});

// The bar's row: the repository, the host, the branch, the push button and Merge.
test("Git's top bar is one row on every page that is not narrow", () => {
  expect(tokensCss).toContain("--git-side: min(var(--git-wish, clamp(260px, 26cqi, 320px)), 45cqi);");
  expect(tokensCss).toContain("--git-host: clamp(150px, 16cqi, 200px);");
  // The first value of each is the one for a page that is not narrow.
  const px = (name: string) => Number(new RegExp(`${name}: (\\d+)px`).exec(tokensCss)?.[1]);
  const branch = px("--git-segment");
  const push = Math.max(branch, px("--git-push-least"));
  const within = (least: number, wish: number, most: number) => Math.min(Math.max(wish, least), most);
  for (let page = 901; page <= 1600; page++) {
    const lead = within(260, 0.26 * page, 320) + within(150, 0.16 * page, 200);
    expect(lead + branch + push + px("--git-slim")).toBeLessThanOrEqual(page);
  }
});

test("every token the handoff names has the handoff's value", () => {
  const handoff = properties(handoffCss);
  expect(handoff.size).toBeGreaterThan(30);
  for (const [name, value] of handoff) expect([name, tokens.get(name)]).toEqual([name, value]);
});

test("reduced motion changes the tokens the handoff changes", () => {
  const query = "prefers-reduced-motion:reduce";
  const handoff = properties(inMedia(handoffCss, query));
  expect(handoff.get("--ease")).toBe("0ms");
  expect(properties(inMedia(tokensCss, query))).toEqual(handoff);
});

/** What the rule with exactly this selector declares, with `color-scheme`. */
function ruleOf(css: string, selector: string): Record<string, string> {
  const text = withoutComments(css).replace(/\s+/g, " ").replace(/ ?([{}:;,]) ?/g, "$1");
  const rule = text.split("}").find((one) => one.trim().startsWith(`${selector}{`)) ?? "";
  const declared = rule.slice(rule.indexOf("{") + 1).split(";").filter(Boolean);
  return Object.fromEntries(declared.map((one) => [one.slice(0, one.indexOf(":")), one.slice(one.indexOf(":") + 1)]));
}

test("the web hub's tokens are Rook's in dark and the hub design's in light", () => {
  const shared = read(design, "hub/tokens.css");
  const hub = read(design, "hub/hub.css");
  const [light, chosen, device] = ["prefers-color-scheme:light", '[data-theme="light"]', ':root:not([data-theme="dark"])'];
  const still = "prefers-reduced-motion:reduce";

  const dark = ruleOf(handoffCss, ":root");
  expect(Object.keys(dark).length).toBeGreaterThan(30);
  expect(ruleOf(shared, ":root")).toEqual(dark);

  const designed = ruleOf(hub, chosen);
  expect(designed["--canvas"]).toBe("#fff");
  expect(ruleOf(shared, chosen)).toEqual(designed);
  expect(ruleOf(inMedia(shared, light), device)).toEqual(ruleOf(inMedia(hub, light), device));
  expect(ruleOf(inMedia(shared, light), device)).toEqual(designed);

  expect(properties(inMedia(shared, still))).toEqual(properties(inMedia(handoffCss, still)));
  const touch = "pointer:coarse),(max-width:900px";
  const taller = properties(inMedia(hub, touch)).get("--hit");
  expect(taller).toBe("44px");
  expect(Object.fromEntries(properties(inMedia(shared, touch)))).toEqual({ "--hit": taller });
});

// A rule added or moved in the web hub's tokens could override those compared above.
test("the web hub's tokens have only the rules they need, in this order", () => {
  const css = withoutComments(read(design, "hub/tokens.css"));
  const selectors = [...css.matchAll(/([^{};]+)\{/g)].map(([, selector = ""]) => selector.trim());
  expect(selectors).toEqual([
    ":root",
    '[data-theme="light"]',
    "@media (prefers-color-scheme: light)",
    ':root:not([data-theme="dark"])',
    "@media (pointer: coarse), (max-width: 900px)",
    ":root",
    "@media (prefers-reduced-motion: reduce)",
    ":root",
  ]);
});

// The handoff changes rules at these sizes, not tokens: each token's value
// beside the rule it comes from.
test.each([
  [
    "max-width:1050px",
    [
      ["--sidebar", "226px", ".rook .shell{grid-template-columns:226px 1fr}"],
      ["--nav-inset", "var(--b)", ".rook .nav{padding-inline:var(--b)}"],
      ["--button-inset", "var(--b)", ".rook .btn{padding-inline:var(--b)}"],
      ["--bar-inset", "var(--d)", ".rook .bar,.rook .scroll{padding-inline:var(--d)}"],
      ["--gutter", "var(--d)", ".rook .dock{width:calc(100% - 32px)}"],
      ["--ancestors", "none", ".rook .trail small,.rook .hide{display:none}"],
      ["--dock-text", "var(--sm)", ".rook .dock{font-size:var(--sm)}"],
    ],
  ],
  [
    "max-height:750px",
    [
      ["--sidebar-top", "var(--b)", ".rook aside{gap:var(--a);padding-top:var(--b)}"],
      ["--sidebar-gap", "var(--a)", ".rook aside{gap:var(--a);padding-top:var(--b)}"],
      ["--nav-height", "29px", ".rook .nav{min-height:29px}"],
      ["--page-top", "var(--c)", ".rook .scroll{padding-block:var(--c)}"],
      ["--field-height", "42px", ".rook textarea{height:42px}"],
    ],
  ],
])("the tokens at %s are the handoff's", (query, rows) => {
  const handoff = inMedia(handoffCss, query);
  for (const [, , rule = ""] of rows) expect(handoff).toContain(rule);
  const ours = properties(inMedia(tokensCss, query));
  expect(Object.fromEntries(ours)).toEqual(Object.fromEntries(rows.map(([name, value]) => [name, value])));
});

test("each treemap colour pair is the one the handoff gives that kind or age", () => {
  const names: Record<string, string> = {
    "Model weights": "--kind-models",
    Media: "--kind-media",
    Code: "--kind-code",
    Caches: "--kind-caches",
    Documents: "--kind-documents",
    Apps: "--kind-apps",
    Conversations: "--kind-conversations",
    "Security quarantine": "--kind-quarantine",
    Backups: "--kind-backups",
    "System files": "--kind-system",
    Other: "--kind-other",
    "This week": "--age-week",
    "7–29 days": "--age-month",
    "30–59 days": "--age-two-months",
    "60+ days": "--age-older",
  };
  const script = read(design, "storage.js");
  const colour = "'(#[0-9a-f]{6})'";
  const kinds = [...script.matchAll(new RegExp(`(?:'([^']+)'|(\\w+)):\\[${colour},${colour}\\]`, "g"))].map(
    ([, quoted, plain, dark, light]) => [quoted ?? plain, dark, light],
  );
  const ages = [...script.matchAll(new RegExp(`\\[${colour},${colour},'([^']+)'\\]`, "g"))].map(
    ([, dark, light, name]) => [name, dark, light],
  );
  const handoff = [...kinds, ...ages].flatMap(([name = "", dark, light]) => [
    [names[name] ?? name, dark],
    [`${names[name] ?? name}-light`, light],
  ]);
  expect(handoff.length).toBe(30);
  expect(Object.fromEntries(treemap)).toEqual(Object.fromEntries(handoff));
});

/** An SVG file's drawing as one path, its circles written as arcs. */
function drawing(svg: string): string {
  const circles = [...svg.matchAll(/<circle cx="(\d+)" cy="(\d+)" r="(\d+)"\/>/g)].map((match) => {
    const [cx = 0, cy = 0, r = 0] = match.slice(1).map(Number);
    return `M${cx - r} ${cy}a${r} ${r} 0 1 0 ${2 * r} 0 ${r} ${r} 0 1 0-${2 * r} 0`;
  });
  const paths = [...svg.matchAll(/ d="([^"]+)"/g)].map((match) => match[1] ?? "");
  return [...circles, ...paths].join("");
}

test("the drawings are the handoff's", () => {
  const files: Record<keyof typeof icons, string> = {
    chat: "icon15.svg",
    folder: "icon13.svg",
    home: "icon3.svg",
    plus: "icon14.svg",
    apps: "icon16.svg",
    models: "icon17.svg",
    security: "icon18.svg",
    updates: "icon19.svg",
    storage: "icon20.svg",
    git: "git.svg",
    team: "team.svg",
    settings: "icon21.svg",
    server: "../hub/assets/server.svg",
  };
  for (const [name, path] of Object.entries(icons)) {
    expect([name, path]).toEqual([name, drawing(read(design, "assets", files[name as keyof typeof icons]))]);
  }
  expect(drawing(read(design, "assets/icon0.svg"))).toBe(mark + wordmark);
});

test("the app icons are the hub handoff's", () => {
  const files: Record<keyof typeof appIcons, string> = {
    notes: "notes.svg",
    mail: "mail.svg",
    git: "git.svg",
    photos: "photos.svg",
    books: "books.svg",
    passwords: "key.svg",
    shelf: "shelf.svg",
    globe: "globe.svg",
    drives: "drive.svg",
    server: "server.svg",
  };
  for (const [name, path] of Object.entries(appIcons)) {
    expect([name, path]).toEqual([name, drawing(read(design, "hub/assets", files[name as keyof typeof appIcons]))]);
  }
});

function luminance(hex: string): number {
  const digits = hex.slice(1);
  const full = digits.length === 3 ? [...digits].map((d) => d + d).join("") : digits;
  const [r = 0, g = 0, b = 0] = [0, 2, 4]
    .map((at) => parseInt(full.slice(at, at + 2), 16) / 255)
    .map((c) => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

function contrast(a: string, b: string): number {
  const [dark = 0, light = 0] = [a, b].map((name) => luminance(tokens.get(name) ?? "")).sort((x, y) => x - y);
  return (light + 0.05) / (dark + 0.05);
}

test("text meets WCAG AA, and control outlines the 3:1 for controls", () => {
  for (const background of ["--canvas", "--surface", "--hover"]) {
    expect(contrast("--primary", background)).toBeGreaterThanOrEqual(4.5);
    expect(contrast("--secondary", background)).toBeGreaterThanOrEqual(4.5);
  }
  expect(contrast("--control", "--canvas")).toBeGreaterThanOrEqual(3);
  expect(contrast("--control", "--surface")).toBeGreaterThanOrEqual(3);
});
