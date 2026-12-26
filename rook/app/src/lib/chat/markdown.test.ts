// Tests for taking an answer's Markdown apart and for how it is drawn.
import { flushSync, mount, unmount } from "svelte";
import { afterEach, expect, test } from "vitest";
import { answer } from "./fixtures/backend";
import { type Block, type Inline, inlineOf, isTooLong, LONGEST, parse, piecesOf } from "./markdown";
import MessageView from "./MessageView.svelte";

let shown: ReturnType<typeof mount> | undefined;

afterEach(async () => {
  if (shown) await unmount(shown);
  shown = undefined;
});

const words = (text: string): Block => ({ type: "paragraph", children: [text] });
const code = (text: string, label = ""): Block => ({ type: "code", label, text });
const list = (items: Block[][], start: number | null = null): Block => ({ type: "list", start, items });
const strong = (...children: Inline[]): Inline => ({ type: "strong", children });
const em = (...children: Inline[]): Inline => ({ type: "em", children });

test("headings, rules and quotes", () => {
  expect(parse("# One ##\n### Three C#\n---\n> a\n> # b\ndone")).toEqual([
    { type: "heading", level: 1, children: ["One"] },
    { type: "heading", level: 3, children: ["Three C#"] },
    { type: "rule" },
    { type: "quote", blocks: [words("a"), { type: "heading", level: 1, children: ["b"] }] },
    words("done"),
  ]);
  expect(parse("#no\n* * *")).toEqual([words("#no"), { type: "rule" }]);
});

test("bulleted and numbered lists, nested, with code in an item", () => {
  expect(parse("- a\n  - b\n\n    c\n- d")).toEqual([
    list([[words("a"), list([[words("b"), words("c")]])], [words("d")]]),
  ]);
  expect(parse("3. Run:\n   ```sh\n   ls\n\n     -l\n   ```\n4) then\n- else")).toEqual([
    list([[words("Run:"), code("ls\n\n  -l", "sh")], [words("then")]], 3),
    list([[words("else")]]),
  ]);
});

test("a year or a number at a line's start stays in its sentence", () => {
  expect(parse("It was\n1986. A year.")).toEqual([words("It was\n1986. A year.")]);
  expect(parse("Do:\n1. this")).toEqual([words("Do:"), list([[words("this")]], 1)]);
});

test("tables, with alignment, a bar in a cell, and nothing lost from a long row", () => {
  expect(parse("| a | b |\n|:--|--:|\n| 1 \\| 2 | 3 | 4 |\nafter")).toEqual([
    { type: "table", align: ["left", "right"], head: [["a"], ["b"]], rows: [[["1 | 2"], ["3 | 4"]]] },
    words("after"),
  ]);
  expect(parse("a | b\nc")).toEqual([words("a | b\nc")]);
});

test("a table that is still being written is a table already", () => {
  const table = (rows: Inline[][][] = []) => [{ type: "table", align: [null, null], head: [["a"], ["b"]], rows }];
  for (const half of ["| a | b |", "| a | b |\n", "| a | b |\n|--", "| a | b |\n|---|-"]) {
    expect(parse(half, true)).toEqual(table());
  }
  expect(parse("| a | b |\n|---|---|\n| 1", true)).toEqual(table([[["1"]]]));
  expect(parse("| a | b |")).toEqual([words("| a | b |")]);
});

test("bold, italic, code and what is no mark", () => {
  expect(inlineOf("**a** *b* __c__ _d_ ***e*** **f *g* h**")).toEqual(
    [strong("a"), " ", em("b"), " ", strong("c"), " ", em("d"), " ", strong(em("e")), " ", strong("f ", em("g"), " h")],
  );
  expect(inlineOf("snake_case_name 2 * 3 * 4 **open")).toEqual(["snake_case_name 2 * 3 * 4 **open"]);
  expect(inlineOf("\\*not\\* `a*b*` `` ` `` `open")).toEqual([
    "*not* ",
    { type: "code", text: "a*b*" },
    " ",
    { type: "code", text: "`" },
    " `open",
  ]);
});

test("links and images keep their address; what only looks like one stays as written", () => {
  expect(inlineOf("[**a**](http://x.test/(1)) ![b](c.png)")).toEqual([
    { type: "link", children: [strong("a")], address: "http://x.test/(1)" },
    " ",
    { type: "image", alt: "b", address: "c.png" },
  ]);
  for (const text of ["[a] (b)", "[a](b c)", '[a](b "title")', "[a](", "a]", "![a"]) {
    expect(inlineOf(text)).toEqual([text]);
  }
});

test("the answer is cut at blank lines and around code, and a list stays whole", () => {
  expect(piecesOf("a\n\nb\n```\n1\n\n2\n```\nc")).toEqual(["a", "b", "```\n1\n\n2\n```", "c"]);
  expect(piecesOf("- a\n\n- b\n\n  c\n\nd")).toEqual(["- a\n\n- b\n\n  c", "d"]);
  expect(piecesOf("1. x\n\n   ```\n   y\n\n   z\n   ```\n\ne")).toEqual(["1. x\n\n   ```\n   y\n\n   z\n   ```", "e"]);
  // A block left open in an item ends with the item.
  expect(piecesOf("- ```\n  a\nb\n\nc")).toEqual(["- ```\n  a\nb", "c"]);
  expect(piecesOf("\n\n \n")).toEqual([]);
});

test("a very long piece of words is shown plain, a long block of code is not", () => {
  expect(isTooLong("a".repeat(LONGEST + 1))).toBe(true);
  expect(isTooLong(`\`\`\`\n${"a".repeat(LONGEST)}`)).toBe(false);
});

// Each would take many seconds, or overflow the stack, if a step were not linear.
test.each([
  ["many opened styles", "*a ".repeat(100_000)],
  ["styles opened and closed", `${"*a ".repeat(30_000)}${"a* ".repeat(30_000)}`],
  ["underscores and stars in turn", "**_a ".repeat(40_000) + "a_** ".repeat(40_000)],
  ["many brackets", "[".repeat(100_000) + "]".repeat(100_000)],
  ["many links that never close", "[a](".repeat(20_000)],
  ["backtick runs of every length", Array.from({ length: 600 }, (_, at) => `${"`".repeat(at + 1)} `).join("")],
  ["deep quotes", `${">".repeat(100_000)} a`],
  ["deeper and deeper lists", Array.from({ length: 700 }, (_, at) => `${" ".repeat(at * 2)}- a`).join("\n")],
  ["markers on one line", "- ".repeat(100_000)],
  ["a table with a very wide head", `${"|a".repeat(30_000)}\n${"|-".repeat(30_000)}\n${"|b\n".repeat(30_000)}`],
  ["spaces before a closing mark", `# a${" ".repeat(200_000)}b`],
  ["blank lines in a list", `- a${"\n".repeat(200_000)}b`],
  ["a fence with an odd line end", `${"`".repeat(100_000)}\u2028x\``],
  ["a long run of rule marks", `${"- ".repeat(100_000)}x`],
])("%s doesn't hold up the window", { timeout: 2000 }, (_, text) => {
  const before = performance.now();
  for (const piece of piecesOf(text)) parse(piece, true);
  expect(performance.now() - before).toBeLessThan(1500);
});

test("an answer of 200 KB is cut and taken apart quickly", { timeout: 4000 }, () => {
  const part = "## Head\n\nSome **bold** words, `code` and [a link](http://x.test).\n\n- one\n- two\n\n| a |\n|---|\n| 1 |\n\n";
  const text = part.repeat(Math.ceil(200_000 / part.length));
  const before = performance.now();
  const blocks = piecesOf(text).flatMap((piece) => parse(piece));
  expect(performance.now() - before).toBeLessThan(1000);
  expect(blocks.length).toBeGreaterThan(5000);
});

/** Shows one answer. */
function show(text: string): HTMLElement {
  const message = answer(2, { text, state: "complete" });
  const props = { message, isWaiting: false, refused: [], unasked: [], changed: [], session: null, isBusy: false, say: () => {} };
  shown = mount(MessageView, { target: document.body, props });
  flushSync();
  return document.querySelector("article") as HTMLElement;
}

test("Markdown is drawn as elements", () => {
  const article = show("## T\n\n**b** *i* `c`\n\n- a\n  1. n\n\n> q\n\n| h |\n|---|\n| d |\n\n---");
  for (const selector of ["h3", "strong", "em", "code.inline", "ul ol li", "blockquote p", "th", "td", "hr"]) {
    expect([selector, article.querySelector(selector) !== null]).toEqual([selector, true]);
  }
  expect(article.querySelector(".table")?.getAttribute("tabindex")).toBe("0");
});

test("HTML stays text, no image is loaded and no link can be pressed", () => {
  const html = '<img src="http://x.test/a.png" onerror="x"><script>1</script>';
  const article = show(`${html}\n\n# ${html}\n\n| ${html} |\n|---|\n\n[go](javascript:alert) ![pic](http://x.test/p.png)`);
  expect(article.querySelectorAll("img, script, a, iframe, video, [href], [src], [onerror]").length).toBe(0);
  expect(article.querySelector("h3")?.textContent).toBe(html);
  expect(article.querySelector("th")?.textContent).toBe(html);
  expect(article.textContent).toContain("go (javascript:alert)");
  expect(article.textContent).toContain("Image, not loaded: pic (http://x.test/p.png)");
});

test("unseen characters are written out in code, inline code and addresses", () => {
  const article = show("`a\u202eb` [x](http://a\u200b.test)\n\n```\u202e\nc\u202e\n```");
  expect(article.querySelector("code.inline")?.textContent).toBe("a\\u{202e}b");
  expect(article.querySelector(".address")?.textContent).toBe("http://a\\u{200b}.test");
  expect(article.querySelector(".code code")?.textContent).toBe("c\\u{202e}");
  expect(article.querySelector(".code .note")?.textContent).toBe("Code · \\u{202e}");
});
