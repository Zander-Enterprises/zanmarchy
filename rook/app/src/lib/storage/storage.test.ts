// Tests for the Storage page: true sizes, what it says about gaps, and that
// nothing is measured until asked.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, expect, test } from "vitest";
import { sections } from "../shell/navigation";
import Storage from "./Storage.svelte";
import { bytes, isOver, layout, partsOf, sizeWords, type Scan, type Usage } from "./usage";

const GIB = 1024 ** 3;
const scanned: Scan = {
  parts: [
    { kind: "caches", bytes: 20 * GIB, at_least: false },
    { kind: "media", bytes: 40 * GIB, at_least: false },
    { kind: "models", bytes: 10 * GIB, at_least: false },
    { kind: "downloads", bytes: 1024, at_least: false },
  ],
  stopped: false,
  unread: false,
};
const disk: Usage = { total: 200 * GIB, used: 90 * GIB, free: 100 * GIB, btrfs: false, scan: null };

let shown: ReturnType<typeof mount> | undefined;
let asked: unknown[] = [];

afterEach(async () => {
  if (shown) await unmount(shown);
  shown = undefined;
  asked = [];
  clearMocks();
  document.body.replaceChildren();
});

const settle = async () => {
  for (let turns = 0; turns < 10; turns++) await new Promise((done) => setTimeout(done));
  flushSync();
};

/** Shows the page; `answer` is what the backend says to each call. */
async function show(answer: (scan: boolean) => Usage | Promise<Usage>) {
  mockIPC((command, args) => {
    asked.push([command, args]);
    return answer((args as { scan: boolean }).scan);
  });
  shown = mount(Storage, { target: document.body, props: {} });
  await settle();
}

const found = (scan: Scan, more: Partial<Usage> = {}) => (withFolders: boolean) =>
  ({ ...disk, ...more, scan: withFolders ? scan : null });
const all = (selector: string) => [...document.querySelectorAll<HTMLElement>(selector)];
const text = () => document.body.textContent?.replace(/\s+/g, " ") ?? "";
const press = async (label: string) => {
  const button = all("button").find((one) => one.textContent?.trim() === label);
  expect(button, label).toBeDefined();
  button?.click();
  await settle();
};
const measured = async (scan: Scan, more: Partial<Usage> = {}) => {
  await show(found(scan, more));
  await press("Measure folders");
};
const names = () => all(".map button").map((block) => block.getAttribute("aria-label"));

test("Storage is a section of the sidebar", () => {
  expect(sections.find((section) => section.id === "storage")).toMatchObject({ label: "Storage", icon: "storage" });
});

test("opening the page asks for used and free space only", async () => {
  await show(found(scanned));

  expect(asked).toEqual([["disk_usage", { scan: false }]]);
  expect(text()).toContain("90 GiB used of 200 GiB · 100 GiB free");
  expect(all(".map")).toHaveLength(0);
});

test("a scan starts at the button, which keeps the focus and takes no second press", async () => {
  let finish: (usage: Usage) => void = () => {};
  await show((scan) => (scan ? new Promise((done) => (finish = done)) : disk));
  all("button")[0]?.focus();
  await press("Measure folders");
  await press("Measure folders");

  expect(asked).toHaveLength(2);
  expect(asked[1]).toEqual(["disk_usage", { scan: true }]);
  expect(text()).toContain("Measuring folders. This can take half a minute.");
  expect(all("[role=status]").map((one) => one.textContent)).toContain("Measuring folders.");
  expect(all("button")[0]?.getAttribute("aria-disabled")).toBe("true");

  finish({ ...disk, scan: scanned });
  await settle();
  expect(document.activeElement?.textContent?.trim()).toBe("Measure again");
  expect(all("[role=status]").map((one) => one.textContent)).toContain("Measured.");
});

test("the map names every part with its size, and the rest of the used space as Other", async () => {
  await measured(scanned);

  expect(names()).toEqual([
    "Media: 40 GiB",
    "Caches: 20 GiB",
    "Other: 20 GiB",
    "Models: 10 GiB",
    "Downloads: 1 KiB",
  ]);
  expect(text()).not.toMatch(/at least|not read|btrfs|more than/);
});

test("choosing a block says what it counts", async () => {
  await measured(scanned);
  const caches = all(".map button")[1];
  caches?.focus();
  flushSync();

  expect(caches?.getAttribute("aria-pressed")).toBe("true");
  expect(document.querySelector("footer")?.textContent).toContain(".cache in your home folder");
});

test("the list has every part, empty and unread ones too", async () => {
  const parts = [...scanned.parts, { kind: "documents" as const, bytes: 0, at_least: true }];
  await measured({ parts, stopped: false, unread: true });
  expect(names().join()).not.toContain("Documents");

  await press("List");

  expect(all("tbody th").map((cell) => cell.textContent?.trim())).toEqual([
    "Media", "Caches", "Other", "Models", "Downloads", "Documents",
  ]);
  expect(all("tbody tr")[5]?.textContent).toContain("not read");
  expect(all(".map")).toHaveLength(0);
});

test("a scan that stopped or could not read says so", async () => {
  const parts = [{ kind: "caches" as const, bytes: 20 * GIB, at_least: true }];
  await measured({ parts, stopped: true, unread: false });

  expect(text()).toContain("Rook stopped at its limit");
  expect(text()).toContain("What was not measured is in Other.");
  expect(text()).not.toContain("Some folders were not read");
  expect(names()).toContain("Caches: at least 20 GiB");
  expect(all("[role=status]").map((one) => one.textContent)).toContain("Measured, but not all of it.");
});

test("a folder that could not be read is said, with no word of a limit", async () => {
  await measured({ parts: scanned.parts, stopped: false, unread: true });

  expect(text()).toContain("Some folders were not read");
  expect(text()).toContain("What was not measured is in Other.");
  expect(text()).not.toContain("stopped at its limit");
});

test("on btrfs the page says the parts can add up to more", async () => {
  await measured(scanned, { btrfs: true });

  expect(text()).toContain("This disk is btrfs");
  expect(text()).not.toContain("Other cannot be told");
});

test("parts over the used space leave Other out and keep the disk's own total", async () => {
  await measured(scanned, { used: 50 * GIB });

  expect(names().join()).not.toContain("Other");
  expect(text()).toContain("Other cannot be told");
  expect(text()).toContain("50 GiB used of 200 GiB");
});

test("a failed scan keeps what was known and can be tried again", async () => {
  let fails = true;
  await show((scan) => {
    if (scan && fails) throw "A scan is already running.";
    return { ...disk, scan: scan ? scanned : null };
  });
  await press("Measure folders");
  expect(document.querySelector("[role=alert]")?.textContent).toContain("A scan is already running.");
  expect(text()).toContain("90 GiB used");

  fails = false;
  await press("Try again");
  expect(document.querySelector("[role=alert]")).toBeNull();
  expect(names()).toHaveLength(5);
});

test("a failed opening tries the disk again, without measuring", async () => {
  await show(() => {
    throw "Rook could not measure this disk.";
  });
  expect(document.querySelector("[role=alert]")?.textContent).toContain("could not measure");
  await press("Try again");

  expect(asked).toEqual([["disk_usage", { scan: false }], ["disk_usage", { scan: false }]]);
});

test.each([2, 0.5])("each block has its share of the area and none overlaps, at %s", (shape) => {
  const parts = partsOf(disk.used, scanned);
  const blocks = layout(parts, shape);

  expect(blocks).toHaveLength(5);
  for (const block of blocks) {
    expect(block.width * block.height).toBeCloseTo((block.bytes / disk.used) * 10_000, 8);
    for (const other of blocks.filter((one) => one !== block)) {
      const apart =
        block.left + block.width <= other.left + 1e-9 || other.left + other.width <= block.left + 1e-9 ||
        block.top + block.height <= other.top + 1e-9 || other.top + other.height <= block.top + 1e-9;
      expect(apart).toBe(true);
    }
  }
});

test("there is never a negative part, and an empty one gets no block", () => {
  expect(partsOf(GIB, scanned).every((part) => part.bytes >= 0)).toBe(true);
  expect(isOver(GIB, scanned)).toBe(true);
  expect(isOver(90 * GIB, scanned)).toBe(false);
  expect(layout([{ kind: "models", bytes: 0, at_least: false }], 2)).toEqual([]);
});

test("parts that come to exactly the used space leave no Other", () => {
  const exactly = scanned.parts.reduce((all, part) => all + part.bytes, 0);

  expect(partsOf(exactly, scanned).map((part) => part.kind)).not.toContain("other");
  expect(isOver(exactly, scanned)).toBe(false);
});

test("sizes are in binary units", () => {
  expect([0, 1, 1023, 1024, 1536, 10 * GIB, 1024 * GIB, 1024 * 1024 - 1].map(bytes)).toEqual([
    "0 bytes", "1 byte", "1023 bytes", "1 KiB", "1.5 KiB", "10 GiB", "1 TiB", "1 MiB",
  ]);
  expect(sizeWords({ kind: "caches", bytes: 0, at_least: false })).toBe("0 bytes");
});

// The tests have no layout, so the rules themselves are read: words never leave
// their block, and a block too small for them shows none.
test("a block too small for its words shows none", () => {
  const page = readFileSync(join(import.meta.dirname, "Storage.svelte"), "utf8");
  const tokens = readFileSync(join(import.meta.dirname, "../tokens/tokens.css"), "utf8");

  expect(page.match(/\.map button \{[^}]*\}/)?.[0]).toContain("overflow: hidden");
  expect(page).toContain("container: storage-block / size");
  expect(page.match(/\.words \{[^}]*\}/)?.[0]).toContain("display: var(--storage-words)");
  expect(tokens).toMatch(/@container storage-block [^{]+\{\s*\.storage-block > \* \{\s*--storage-words: none/);
});
