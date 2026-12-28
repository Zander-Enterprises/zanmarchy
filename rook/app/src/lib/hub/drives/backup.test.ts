// Tests for Back up now: the question, that only its yes sends, and what the
// page says of each answer.
import { flushSync } from "svelte";
import { afterEach, expect, test } from "vitest";
import { later } from "../../chat/fixtures/backend";
import { HubBackend, statusOf } from "../fixtures/backend";
import { backupDrive, CHECKED_AT, drivesReading, drivesWith } from "../fixtures/figures";
import { $, all, button, cleanUp, leave, press, settle, show, textIn, use } from "../fixtures/screen";
import type { BackedUp, BackupDrive, BackupQuestion, Blocked, Run } from "../protocol";
import { BLOCKED, outcomeWords, utcWords, type Outcome } from "./backup";
import DrivesView from "./DrivesView.svelte";

afterEach(cleanUp);

const QUESTION: BackupQuestion = {
  kind: "question",
  token: "made-up-token",
  name: "Backup A",
  last_good_at: "2026-05-30T02:30:00Z",
};
const REQUESTED = "2026-05-30T16:00:00Z";
const STARTED: BackedUp = { kind: "started", requested_at: REQUESTED };

async function open(reply: unknown = STARTED, drive: BackupDrive = backupDrive()) {
  const backend = new HubBackend(statusOf());
  backend.drives = drivesReading(drivesWith([drive]));
  backend.replies.hub_ask_backup = () => QUESTION;
  backend.replies.hub_back_up = () => reply;
  show(DrivesView);
  await settle();
  return backend;
}

const asks = () => button("Back up now", $("article:nth-child(2)")!);
const dialog = () => $("dialog");
const line = () => $("article:nth-child(2) [role=status]")!;
const told = () => textIn(line());

async function askFor() {
  asks().click();
  await settle();
}

async function sayYes() {
  button("Back up now", dialog()!).click();
  await settle();
}

test("the question names the drive and what happens, with Cancel focused", async () => {
  const backend = await open();
  await askFor();
  expect(backend.args("hub_ask_backup")).toEqual([{ drive: "backup-a" }]);
  expect(textIn(dialog()?.querySelector("h2"))).toBe("Back up to Backup A now?");
  expect(textIn(dialog())).toContain("Your server starts copying to Backup A now.");
  expect(textIn(dialog())).toContain("Last good copy: 2026-05-30 02:30 UTC.");
  expect(document.activeElement).toBe(button("Cancel", dialog()!));
  expect(backend.count("hub_back_up")).toBe(0);
});

test.each(["Enter", "Escape"])("%s on a new question is no", async (key) => {
  const backend = await open();
  await askFor();
  press(key);
  await settle();
  expect(dialog()).toBeNull();
  expect(backend.count("hub_back_up")).toBe(0);
  expect(document.activeElement).toBe(asks());
});

test("Enter never gives the yes, and a click gives it once", async () => {
  const backend = await open();
  await askFor();
  const yes = button("Back up now", dialog()!);
  yes.focus();
  press("Enter");
  await settle();
  expect(backend.count("hub_back_up")).toBe(0);
  yes.click();
  yes.click();
  await settle();
  expect(backend.args("hub_back_up")).toEqual([{ drive: "backup-a", confirmation: "made-up-token" }]);
});

test("the rest of a double click asks nothing", async () => {
  const backend = await open();
  asks().dispatchEvent(new MouseEvent("click", { bubbles: true, detail: 2 }));
  await settle();
  expect(backend.count("hub_ask_backup")).toBe(0);
});

test("a question left with the page is a no", async () => {
  const backend = await open();
  await askFor();
  await leave();
  expect(backend.count("hub_back_up")).toBe(0);
});

test("nothing else is asked while it asks or sends", async () => {
  const backend = await open();
  const question = later<unknown>();
  backend.replies.hub_ask_backup = () => question.promise;
  await askFor();
  expect(told()).toBe("Asking the server…");
  expect(asks().getAttribute("aria-disabled")).toBe("true");
  await askFor();
  expect(backend.count("hub_ask_backup")).toBe(1);

  const sent = later<unknown>();
  backend.replies.hub_back_up = () => sent.promise;
  question.resolve(QUESTION);
  await settle();
  await sayYes();
  expect(told()).toBe("Sending your yes to the server…");
  await askFor();
  expect(backend.count("hub_ask_backup")).toBe(1);
  sent.resolve(STARTED);
  await settle();
});

test.each(Object.entries(BLOCKED))("a drive blocked by %s has the button off, and says why", async (why, words) => {
  const backend = await open(STARTED, backupDrive({ backup_blocked: why as Blocked }));
  expect(asks().disabled).toBe(true);
  expect(textIn($("article:nth-child(2)"))).toContain(`Back up now is off. ${words}`);
  await askFor();
  expect(backend.count("hub_ask_backup")).toBe(0);
});

test.each([
  [{ kind: "blocked", blocked: "too_soon" }, "nothing started. A backup was asked for less than 5 minutes ago."],
  [{ kind: "unknown" }, "Rook doesn't know whether the server took your request. It was not sent again."],
] as [BackedUp, string][])("the answer %o is said, and the drives are read again", async (reply, words) => {
  const backend = await open(reply);
  await askFor();
  await sayYes();
  expect(told()).toContain(`Backup A: ${words}`);
  expect(backend.count("hub_back_up")).toBe(1);
  expect(backend.count("hub_drives")).toBe(2);
});

test("after a yes the card stays, says it at its button, and the button keeps the focus", async () => {
  // Taken after the reading on the page.
  const backend = await open({ kind: "started", requested_at: "2026-05-30T16:30:30Z" });
  const reading = later<unknown>();
  asks().focus();
  await askFor();
  const card = line();
  backend.replies.hub_drives = () => reading.promise;
  await sayYes();
  // Still the same card while the drives are read again, so that its line is announced.
  expect(line()).toBe(card);
  expect(card.previousElementSibling?.contains(asks())).toBe(true);
  expect(told()).toContain("Backup A: started");
  expect(told().match(/:/g)).toHaveLength(1);
  expect(textIn($("[role=status].told:not(article *)"))).toBe("");
  expect(document.activeElement).toBe(asks());
});

test("a button the next reading turns off hands the focus to what the card says", async () => {
  const backend = await open();
  asks().focus();
  await askFor();
  backend.drives = drivesReading(drivesWith([backupDrive({ backup_blocked: "copy_running" })]));
  await sayYes();
  expect(asks().disabled).toBe(true);
  expect(document.activeElement).toBe(line());
});

/** Two drives, with the focus on the first one's button and nothing said of it. */
async function focusedOnFirstOfTwo() {
  const backend = await open();
  const other = backupDrive({ id: "backup-b", name: "Backup B" });
  const read = async (...drives: BackupDrive[]) => {
    backend.drives = drivesReading(drivesWith(drives));
    document.dispatchEvent(new Event("visibilitychange"));
    await settle();
  };
  await read(backupDrive(), other);
  asks().focus();
  return { read, other };
}

test("a button turned off with nothing said hands the focus to its drive's heading", async () => {
  const { read, other } = await focusedOnFirstOfTwo();
  await read(backupDrive({ backup_blocked: "copy_running" }), other);
  expect(asks().disabled).toBe(true);
  expect(document.activeElement).toBe($("article:nth-child(2) h2"));
});

test("a drive that is gone never hands the focus to another drive's button", async () => {
  const { read, other } = await focusedOnFirstOfTwo();
  await read(other);
  expect(all("article button")).toHaveLength(1);
  expect(document.activeElement).toBe($("[role=status].told"));
});

test("with the cards gone the line under the heading says it and takes the focus", async () => {
  const backend = await open();
  asks().focus();
  await askFor();
  backend.replies.hub_drives = () => Promise.reject("The server didn't answer in time.");
  await sayYes();
  const away = $("[role=status].told")!;
  expect(textIn(away)).toContain("Backup A: started");
  expect(document.activeElement).toBe(away);
});

test("a refused yes says why nothing started", async () => {
  const backend = await open();
  backend.replies.hub_back_up = () => Promise.reject("The server refused the API token.");
  await askFor();
  await sayYes();
  expect(told()).toBe("Backup A: nothing started. The server refused the API token.");
});

test.each([
  ["too_late", "your yes came too late"],
  ["not_counted", "the server no longer counted your yes"],
])("a %s yes gets a new question, and is not sent again", async (kind, why) => {
  const backend = await open({ kind });
  await askFor();
  await sayYes();
  expect(backend.count("hub_ask_backup")).toBe(2);
  expect(backend.count("hub_back_up")).toBe(1);
  expect(textIn(dialog())).toContain(`Nothing started: ${why}. This is a new question.`);
  expect(document.activeElement).toBe(button("Cancel", dialog()!));
  await use("Cancel", dialog()!);
  expect(told()).toBe(`Backup A: nothing started, because ${why}.`);
  expect(backend.count("hub_back_up")).toBe(1);
});

test("nothing is asked anew once the page is left", async () => {
  const backend = await open();
  const sent = later<unknown>();
  backend.replies.hub_back_up = () => sent.promise;
  await askFor();
  await sayYes();
  await leave();
  sent.resolve({ kind: "not_counted" });
  await settle();
  expect(backend.count("hub_ask_backup")).toBe(1);
});

test("a held Enter does nothing on the button", async () => {
  const backend = await open();
  asks().focus();
  press("Enter", { repeat: true });
  await settle();
  expect(backend.count("hub_ask_backup")).toBe(0);
});

test.each([
  [() => ({ kind: "blocked", blocked: "no_space" }), "Backup A: nothing started. The drive is full."],
  [() => Promise.reject("The server didn't answer in time."), "Backup A: nothing started. The server didn't answer in time."],
])("no question follows a refusal to ask", async (reply, words) => {
  const backend = await open();
  backend.replies.hub_ask_backup = reply;
  await askFor();
  expect(dialog()).toBeNull();
  expect(told()).toBe(words);
  expect(backend.count("hub_back_up")).toBe(0);
});

test("a started copy is followed to its end by the readings", async () => {
  // Taken after the reading on the page.
  const backend = await open({ kind: "started", requested_at: "2026-05-30T16:30:30Z" });
  await askFor();
  await sayYes();
  expect(told()).toContain("Backup A: started");

  const copying = backupDrive({
    state: "copying",
    copy: { started_at: null, progress_percent: 4 },
    backup_blocked: "copy_running",
  });
  backend.drives = drivesReading({ ...drivesWith([copying]), checked_at: "2026-05-30T16:31:00Z" });
  document.dispatchEvent(new Event("visibilitychange"));
  await settle();
  flushSync();
  expect(told()).toBe("Backup A: the copy is running.");
});

test("a drive's name is shown through visible", async () => {
  const backend = await open();
  backend.replies.hub_ask_backup = () => ({ ...QUESTION, name: "Back\u202eup" });
  await askFor();
  expect(all("h2", dialog()!).map(textIn).join()).toContain("\\u{202e}");
});

const run = (more: Partial<Run> = {}): Run => ({
  result: "completed",
  reason: null,
  started_at: null,
  finished_at: "2026-05-30T16:10:00Z",
  ...more,
});
const words = (drive: BackupDrive | null, checked_at = CHECKED_AT) => {
  const drives = drive === null ? null : { ...drivesWith([drive]), checked_at };
  return outcomeWords(STARTED as Outcome, "Backup A", "backup-a", drives);
};
const WAITING = "Backup A: started, and the server took the request. The copy hasn't shown up yet.";
const NONE = "Backup A: Rook doesn't know whether the copy ran, as the server shows none.";

test("what is known of a copy the server took", () => {
  expect(words(null)).toContain("Rook can't read how it went right now.");
  // Readings from before the request, or of another drive, say nothing.
  const done = backupDrive({ last_run: run() });
  expect(words(done, REQUESTED)).toBe(WAITING);
  expect(words({ ...done, id: "backup-b" })).toBe(WAITING);

  expect(words({ ...done, copy: { started_at: null, progress_percent: null } })).toBe("Backup A: the copy is running.");
  expect(words(done)).toBe("Backup A: done. The copy completed.");
  expect(words(backupDrive({ last_run: run({ result: "completed_with_warnings", reason: "some_files_unreadable" }) }))).toBe(
    "Backup A: done, with warnings. Some files couldn't be read.",
  );
  expect(words(backupDrive({ last_run: run({ result: "failed", reason: "no_space" }) }))).toBe(
    "Backup A: the copy failed. The drive filled up.",
  );
  expect(words(backupDrive({ last_run: run({ result: "unknown" }) }))).toBe("Backup A: Rook doesn't know how the copy ended.");
  // A run that ended at the very second of the request is the one asked for.
  expect(words(backupDrive({ last_run: run({ finished_at: REQUESTED }) }))).toContain("done");

  // No new run: still waiting while the server says busy, else not known.
  for (const last_run of [null, run({ finished_at: null }), run({ finished_at: "2026-05-30T15:59:59Z" })]) {
    expect(words(backupDrive({ last_run, backup_blocked: "copy_running" }))).toBe(WAITING);
    expect(words(backupDrive({ last_run }))).toBe(NONE);
  }
});

test("an unknown outcome speaks of the card only while there is one", () => {
  const unknown = (drives: Parameters<typeof outcomeWords>[3]) =>
    outcomeWords({ kind: "unknown" }, "Backup A", "backup-a", drives);
  expect(unknown(drivesWith([backupDrive()]))).toContain("This card shows");
  expect(unknown(null)).not.toContain("card");
  expect(unknown(drivesWith([backupDrive({ id: "backup-b" })]))).not.toContain("card");
});

test("a time is said as the server gave it", () => {
  expect(utcWords(null)).toBe("none recorded");
  expect(utcWords("2026-05-30T02:30:00Z")).toBe("2026-05-30 02:30 UTC");
});
