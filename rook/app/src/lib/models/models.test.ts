// Tests for the Models page: every state of the report, and what it offers.
import { mockIPC } from "@tauri-apps/api/mocks";
import { flushSync } from "svelte";
import { afterEach, expect, test, vi } from "vitest";
import { $, all, buttons, cleanUp, settle, show, textIn, use } from "../hub/fixtures/screen";
import { sections } from "../shell/navigation";
import Models from "./Models.svelte";

afterEach(async () => {
  vi.restoreAllMocks();
  await cleanUp();
});

const model = (changes = {}) => ({
  name: "Small",
  purpose: "chat",
  runner: "ollama",
  download_gib: 2,
  memory_gib: 4,
  fit: "fits",
  state: "installed",
  ...changes,
});
const report = (models: unknown[], problems: unknown[] = []) => ({ kind: "report", data: { models }, problems });

/** Shows the page over these answers, the last one repeating. */
async function open(...answers: unknown[]) {
  const calls: string[] = [];
  mockIPC((command) => {
    calls.push(command);
    return answers.length > 1 ? answers.shift() : answers[0];
  });
  show(Models);
  await settle();
  return calls;
}

const page = () => textIn(document.body);
const rows = () => all("ul[aria-label=Models] li").map(textIn);

test("Models has its line in the sidebar", () => {
  expect(sections.find((section) => section.id === "models")).toMatchObject({ label: "Models", icon: "models" });
});

test("each model shows its name, purpose, runner, size, state and fit", async () => {
  const calls = await open(
    report([
      model(),
      model({ name: "Paint", runner: "comfyui", download_gib: 12, memory_gib: 16, state: "damaged", fit: "too_big" }),
      model({ name: "New", state: "half_done", fit: "fits_with_offload", runner: "llama.cpp" }),
    ]),
  );
  expect(rows()).toEqual([
    "Small chat Ollama · 2 GiB download · needs 4 GiB of memory Installed · Fits this PC",
    "Paint chat ComfyUI · 12 GiB download · needs 16 GiB of memory Damaged · Too big for this PC",
    "New chat llama.cpp · 2 GiB download · needs 4 GiB of memory half_done · Fits, with part of it on the processor",
  ]);
  expect(calls).toEqual(["zanmarchy_models"]);
  // Nothing is missing, so nothing is said about installing.
  expect(page()).not.toContain("install models");
  expect(buttons()).toEqual(["Check again"]);
});

test("for a missing model it offers only the preview command, which it copies", async () => {
  const copy = vi.fn().mockResolvedValue(undefined);
  vi.spyOn(navigator, "clipboard", "get").mockReturnValue({ writeText: copy } as unknown as Clipboard);
  await open(report([model({ state: "missing" })]));
  expect(page()).toContain("zanmarchy can't install models yet.");
  expect(all("code").map(textIn)).toEqual(["zanmarchy models install --all --dry-run"]);
  expect(buttons()).toEqual(["Check again", "Copy the command"]);
  await use("Copy the command");
  expect(copy).toHaveBeenCalledWith("zanmarchy models install --all --dry-run");
  expect(page()).toContain("Copied.");

  copy.mockRejectedValue(new Error("no"));
  await use("Copy the command");
  expect(page()).toContain("Copying did not work");
});

test("a failed check is said above the models, and hidden characters are written out", async () => {
  await open(report([model({ name: "a\u202eb" })], [{ id: "models", message: "model check\u202e failed" }]));
  expect(textIn($("[role=alert]"))).toContain("model check");
  expect(page()).not.toContain("\u202e");
  expect(rows()).toHaveLength(1);
});

test("it says that it is asking, and that there is nothing to show", async () => {
  let answer: (value: unknown) => void = () => {};
  await open(new Promise((done) => (answer = done)));
  expect(textIn($("[role=status]"))).toBe("Asking zanmarchy…");
  expect($("button")?.getAttribute("aria-disabled")).toBe("true");
  answer(report([]));
  await settle();
  expect(page()).toContain("zanmarchy lists no models.");
  expect($("[role=status]")).toBeNull();
});

test.each([
  [{ kind: "missing" }, "zanmarchy was not found"],
  [{ kind: "unknown_schema", version: 7 }, "schema version 7"],
  [{ kind: "failed", why: "no checkout found" }, "no checkout found"],
])("it says why there is no list: %o", async (answer, words) => {
  await open(answer);
  expect(textIn($("[role=alert]"))).toContain(words);
  expect(rows()).toEqual([]);
});

test("a call that fails is an error too", async () => {
  mockIPC(() => Promise.reject("not allowed"));
  show(Models);
  await settle();
  expect(textIn($("[role=alert]"))).toContain("not allowed");
});

test("Check again asks again, once at a time, and keeps the focus", async () => {
  let answer: (value: unknown) => void = () => {};
  const calls = await open({ kind: "missing" }, new Promise((done) => (answer = done)));
  await use("Check again");
  expect(calls).toHaveLength(2);
  await use("Check again");
  expect(calls).toHaveLength(2);
  answer(report([model()]));
  await settle();
  flushSync();
  expect(rows()).toHaveLength(1);
  expect($("[role=alert]")).toBeNull();
  expect(textIn(document.activeElement)).toBe("Check again");
});
