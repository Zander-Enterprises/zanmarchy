// Tests for the team's job on the Team page: beginning one, watching it, and ending it.
import { emit } from "@tauri-apps/api/event";
import { mockIPC } from "@tauri-apps/api/mocks";
import { flushSync } from "svelte";
import { afterEach, expect, test } from "vitest";
import { alerts, all, button, buttons, cleanUp, labelled, leave, settle, show, textIn, use } from "../hub/fixtures/screen";
import { drafts } from "./drafts.svelte";
import JobPart from "./Job.svelte";
import { type Job, JOB_EVENT, type Models } from "./job";

afterEach(async () => {
  await cleanUp();
  delete drafts.job;
});

const RUNNING: Job = {
  project: "shop",
  asked: "Sort the list",
  phase: "working",
  is_paused: false,
  is_stopped: false,
  branch: null,
  tasks: [
    { name: "sort", change: "Sort by name", files: ["list.ts"], state: "coding", source: "big" },
    { name: "test", change: "Test it", files: ["list.test.ts"], state: "waiting" },
  ],
  lost: [],
  left: null,
};

async function open(job: Job | null = null, models: Models | null = null) {
  const backend = { job, models, installed: ["big", "little"], refuses: "", asked: [] as unknown[] };
  mockIPC(
    (command, payload) => {
      if (command === "job_look") return { job: backend.job, models: backend.models };
      if (command === "project_list") return { path: "/p", real: "/p", names: ["shop"], left_out: 0 };
      if (command === "model_list") return backend.installed.map((name) => ({ name, engine: "ollama", place: "this_pc" }));
      if (backend.refuses) return Promise.reject({ message: backend.refuses });
      backend.asked.push([command, payload]);
      if (command === "job_start") backend.job = RUNNING;
    },
    { shouldMockEvents: true },
  );
  show(JobPart);
  await settle();
  return backend;
}

/** The list with this label, which stands beside it or, for the projects, around it. */
const choice = (label: string) => {
  const around = all("label").find((one) => textIn(one.querySelector("span")) === label);
  return (labelled(label) ?? around?.querySelector("select")) as unknown as HTMLSelectElement;
};

function pick(select: HTMLSelectElement, value: string) {
  select.value = value;
  select.dispatchEvent(new Event("change", { bubbles: true }));
  flushSync();
}

function write(text: string) {
  const field = labelled("What should be done?") as HTMLInputElement;
  field.value = text;
  field.dispatchEvent(new Event("input", { bubbles: true }));
  flushSync();
}

const status = () => textIn(all("[role=status]")[0]);
const isUnavailable = (label: string) => button(label).getAttribute("aria-disabled") === "true";

test("a job begins with the project, the words and the models that were chosen", async () => {
  const backend = await open();
  expect(isUnavailable("Start")).toBe(true);
  pick(choice("Project"), "shop");
  write("Sort the list");
  pick(choice("Reviewer"), "little");
  pick(choice("little"), "small");
  await use("Start");
  const models = {
    manager: "big",
    reviewer: "little",
    coders: [
      { model: "big", suits: "large" },
      { model: "little", suits: "small" },
    ],
  };
  expect(backend.asked).toEqual([["job_start", { project: "shop", asked: "Sort the list", models }]]);
  // The form gives way to the job that runs, and the draft is used up.
  expect(buttons()).toEqual(["Pause", "Stop"]);
  expect(drafts.job).toBeUndefined();
});

test("nothing begins without a coder, a project or words", async () => {
  const backend = await open();
  write("Sort the list");
  expect(isUnavailable("Start")).toBe(true);
  pick(choice("Project"), "shop");
  expect(isUnavailable("Start")).toBe(false);
  pick(choice("big"), "none");
  expect(isUnavailable("Start")).toBe(true);
  pick(choice("big"), "large");
  write("  ");
  await use("Start");
  expect(backend.asked).toEqual([]);
});

test("the models of the last job are chosen again, if they are still there", async () => {
  await open(null, {
    manager: "gone",
    reviewer: "little",
    coders: [
      { model: "gone", suits: "large" },
      { model: "little", suits: "small" },
    ],
  });
  const chosen = ["Manager", "Reviewer", "big", "little"].map((label) => choice(label).value);
  expect(chosen).toEqual(["big", "little", "none", "small"]);
});

test("a start that is refused says why and keeps the words, also when the page is left", async () => {
  const backend = await open();
  pick(choice("Project"), "shop");
  write("Sort the list");
  backend.refuses = "this repository has no commits yet";
  await use("Start");
  expect(alerts()).toEqual(["! this repository has no commits yet"]);
  await leave();
  await open();
  expect(labelled("What should be done?")?.value).toBe("Sort the list");
});

test("a running job shows each task and follows the backend", async () => {
  await open(RUNNING);
  expect(status()).toBe("0 of 2 tasks done.");
  expect(all("li").map((task) => textIn(task.querySelector("span")))).toEqual(["big works on it", "Waiting"]);
  const ended: Job = {
    ...RUNNING,
    phase: "ended",
    branch: "rook/job-1",
    left: "/cache/job-1",
    lost: [{ source: "little", why: "it is offline" }],
    tasks: [
      { name: "sort", change: "Sort by name", files: ["list.ts"], state: "done", source: "big" },
      { name: "test", change: "Test it", files: ["list.test.ts"], state: "stuck", why: "it tests\u202e nothing" },
    ],
  };
  await emit(JOB_EVENT, ended);
  await settle();
  expect(status()).toBe("Ended. 1 of 2 tasks done.");
  expect(all("li").map((task) => textIn(task.querySelector("span")))).toEqual(["Done by big", "Needs you"]);
  const page = textIn(document.body);
  expect(page).toContain("it tests\\u{202e} nothing");
  expect(page).toContain("on the branch rook/job-1.");
  expect(page).toContain("Unfinished work is in /cache/job-1.");
  expect(page).toContain("little could not go on: it is offline");
  // The next one can begin.
  expect(buttons()).toEqual(["Start"]);
});

test("a job is paused, goes on and is stopped once", async () => {
  const backend = await open(RUNNING);
  await use("Pause");
  await emit(JOB_EVENT, { ...RUNNING, is_paused: true });
  await settle();
  expect(status()).toContain("Paused.");
  await use("Go on");
  await use("Stop");
  await emit(JOB_EVENT, { ...RUNNING, is_stopped: true });
  await settle();
  expect(status()).toBe("Stopping…");
  await use("Stop");
  expect(backend.asked).toEqual([
    ["job_pause", { paused: true }],
    ["job_pause", { paused: false }],
    ["job_stop", {}],
  ]);
});

test("a job that failed says why", async () => {
  await open({ ...RUNNING, tasks: [], phase: "failed", why: "the manager made no usable plan" });
  expect(status()).toBe("The job failed: the manager made no usable plan");
});
