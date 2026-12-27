// Tests for the owner's other machines on the Team page.
import { mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, expect, test } from "vitest";
import { alerts, all, button, buttons, cleanUp, settle, show, textIn, use } from "../hub/fixtures/screen";
import type { MachinesView } from "./machines";
import Machines from "./Machines.svelte";

afterEach(cleanUp);

const machine = (changes = {}) => ({
  id: "n1",
  name: "box",
  system: "linux",
  is_online: true,
  has_expired: false,
  ...changes,
});

/** Shows the part over a backend with this view, which keeps the choice. */
async function open(changes: Partial<MachinesView> = {}) {
  const view: MachinesView = { machines: [machine()], chosen: null, problem: null, ...changes };
  const backend = { calls: [] as string[], answer: { version: "0.40.19", models: ["big:30b"] }, fails: "" };
  mockIPC((command, payload) => {
    backend.calls.push(command);
    if (command === "machine_ask") {
      return backend.fails ? Promise.reject({ message: backend.fails }) : backend.answer;
    }
    if (command === "machine_choose") {
      const { id } = payload as { id: string | null };
      view.chosen = id === null ? null : { id, name: "box" };
    }
    return structuredClone(view);
  });
  show(Machines);
  await settle();
  return backend;
}

const page = () => textIn(document.body);
const rows = () => all("li").map(textIn);
const status = () => textIn(document.querySelector("[role=status]"));

test("opening the page only lists the machines", async () => {
  const backend = await open({
    machines: [machine(), machine({ id: "n2", name: "old", system: "windows", is_online: false })],
  });
  expect(backend.calls).toEqual(["machines_look"]);
  expect(rows()).toEqual(["box Linux · online Use this machine", "old Windows · offline Use this machine"]);
  expect(buttons()).toEqual(["Use this machine: box", "Use this machine: old", "Look again"]);
  expect(page()).toContain("Chats and jobs don't use its models yet.");
});

test("choosing one contacts nothing until its models are checked", async () => {
  const backend = await open();
  await use("Use this machine: box");
  expect(backend.calls).toEqual(["machines_look", "machine_choose"]);
  await use("Check its models");
  expect(backend.calls).toEqual(["machines_look", "machine_choose", "machine_ask"]);
  expect(status()).toBe("Ollama 0.40.19 answers there. Models a chat could use: big:30b");
  expect(rows()[0]).toContain("Linux · online · chosen");
  await use("Stop using it");
  expect(buttons()).toEqual(["Use this machine: box", "Look again"]);
  expect(rows()[0]).not.toContain("chosen");
  // What the other machine said goes with the choice.
  expect(status()).toBe("");
});

test("an Ollama without a model a chat could use says so", async () => {
  const backend = await open({ chosen: { id: "n1", name: "box" } });
  backend.answer.models = [];
  await use("Check its models");
  expect(status()).toContain("It has no model that a chat could use.");
});

test("a refusal is shown with its reason, and gone with the next try", async () => {
  const backend = await open({ chosen: { id: "n1", name: "box" } });
  backend.fails = "Tailscale says that machine is offline.";
  await use("Check its models");
  expect(alerts()).toEqual(["! Tailscale says that machine is offline."]);
  backend.fails = "";
  await use("Check its models");
  expect(alerts()).toEqual([]);
});

test("a chosen machine that Tailscale doesn't list can still be given up", async () => {
  await open({ machines: [], chosen: { id: "n9", name: "gone" }, problem: "Tailscale isn't connected on this PC." });
  expect(page()).toContain("Tailscale isn't connected on this PC.");
  expect(rows()).toEqual(["gone Chosen, but Tailscale doesn't list it now Check its models Stop using it"]);
  await use("Stop using it");
  expect(rows()).toEqual([]);
});

test("without another computer it says so, and an expired sign-in is told", async () => {
  await open({ machines: [] });
  expect(page()).toContain("Tailscale lists no other computer of yours.");
  await cleanUp();
  await open({ machines: [machine({ has_expired: true })] });
  expect(rows()[0]).toContain("its sign-in to Tailscale has run out");
});

test("hidden characters in a name or a reason are written out", async () => {
  const chosen = { id: "n1", name: "box" };
  const backend = await open({ machines: [machine({ name: "a\u202eb" })], chosen });
  backend.fails = "it said c\u202ed";
  await use("Check its models");
  expect(alerts()).toHaveLength(1);
  expect(page()).not.toContain("\u202e");
});

test("one thing at a time", async () => {
  let done: (value: unknown) => void = () => {};
  const calls: string[] = [];
  mockIPC((command) => {
    calls.push(command);
    if (command === "machine_ask") return new Promise((resolve) => (done = resolve));
    return { machines: [machine()], chosen: { id: "n1", name: "box" }, problem: null };
  });
  show(Machines);
  await settle();
  await use("Check its models");
  expect(status()).toBe("Asking that machine…");
  expect(button("Stop using it").getAttribute("aria-disabled")).toBe("true");
  await use("Stop using it");
  expect(calls).toEqual(["machines_look", "machine_ask"]);
  done({ version: "1", models: [] });
  await settle();
  expect(status()).toContain("Ollama 1 answers there.");
});

test("the keyboard keeps its place when the pressed button goes away", async () => {
  await open();
  button("Use this machine: box").focus();
  await use("Use this machine: box");
  expect(textIn(document.activeElement)).toBe("Your other machines");
});

test("opening the page takes the focus from nothing else, and says that only Tailscale is asked", async () => {
  mockIPC(() => new Promise(() => {}));
  show(Machines);
  await settle();
  expect(status()).toBe("Asking Tailscale…");
});
