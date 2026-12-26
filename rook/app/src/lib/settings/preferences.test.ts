// Tests for the app's own block in Settings: what it shows and what it sends.
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, expect, test, vi } from "vitest";
import Preferences from "./Preferences.svelte";

let mounted: Record<string, unknown> | undefined;

afterEach(() => {
  if (mounted) void unmount(mounted);
  mounted = undefined;
  document.body.replaceChildren();
  clearMocks();
});

/** A backend that keeps the switch, and can't save it if `refusal` is given. */
function backend(on: boolean, refusal = "") {
  const calls: unknown[] = [];
  mockIPC((command, args) => {
    if (command === "notices_on") return on;
    if (command === "text_size") return 100;
    calls.push([command, args]);
    on = (args as { on: boolean }).on;
    if (refusal) throw refusal;
  });
  return calls;
}

const box = () => document.querySelector("input[type=checkbox]") as HTMLInputElement;

async function show() {
  mounted = mount(Preferences, { target: document.body });
  await vi.waitFor(() => expect(box().disabled).toBe(false));
}

test("the switch shows what is kept and sends a change", async () => {
  const calls = backend(true);
  await show();
  expect(box().checked).toBe(true);
  box().click();
  flushSync();
  await vi.waitFor(() => expect(calls).toEqual([["notices_set", { on: false }]]));
  expect(box().checked).toBe(false);
  expect(document.querySelector("[role=alert]")).toBeNull();
});

test("the size is shown and its three buttons change it", async () => {
  let percent = 100;
  const changes: unknown[] = [];
  mockIPC((command, args) => {
    if (command === "notices_on") return true;
    if (command === "text_size") return percent;
    changes.push((args as { change: string }).change);
    percent += 10;
    return percent;
  });
  await show();
  const shown = () => document.querySelector("[role=status]")?.textContent;
  await vi.waitFor(() => expect(shown()).toBe("Size of everything: 100 %"));
  const buttons = [...document.querySelectorAll("button")];
  expect(buttons.map((button) => button.textContent)).toEqual(["Smaller", "Larger", "Normal size"]);
  for (const button of buttons) button.click();
  await vi.waitFor(() => expect(shown()).toBe("Size of everything: 130 %"));
  expect(changes).toEqual(["smaller", "larger", "normal"]);
});

test("a switch that can't be saved says so and shows what holds", async () => {
  backend(false, "no data folder");
  await show();
  box().click();
  await vi.waitFor(() => expect(document.querySelector("[role=alert]")?.textContent).toContain("no data folder"));
  expect(box().checked).toBe(true);
});
