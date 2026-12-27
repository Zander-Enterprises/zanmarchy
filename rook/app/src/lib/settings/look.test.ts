// Tests for the editor's look: the Editor page in Settings, and what it sends.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, expect, test, vi } from "vitest";
import type { Look } from "../editor/look.svelte";

const KEPT: Look = {
  theme: "dim",
  font_size: 16,
  tab_width: 2,
  wrap: true,
  line_numbers: false,
  indent_guides: false,
};

let close = () => {};

afterEach(() => {
  close();
  close = () => {};
  document.body.replaceChildren();
  clearMocks();
});

/** A backend that keeps `KEPT` at first. Each save waits for `answer`. */
function backend(refusal = "") {
  const saved: Look[] = [];
  const waiting: (() => void)[] = [];
  let reads = 0;
  mockIPC((command, args) => {
    if (command === "editor_look") {
      reads++;
      return { ...KEPT };
    }
    saved.push((args as { look: Look }).look);
    return new Promise<void>((done, failed) => {
      waiting.push(() => (refusal ? failed(refusal) : done()));
    });
  });
  const answer = () => waiting.shift()?.();
  const last = () => saved[saved.length - 1];
  return { saved, last, answer, reads: () => reads };
}

/** The settings as a new window has them. */
async function newWindow() {
  vi.resetModules();
  const { flushSync, mount, unmount } = await import("svelte");
  const settings = await import("./lookSettings.svelte");
  const { look, USUAL } = await import("../editor/look.svelte");
  const Page = (await import("./EditorSettings.svelte")).default;
  const show = () => {
    const page = mount(Page, { target: document.body });
    close = () => void unmount(page);
    flushSync();
  };
  return { ...settings, look, USUAL, show, flushSync };
}

const controls = () => [...document.querySelectorAll<HTMLInputElement>("select, input, button")];
const boxes = () => [...document.querySelectorAll<HTMLInputElement>("input[type=checkbox]")];
const selects = () => [...document.querySelectorAll("select")];

function choose(select: HTMLSelectElement, value: string) {
  select.value = value;
  select.dispatchEvent(new Event("change", { bubbles: true }));
}

test("the look is read once, as the window opens", async () => {
  const kept = backend();
  const { readLook, look } = await newWindow();
  await Promise.all([readLook(), readLook()]);
  expect(look).toEqual(KEPT);
  expect(kept.reads()).toBe(1);
  expect(readFileSync(join(import.meta.dirname, "../../main.ts"), "utf8")).toContain("readLook();");
});

test("the controls wait for the kept look, then show it", async () => {
  backend();
  const { readLook, show, flushSync } = await newWindow();
  show();
  expect(controls().every((control) => control.disabled)).toBe(true);
  await readLook();
  flushSync();
  expect(controls().every((control) => !control.disabled)).toBe(true);
  expect(selects().map((select) => select.value)).toEqual(["dim", "16", "2"]);
  expect(boxes().map((box) => box.checked)).toEqual([true, false, false]);
});

test("each control applies at once and saves; Back to the usual undoes them all", async () => {
  const kept = backend();
  const { readLook, show, look, USUAL, flushSync } = await newWindow();
  await readLook();
  show();
  const [theme, size, tab] = selects() as [HTMLSelectElement, HTMLSelectElement, HTMLSelectElement];
  choose(theme, "contrast");
  choose(size, "20");
  choose(tab, "8");
  for (const box of boxes()) box.click();
  const chosen = { theme: "contrast", font_size: 20, tab_width: 8, wrap: false, line_numbers: true, indent_guides: true };
  expect(look).toEqual(chosen);

  document.querySelector("button")?.click();
  flushSync();
  expect(look).toEqual(USUAL);
  expect(selects().map((select) => select.value)).toEqual(["dark", "13", "4"]);
  await vi.waitFor(() => {
    kept.answer();
    expect(kept.last()).toEqual(USUAL);
  });
});

test("a save waits for the one before it, so quick changes end with the last", async () => {
  const kept = backend();
  const { changeLook } = await newWindow();
  void changeLook({ theme: "rook" });
  const last = changeLook({ theme: "contrast" });
  await vi.waitFor(() => expect(kept.saved.length).toBe(1));
  await new Promise((done) => setTimeout(done));
  expect(kept.saved.length).toBe(1);
  kept.answer();
  await vi.waitFor(() => expect(kept.saved.length).toBe(2));
  kept.answer();
  await last;
  expect(kept.last()?.theme).toBe("contrast");
  // The read came first, so what was not changed is the kept value.
  expect(kept.last()?.font_size).toBe(KEPT.font_size);
});

test("a save that fails is said and the choice still holds", async () => {
  const kept = backend("Rook could not save this, so it holds only until Rook closes");
  const { changeLook, readLook, show, look, flushSync } = await newWindow();
  await readLook();
  show();
  const saving = changeLook({ tab_width: 8 });
  await vi.waitFor(() => expect(kept.saved.length).toBe(1));
  kept.answer();
  await saving;
  flushSync();
  expect(document.querySelector("[role=alert]")?.textContent).toContain("until Rook closes");
  expect(look.tab_width).toBe(8);
});

test("the preview is the real editor, read-only", async () => {
  backend();
  const { show } = await newWindow();
  show();
  const content = await vi.waitFor(() => {
    const found = document.querySelector(".preview > div")?.shadowRoot?.querySelector(".cm-content");
    expect(found).toBeTruthy();
    return found!;
  });
  expect(content.getAttribute("aria-label")).toBe("Preview of the editor");
  expect(content.getAttribute("aria-readonly")).toBe("true");
  expect(content.textContent).toContain("struct Shelf");
});
