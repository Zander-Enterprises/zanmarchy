// Tests for "Web apps" under Hub: what is listed, and that opening one asks first.
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, expect, test, vi } from "vitest";
import { OPEN_SETTINGS, type App } from "./protocol";
import WebApps from "./WebApps.svelte";

let mounted: Record<string, unknown> | undefined;

afterEach(() => {
  if (mounted) void unmount(mounted);
  mounted = undefined;
  document.body.replaceChildren();
  clearMocks();
});

const entry = (more: Partial<App>): App => ({
  id: "notes",
  name: "Notes",
  icon: "notes" as App["icon"],
  has_address: true,
  address: "https://notes.example",
  problem: null,
  ...more,
});

async function show(apps: App[]) {
  const opened: unknown[] = [];
  mockIPC((command, args) => {
    if (command === "hub_apps") return apps;
    if (command === "git_pull_browse") opened.push(args);
    return null;
  });
  mounted = mount(WebApps, { target: document.body });
  await vi.waitFor(() => expect(document.body.textContent).not.toContain("Reading the app list"));
  return opened;
}

const button = (label: string) =>
  [...document.querySelectorAll("button")].find((b) => b.textContent?.trim() === label);

test("opening an app asks with its whole address before the browser gets it", async () => {
  const opened = await show([entry({})]);
  button("Open…")!.click();
  flushSync();
  expect(document.querySelector("dialog code")?.textContent).toBe("https://notes.example");
  expect(opened).toEqual([]);
  button("Open in the browser")!.click();
  await vi.waitFor(() => expect(opened).toEqual([{ url: "https://notes.example" }]));
});

test("an app without an address, or with a problem, can't be opened", async () => {
  await show([
    entry({ id: "a", address: null, has_address: false }),
    entry({ id: "b", name: "b\u202eq", problem: "not a web address" }),
  ]);
  expect(button("Open…")).toBeUndefined();
  expect(document.body.textContent).toContain("No address yet.");
  expect(document.body.textContent).toContain("not a web address");
  expect(document.body.textContent).toContain("b\\u{202e}q");
});

test("with no app the page says where one is added, and leads there", async () => {
  await show([]);
  let asked = 0;
  const listener = () => asked++;
  window.addEventListener(OPEN_SETTINGS, listener);
  expect(document.body.textContent).toContain("No apps to show.");
  button("Manage apps in Accounts")!.click();
  window.removeEventListener(OPEN_SETTINGS, listener);
  expect(asked).toBe(1);
});
