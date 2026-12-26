// Tests for the Server screen: its figures, a missing one, the apps' health,
// old figures and the way out when there is no server.
import { flushSync } from "svelte";
import { afterEach, expect, test, vi } from "vitest";
import { HubBackend, OFF, statusOf } from "../fixtures/backend";
import { apps as appsOf, serverFacts, serverReading } from "../fixtures/figures";
import { MAX_AGE_MS } from "../reading.svelte";
import { OPEN_SETTINGS } from "../protocol";
import { $, all, cleanUp, settle, show, textIn, use } from "../fixtures/screen";
import ServerView from "./ServerView.svelte";

afterEach(async () => {
  vi.useRealTimers();
  await cleanUp();
});

async function open(backend = new HubBackend(statusOf())) {
  show(ServerView);
  await settle();
  return backend;
}

async function flush() {
  for (let turn = 0; turn < 8; turn++) await Promise.resolve();
  await vi.advanceTimersByTimeAsync(0);
  for (let turn = 0; turn < 8; turn++) await Promise.resolve();
  flushSync();
}

const page = () => textIn(document.body);
const appRows = () => all("ul li");

test("it shows up time, CPU, memory, disk and GPU, with numbers", async () => {
  await open();
  expect(page()).toContain("3 days, 4 hours");
  expect(page()).toContain("18%");
  expect(page()).toContain("3.2 GB of 16.0 GB used");
  expect(page()).toContain("400.0 GB of 1.0 TB used");
  expect(page()).toContain("Slate G8");
  expect(page()).toContain("Usage: 27%");
  expect(page()).toContain("Memory: 1.0 GB of 8.0 GB used");
});

test.each([
  ["healthy", "Notes", "Healthy"],
  ["restarting", "Mail", "Restarting"],
  ["stopped", "Git", "Stopped"],
  ["unknown", "Photos", "Unknown"],
] as const)("an app that is %s says its state with an icon", async (state, name, words) => {
  const backend = new HubBackend(statusOf());
  backend.server = serverReading(serverFacts(), appsOf([state]));
  await open(backend);
  const row = appRows()[0] as HTMLElement;
  expect(textIn(row)).toContain(name);
  expect(textIn(row)).toContain(words);
  expect(row.querySelector("svg")).not.toBeNull();
});

test("a figure that is missing says so, never 0", async () => {
  const backend = new HubBackend(statusOf());
  backend.server = serverReading(
    serverFacts({ uptime_seconds: null, cpu_percent: null, memory: null, disk: null, gpu: null }),
    appsOf([]),
  );
  await open(backend);
  expect(page()).toContain("Not reported");
  expect(page()).not.toContain("0%");
  expect(page()).not.toContain("0 bytes");
  expect(page()).toContain("No apps are listed.");
});

test("a GPU's missing figures each say so", async () => {
  const backend = new HubBackend(statusOf());
  backend.server = serverReading(serverFacts({ gpu: { name: "Slate G8", used_percent: null, memory: null } }), appsOf([]));
  await open(backend);
  expect(page()).toContain("Usage: Not reported");
  expect(page()).toContain("Memory: Not reported");
});

test("a name or GPU with invisible characters is shown through visible", async () => {
  const backend = new HubBackend(statusOf());
  backend.server = serverReading(
    serverFacts({ gpu: { name: "Sla\u202ete", used_percent: null, memory: null } }),
    appsOf(["healthy"]),
  );
  await open(backend);
  expect(page()).toContain("\\u{202e}");
});

test("Can't reach the server says why and Reload reads again", async () => {
  const backend = new HubBackend(statusOf());
  const reads = backend.replies.hub_server!;
  backend.replies.hub_server = () => Promise.reject("The server can't read its facts right now.");
  await open(backend);
  expect(page()).toContain("Can't reach the server");
  expect(textIn($("[role=alert]"))).toContain("The server can't read its facts right now.");
  backend.replies.hub_server = reads;
  await use("Reload");
  expect(page()).toContain("3 days, 4 hours");
  expect(page()).not.toContain("Can't reach the server");
});

test("no server connected offers the connect settings", async () => {
  new HubBackend(OFF);
  let opened = 0;
  const listener = () => opened++;
  window.addEventListener(OPEN_SETTINGS, listener);
  show(ServerView);
  await settle();
  expect(page()).toContain("No server connected");
  await use("Open Settings");
  expect(opened).toBe(1);
  window.removeEventListener(OPEN_SETTINGS, listener);
});

test("figures older than two minutes are cleared and the page says why", async () => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "setInterval", "clearInterval"] });
  const backend = new HubBackend(statusOf());
  backend.server = serverReading(serverFacts(), appsOf([]), MAX_AGE_MS - 1000);
  show(ServerView);
  await flush();
  expect(page()).toContain("3 days, 4 hours");
  await vi.advanceTimersByTimeAsync(1000);
  flushSync();
  expect(page()).toContain("These figures are out of date");
  expect(page()).not.toContain("3 days, 4 hours");
});
