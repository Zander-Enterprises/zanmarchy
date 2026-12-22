import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { mount, unmount } from "svelte";
import { afterEach, expect, test, vi } from "vitest";
import App from "./App.svelte";

let app: ReturnType<typeof mount>;

afterEach(async () => {
  await unmount(app);
  clearMocks();
});

test("shows the version the backend reports", async () => {
  mockIPC((command) => (command === "app_version" ? "9.8.7" : undefined));
  app = mount(App, { target: document.body });
  await vi.waitFor(() => expect(document.body.textContent).toContain("Rook version 9.8.7"));
});

test("shows the shell, with the version in the status line", async () => {
  mockIPC((command) => (command === "app_version" ? "9.8.7" : undefined));
  app = mount(App, { target: document.body });
  expect(document.querySelector("aside[aria-label=Workspace]")).not.toBeNull();
  await vi.waitFor(() =>
    expect(document.querySelector("footer[aria-label=Status]")?.textContent).toContain("9.8.7"),
  );
});

test("says that chat is not connected yet", () => {
  mockIPC(() => "9.8.7");
  app = mount(App, { target: document.body });
  expect(document.querySelector("main > section")?.textContent).toContain("Chat isn't connected yet.");
  expect(document.querySelector("section[aria-label=Composer]")?.textContent).toContain(
    "Nothing you type here is sent or saved.",
  );
});

test("says so when the backend does not answer", async () => {
  mockIPC(() => Promise.reject("no backend"));
  app = mount(App, { target: document.body });
  await vi.waitFor(() =>
    expect(document.querySelector("[role=alert]")?.textContent).toContain("no backend"),
  );
  // The design's mark for an error, which a screen reader skips.
  expect(document.querySelector("[role=alert] [aria-hidden=true]")?.textContent).toBe("! ");
});
