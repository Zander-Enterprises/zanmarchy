// Tests for the Drives screen: every state's words, the summary in every
// mixture that matters, old figures, a late answer, and the quiet refresh.
import { flushSync } from "svelte";
import { afterEach, expect, test, vi } from "vitest";
import { later } from "../../chat/fixtures/backend";
import Shell from "../../shell/Shell.svelte";
import { HubBackend, OFF, statusOf } from "../fixtures/backend";
import { backupDrive, driveIn, drivesReading, drivesWith, hardware, mainDrive } from "../fixtures/figures";
import { MAX_AGE_MS, REFRESH_MS } from "../reading.svelte";
import { OPEN_SETTINGS } from "../protocol";
import { $, all, buttons, cleanUp, leave, settle, show, textIn, use } from "../fixtures/screen";
import DrivesView from "./DrivesView.svelte";
import { summaryOf } from "./words";

let originalVisibility: PropertyDescriptor | undefined;
let changedVisibility = false;

afterEach(async () => {
  vi.useRealTimers();
  if (changedVisibility) {
    if (originalVisibility) Object.defineProperty(document, "visibilityState", originalVisibility);
    else Reflect.deleteProperty(document, "visibilityState");
    changedVisibility = false;
  }
  await cleanUp();
});

async function open(backend = new HubBackend(statusOf())) {
  show(DrivesView);
  await settle();
  return backend;
}

/** For the tests that drive the clock themselves. */
async function flush() {
  for (let turn = 0; turn < 8; turn++) await Promise.resolve();
  await vi.advanceTimersByTimeAsync(0);
  for (let turn = 0; turn < 8; turn++) await Promise.resolve();
  flushSync();
}

function setVisible(isVisible: boolean) {
  if (!changedVisibility) {
    originalVisibility = Object.getOwnPropertyDescriptor(document, "visibilityState");
    changedVisibility = true;
  }
  Object.defineProperty(document, "visibilityState", { configurable: true, value: isVisible ? "visible" : "hidden" });
  document.dispatchEvent(new Event("visibilitychange"));
}

const cards = () => all("article.drive") as HTMLElement[];
const card = (at = 0) => cards()[at] as HTMLElement;
const backup = () => card(1);
const statusOfBackup = () => textIn(backup().querySelector(".status"));
const noteOfBackup = () => textIn(backup().querySelector(".note"));
const summaryText = () => textIn($(".summary"));
const page = () => textIn(document.body);

test.each([
  ["healthy", "Healthy", ""],
  ["copying", "Copying — 42%", ""],
  ["failed", "Last copy failed", "The drive filled up."],
  ["overdue", "No copy in 36 hours", "more than 36 hours old"],
  ["not_connected", "Not connected", "can't see this drive"],
  ["not_set_up", "Not set up", "sudo drive-backup setup"],
  ["failing", "Failing", "failing"],
  ["unknown", "Unknown", "can't tell how this drive is"],
  ["read_errors", "Read errors found", "found errors"],
  ["incomplete", "Last copy incomplete", "couldn't be read"],
] as const)("a %s drive shows its words with an icon", async (state, words, detail) => {
  const backend = new HubBackend(statusOf());
  backend.drives = drivesReading(drivesWith([driveIn(state)]));
  await open(backend);
  expect(statusOfBackup()).toContain(words);
  if (detail !== "") expect(noteOfBackup()).toContain(detail);
  expect(backup().querySelector(".status svg")).not.toBeNull();
  if (state === "unknown") {
    expect(statusOfBackup()).not.toContain("Healthy");
    expect(textIn(backup().querySelector("dl"))).not.toContain("Healthy");
  }
});

test("not set up says the command to run on the server", async () => {
  const backend = new HubBackend(statusOf());
  backend.drives = drivesReading(drivesWith([driveIn("not_set_up")]));
  await open(backend);
  expect(noteOfBackup()).toContain("sudo drive-backup setup");
  expect(noteOfBackup()).toContain("in a terminal on the server");
});

test("a copy without progress says Copying alone, with no number", async () => {
  const backend = new HubBackend(statusOf());
  backend.drives = drivesReading(
    drivesWith([backupDrive({ state: "copying", copy: { started_at: null, progress_percent: null }, backup_blocked: "copy_running" })]),
  );
  await open(backend);
  expect(statusOfBackup()).toBe("Copying");
  expect(statusOfBackup()).not.toContain("%");
});

test.each([
  ["some_files_unreadable", "Some files couldn't be read."],
  ["drive_too_small", "The files could never fit on this drive."],
  ["drive_unavailable", "The drive went away during the copy."],
  ["other", "The backup tool reported another problem."],
] as const)("a failed copy names its reason: %s", async (reason, words) => {
  const backend = new HubBackend(statusOf());
  backend.drives = drivesReading(
    drivesWith([
      backupDrive({
        state: "failed",
        last_run: { result: "failed", reason, started_at: null, finished_at: "2026-05-30T15:00:00Z" },
      }),
    ]),
  );
  await open(backend);
  expect(statusOfBackup()).toBe("Last copy failed");
  expect(noteOfBackup()).toContain(words);
});

test("the main drive's card says how it is, and its numbers", async () => {
  const backend = new HubBackend(statusOf());
  backend.drives = drivesReading(drivesWith([backupDrive()], mainDrive({ hardware: hardware({ health: "failing" }) })));
  await open(backend);
  expect(textIn(card(0).querySelector("h2"))).toBe("System drive");
  expect(textIn(card(0).querySelector(".status"))).toBe("Failing");
  expect(textIn(card(0))).toContain("400.0 GB of 1.0 TB used");
  expect(textIn(card(0))).toContain("35 °C");
});

test("the summary says the worst drive, never better", () => {
  const withBackups = (states: Parameters<typeof driveIn>[0][]) => drivesWith(states.map(driveIn));
  expect(summaryOf(drivesWith([driveIn("healthy")]))).toBe("Your files are safe");
  expect(summaryOf(withBackups(["healthy", "copying"]))).toBe("Backup A: a copy is running now.");
  expect(summaryOf(withBackups(["failed"]))).toBe("Backup A: the last copy failed.");
  expect(summaryOf(withBackups(["overdue"]))).toBe("Backup A: no copy in 36 hours.");
  expect(summaryOf(withBackups(["unknown"]))).not.toBe("Your files are safe");
  expect(summaryOf(withBackups(["unknown"]))).toContain("Rook can't tell how it is.");
  expect(summaryOf(withBackups(["failing", "overdue"]))).toBe("Backup A: drive is failing.");
  expect(summaryOf(withBackups(["not_connected", "failing"]))).toBe("Backup A: drive is failing.");
  // A running copy on one drive never hides what is wrong with another.
  const second = { ...driveIn("failed"), id: "backup-b", name: "Backup B" };
  expect(summaryOf(drivesWith([driveIn("copying"), second]))).toBe("Backup B: the last copy failed.");
  expect(summaryOf(withBackups(["read_errors", "copying"]))).toBe("Backup A: read errors were found.");
  expect(summaryOf(withBackups(["overdue", "incomplete"]))).toBe("Backup A: no copy in 36 hours.");
  expect(summaryOf(drivesWith([], mainDrive({ hardware: hardware({ health: "failing" }) })))).toBe(
    "System drive: drive is failing.",
  );
  expect(summaryOf(drivesWith([], mainDrive({ hardware: hardware({ health: "unknown" }) })))).toBe(
    "System drive: Rook can't tell how it is.",
  );
  expect(summaryOf(drivesWith([]))).toBe("No backup drives are set up.");
  expect(summaryOf(drivesWith([backupDrive({ name: "Second" })], mainDrive()))).toBe("Your files are safe");
});

test("the summary comes before the cards", async () => {
  const backend = await open();
  expect(summaryText()).toBe("Your files are safe");
  const shown = textIn(document.body);
  expect(shown.indexOf("Your files are safe")).toBeLessThan(shown.indexOf("Backup A"));
  expect(backend.count("hub_drives")).toBe(1);
});

test("a missing figure says so, and is never shown as 0", async () => {
  const backend = new HubBackend(statusOf());
  backend.drives = drivesReading(
    drivesWith([
      backupDrive({
        space: null,
        kept_copies: null,
        read_check: null,
        hardware: hardware({ model: null, temperature_c: null, hours_on: null, wear_percent: null }),
      }),
    ]),
  );
  await open(backend);
  const shown = textIn(backup());
  expect(shown).toContain("Not reported");
  expect(shown).not.toContain("0 bytes");
  expect(shown).not.toContain("0%");
  expect(shown).not.toContain("0 hours");
});

test("a name or model with invisible characters is shown through visible", async () => {
  const backend = new HubBackend(statusOf());
  backend.drives = drivesReading(
    drivesWith([backupDrive({ name: "Back\u202eup", hardware: hardware({ model: "Sla\u202ete" }) })]),
  );
  await open(backend);
  expect(textIn(backup())).toContain("\\u{202e}");
});

test("Can't reach the server says why and Reload reads again", async () => {
  const backend = new HubBackend(statusOf());
  const reads = backend.replies.hub_drives!;
  backend.replies.hub_drives = () => Promise.reject("The server didn't answer in time.");
  await open(backend);
  expect(page()).toContain("Can't reach the server");
  expect(textIn($("[role=alert]"))).toContain("The server didn't answer in time.");
  backend.replies.hub_drives = reads;
  await use("Reload");
  expect(summaryText()).toBe("Your files are safe");
  expect(page()).not.toContain("Can't reach the server");
});

test("a saved http:// address is named as the reason, not a server out of reach", async () => {
  const backend = new HubBackend(statusOf());
  const why =
    "The Drives and Server screens need an https:// address for the server, so that the API token is never sent unencrypted.";
  backend.replies.hub_drives = () => Promise.reject(why);
  await open(backend);
  expect(textIn($("[role=alert]"))).toContain("The server's address needs https://");
  expect(textIn($("[role=alert]"))).toContain(why);
  expect(page()).not.toContain("Can't reach the server");
  expect(buttons()).toEqual(["Open Settings"]);
});

test("no server connected offers the connect settings", async () => {
  new HubBackend(OFF);
  let opened = 0;
  const listener = () => opened++;
  window.addEventListener(OPEN_SETTINGS, listener);
  show(DrivesView);
  await settle();
  expect(page()).toContain("No server connected");
  expect(buttons(document.body)).toContain("Open Settings");
  await use("Open Settings");
  expect(opened).toBe(1);
  window.removeEventListener(OPEN_SETTINGS, listener);
});

test("Open Settings brings the Accounts page with Connect a server", async () => {
  new HubBackend(OFF);
  show(Shell);
  flushSync();
  const item = (label: string) => all("nav[aria-label=Sections] button").find((one) => textIn(one) === label);
  item("Systems")?.click();
  await vi.waitFor(() => expect(item("Drives")).toBeDefined());
  item("Drives")?.click();
  await vi.waitFor(() => expect(page()).toContain("No server connected"));
  await use("Open Settings");
  await vi.waitFor(() => expect(textIn($("main h1"))).toBe("Accounts"));
  expect(page()).toContain("Connect a server");
  expect(textIn(document.activeElement)).toBe("Accounts");
});

test("figures older than two minutes are cleared and the page says why", async () => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "setInterval", "clearInterval"] });
  const backend = new HubBackend(statusOf());
  backend.drives = drivesReading(drivesWith([backupDrive()]), MAX_AGE_MS - 1000);
  show(DrivesView);
  await flush();
  expect(page()).toContain("Your files are safe");
  await vi.advanceTimersByTimeAsync(1000);
  flushSync();
  expect(page()).toContain("These figures are out of date");
  expect(page()).toContain("more than 2 minutes old");
  expect(page()).not.toContain("Your files are safe");
});

test("a figure that arrives already too old is cleared at once", async () => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "setInterval", "clearInterval"] });
  const backend = new HubBackend(statusOf());
  backend.drives = drivesReading(drivesWith([backupDrive()]), MAX_AGE_MS);
  show(DrivesView);
  await flush();
  expect(page()).toContain("These figures are out of date");
  expect(page()).not.toContain("Your files are safe");
});

test("figures that aged while the PC slept are cleared", async () => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "setInterval", "clearInterval", "Date"] });
  new HubBackend(statusOf());
  show(DrivesView);
  await flush();
  expect(page()).toContain("Your files are safe");

  // The wall clock moves on; the timers hardly do.
  vi.setSystemTime(Date.now() + 10 * MAX_AGE_MS);
  await vi.advanceTimersByTimeAsync(1000);
  flushSync();
  expect(page()).toContain("These figures are out of date");
  expect(page()).not.toContain("Your files are safe");
});

test("a late answer after a disconnect is thrown away", async () => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "setInterval", "clearInterval"] });
  const backend = new HubBackend(statusOf());
  const held = later<unknown>();
  backend.replies.hub_drives = () => held.promise;
  show(DrivesView);
  await flush();
  expect(page()).not.toContain("Your files are safe");

  backend.status = OFF;
  backend.replies.hub_drives = () => null;
  await vi.advanceTimersByTimeAsync(REFRESH_MS);
  await flush();
  expect(page()).toContain("No server connected");

  held.resolve(drivesReading(drivesWith([backupDrive()])));
  await flush();
  expect(page()).toContain("No server connected");
  expect(page()).not.toContain("Your files are safe");
});

test("the quiet refresh stops while hidden and when the page goes", async () => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "setInterval", "clearInterval"] });
  const backend = new HubBackend(statusOf());
  show(DrivesView);
  await flush();
  expect(backend.count("hub_drives")).toBe(1);

  await vi.advanceTimersByTimeAsync(REFRESH_MS);
  await flush();
  expect(backend.count("hub_drives")).toBe(2);

  setVisible(false);
  await vi.advanceTimersByTimeAsync(REFRESH_MS);
  await flush();
  expect(backend.count("hub_drives")).toBe(2);

  setVisible(true);
  await flush();
  expect(backend.count("hub_drives")).toBe(3);
  await vi.advanceTimersByTimeAsync(REFRESH_MS);
  await flush();
  expect(backend.count("hub_drives")).toBe(4);

  await leave();
  await vi.advanceTimersByTimeAsync(REFRESH_MS);
  await flush();
  expect(backend.count("hub_drives")).toBe(4);
});
