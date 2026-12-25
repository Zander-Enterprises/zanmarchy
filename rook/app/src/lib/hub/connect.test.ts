// Tests for "Connect a server" in Settings: what it shows, what it sends to the
// backend, what it forgets and where the focus goes.
import { clearMocks } from "@tauri-apps/api/mocks";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, expect, test, vi } from "vitest";
import { later } from "../chat/fixtures/backend";
import Settings from "../settings/Settings.svelte";
import { sections } from "../shell/navigation";
import Shell from "../shell/Shell.svelte";
import { HubBackend, OFF, QUESTION, SERVER, statusOf, TOKEN } from "./fixtures/backend";

let shown: ReturnType<typeof mount> | undefined;

async function leave() {
  if (shown) await unmount(shown);
  shown = undefined;
}

afterEach(async () => {
  await leave();
  await settle();
  clearMocks();
  document.body.replaceChildren();
});

const settle = async () => {
  for (let turns = 0; turns < 8; turns++) await new Promise((done) => setTimeout(done));
  flushSync();
};
const $ = <E extends HTMLElement>(selector: string) => document.querySelector<E>(selector);
const all = (selector: string) => [...document.querySelectorAll<HTMLElement>(selector)];
const textIn = (element: Element | null | undefined) => element?.textContent?.replace(/\s+/g, " ").trim() ?? "";
const block = () => $("section[aria-labelledby]") as HTMLElement;
const words = () => textIn(block());
const alerts = () => all("[role=alert]").map(textIn);
const stateLine = () => $("p[tabindex='-1']") as HTMLElement;
const found = (label: string) => all("button").find((one) => textIn(one) === label) as HTMLButtonElement | undefined;
const button = (label: string) => {
  const one = found(label);
  if (!one) throw new Error(`no button "${label}" in ${all("button").map(textIn).join(", ")}`);
  return one;
};
const labelled = (label: string) => {
  const name = all("label").find((one) => textIn(one) === label) as HTMLLabelElement | undefined;
  return (name && document.getElementById(name.htmlFor)) as HTMLInputElement | null;
};
const addressField = () => labelled("Server address") as HTMLInputElement;
const tokenField = () => labelled("API token (optional)") as HTMLInputElement;
/** What a screen reader reads about a field, beside its name. */
const describing = (field: HTMLElement) =>
  (field.getAttribute("aria-describedby")?.split(" ") ?? []).map((id) => textIn(document.getElementById(id)));

function type(field: HTMLInputElement, value: string) {
  field.value = value;
  field.dispatchEvent(new Event("input", { bubbles: true }));
  flushSync();
}

/** A key as a browser handles it, which turns Enter on a button into a click. */
function press(key: string, more: KeyboardEventInit = {}) {
  const focused = document.activeElement;
  const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...more });
  focused?.dispatchEvent(event);
  if (key === "Enter" && !event.defaultPrevented && focused instanceof HTMLButtonElement) focused.click();
  flushSync();
}

async function use(label: string) {
  button(label).focus();
  press("Enter");
  await settle();
}

async function open(backend = new HubBackend()) {
  shown = mount(Settings, { target: document.body, props: {} });
  await settle();
  return backend;
}

const connected = (status = statusOf()) => open(new HubBackend(status));

/** Fills in the form and presses its button. */
async function connect(address: string, token = "", label = "Connect") {
  type(addressField(), address);
  type(tokenField(), token);
  await use(label);
}

/** Whether each of these buttons looks and reads as unavailable. */
const unavailable = (...labels: string[]) =>
  labels.map((label) => button(label).getAttribute("aria-disabled") === "true");

/** A button outside the section, to move the focus to. */
const elsewhereButton = () => document.body.appendChild(document.createElement("button"));

/** A reply that the test gives later. */
function held(backend: HubBackend, command: string) {
  const reply = later<unknown>();
  backend.replies[command] = () => reply.promise;
  return reply;
}

test("Settings is the sidebar's last section and holds Connect a server", async () => {
  new HubBackend();
  expect(sections[sections.length - 1]).toMatchObject({ id: "settings", label: "Settings", icon: "settings" });
  shown = mount(Shell, { target: document.body, props: {} });
  flushSync();
  const item = all("nav[aria-label=Sections] button").find((one) => textIn(one) === "Settings");
  item?.click();
  await vi.waitFor(() => expect(textIn($("main h1"))).toBe("Settings"));
  expect(textIn($("main h2"))).toBe("Connect a server");
});

test("off, it says what connecting does and only asks how the setting stands", async () => {
  const backend = await open();
  expect(textIn(stateLine())).toContain("No server is connected. Connecting saves your server's address");
  expect(textIn(stateLine())).toContain("Rook can't show your server's apps yet.");
  expect(stateLine().hasAttribute("aria-describedby")).toBe(false);
  expect(addressField().type).toBe("text");
  expect(addressField().value).toBe("");
  expect(tokenField().type).toBe("password");
  expect(tokenField().getAttribute("autocomplete")).toBe("off");
  expect(tokenField().value).toBe("");
  expect(all("button").map(textIn)).toEqual(["Connect"]);
  expect(describing(tokenField())).toEqual([]);
  expect(tokenField().hasAttribute("aria-describedby")).toBe(false);
  expect(addressField().hasAttribute("aria-invalid")).toBe(false);
  expect(alerts()).toEqual([]);
  expect(block().getAttribute("aria-labelledby")).toBe($("h2")?.id);
  expect(backend.calls.map((call) => call.command)).toEqual(["hub_status"]);
});

test("connecting sends both fields, then shows the address and never the token", async () => {
  const backend = await open();
  type(addressField(), SERVER);
  type(tokenField(), TOKEN);
  const field = tokenField();
  await use("Connect");
  expect(backend.args("hub_connect")).toEqual([{ address: SERVER, token: TOKEN }]);
  expect(textIn(stateLine())).toBe(`Connected to ${SERVER}. An API token is saved.`);
  expect(document.activeElement).toBe(stateLine());
  expect(all("input")).toEqual([]);
  expect(field.value).toBe("");
  expect(all("button").map(textIn)).toEqual(["Change connection…", "Disconnect…"]);
  await use("Change connection…");
  expect(tokenField().value).toBe("");
});

test("connecting without a token says that none is saved", async () => {
  await open();
  await connect(SERVER);
  expect(textIn(stateLine())).toBe(`Connected to ${SERVER}. No API token is saved.`);
});

test("the token is forgotten after a connect even if the setting stays off", async () => {
  const backend = await open();
  backend.replies.hub_connect = () => null;
  await connect(SERVER, TOKEN);
  expect(tokenField().value).toBe("");
  expect(addressField().value).toBe("");
});

test("Enter in either field connects, once however long it is held", async () => {
  for (const field of [addressField, tokenField]) {
    const backend = await open();
    type(addressField(), SERVER);
    field().focus();
    press("a");
    press("Enter", { repeat: true });
    press("Enter", { isComposing: true });
    press("Enter", { keyCode: 229 });
    await settle();
    expect(backend.count("hub_connect")).toBe(0);
    press("Enter");
    await settle();
    expect(backend.count("hub_connect")).toBe(1);
    expect(document.activeElement).toBe(stateLine());
    await leave();
    clearMocks();
  }
});

test("a connect that is running is not sent again, nor changed or cancelled", async () => {
  const backend = await connected();
  await use("Change connection…");
  const reply = held(backend, "hub_connect");
  type(tokenField(), TOKEN);
  expect(unavailable("Save", "Cancel")).toEqual([false, false]);
  await use("Save");
  expect(unavailable("Save", "Cancel")).toEqual([true, true]);
  expect(document.activeElement).toBe(button("Save"));
  expect(textIn($("[role=status]"))).toBe("Connecting…");
  expect(addressField().readOnly).toBe(true);
  expect(tokenField().readOnly).toBe(true);
  await use("Save");
  addressField().focus();
  press("Enter");
  await use("Cancel");
  expect(backend.count("hub_connect")).toBe(1);
  expect(tokenField().value).toBe(TOKEN);

  reply.resolve(null);
  await settle();
  expect($("[role=status]")).toBeNull();
  expect(all("input")).toEqual([]);
});

test("Connect is unavailable while it runs, and keeps the focus", async () => {
  const backend = await open();
  held(backend, "hub_connect");
  await connect(SERVER);
  expect(unavailable("Connect")).toEqual([true]);
  expect(button("Connect").disabled).toBe(false);
  expect(document.activeElement).toBe(button("Connect"));
});

test("a refused connect never takes the focus from where the owner has gone", async () => {
  const backend = await open();
  const reply = held(backend, "hub_connect");
  await connect("nowhere");
  const elsewhere = elsewhereButton();
  elsewhere.focus();
  reply.reject("The server address isn't valid.");
  await settle();
  expect(alerts()).toHaveLength(1);
  expect(document.activeElement).toBe(elsewhere);
});

test("a refused connect takes lost focus to the field it blames", async () => {
  const backend = await open();
  const reply = held(backend, "hub_connect");
  await connect("nowhere");
  (document.activeElement as HTMLElement).blur();
  reply.reject("The server address isn't valid.");
  await settle();
  expect(document.activeElement).toBe(addressField());
});

test("a connect leaves the focus where the owner has moved it", async () => {
  const backend = await open();
  const reply = held(backend, "hub_connect");
  await connect(SERVER);
  const elsewhere = elsewhereButton();
  elsewhere.focus();
  backend.status = statusOf();
  reply.resolve(null);
  await settle();
  expect(document.activeElement).toBe(elsewhere);
});

test.each([
  ["address", "The server address isn't valid. Use a full address.", addressField, tokenField],
  ["token", "The API token isn't valid: it can't hold spaces.", tokenField, addressField],
])("a refused %s is said by its field, and what was typed stays", async (_name, message, blamed, other) => {
  const backend = await open();
  backend.replies.hub_connect = () => Promise.reject(message);
  await connect("hub.example.invalid", TOKEN);
  expect(alerts()).toEqual([`! ${message}`]);
  expect(blamed().getAttribute("aria-invalid")).toBe("true");
  expect(describing(blamed())).toEqual([`! ${message}`]);
  expect(other().hasAttribute("aria-invalid")).toBe(false);
  expect(describing(other())).toEqual([]);
  expect(document.activeElement).toBe(blamed());
  expect(addressField().value).toBe("hub.example.invalid");
  expect(tokenField().value).toBe(TOKEN);
  expect(addressField().readOnly).toBe(false);
  // The status is read again, as a failed connect can have changed something.
  expect(backend.count("hub_status")).toBe(2);
});

test("a failure about no field marks none, and the next try clears it", async () => {
  const backend = await open();
  const message = "the Connect a server setting: permission denied";
  const succeeds = backend.replies.hub_connect!;
  backend.replies.hub_connect = () => Promise.reject(message);
  await connect(SERVER);
  expect(alerts()).toEqual([`! ${message}`]);
  expect(all("[aria-invalid]")).toEqual([]);
  expect(document.activeElement).toBe(button("Connect"));
  expect(found("Cancel")).toBeUndefined();

  backend.replies.hub_connect = succeeds;
  await use("Connect");
  expect(alerts()).toEqual([]);
  expect(textIn(stateLine())).toContain(`Connected to ${SERVER}.`);
});

test("the form stays after a failed connect that left the setting on", async () => {
  const backend = await open();
  const why = "~/.config/zanmarchy/hub/connection.json is missing; connect again";
  backend.replies.hub_connect = () => {
    backend.status = statusOf({ token_set: false, address: null, problem: why });
    return Promise.reject(why);
  };
  await connect(SERVER, TOKEN);
  expect(addressField().value).toBe(SERVER);
  expect(tokenField().value).toBe(TOKEN);
  // Said once, though the status gives the same reason.
  expect(alerts()).toEqual([`! ${why}`]);
  await use("Cancel");
  expect(alerts()).toEqual([`! ${why}`]);
  expect(document.activeElement).toBe(button("Change connection…"));
});

test("the token is forgotten when the screen goes away", async () => {
  await open();
  type(tokenField(), TOKEN);
  const field = tokenField();
  await leave();
  expect(field.value).toBe("");
});

test.each(["hub_connect", "hub_ask_disconnect", "hub_disconnect"])(
  "leaving while %s is pending brings no error and keeps no token",
  async (command) => {
    const errors = vi.spyOn(console, "error");
    const warnings = vi.spyOn(console, "warn");
    for (const end of ["resolve", "reject"] as const) {
      const backend = await connected();
      const reply = held(backend, command);
      let field: HTMLInputElement | undefined;
      if (command === "hub_connect") {
        await use("Change connection…");
        field = tokenField();
        type(field, TOKEN);
        await use("Save");
      } else {
        await use("Disconnect…");
        if (command === "hub_disconnect") await use("Disconnect");
      }
      expect(backend.count(command)).toBe(1);

      await leave();
      const elsewhere = elsewhereButton();
      elsewhere.focus();
      reply[end](command === "hub_ask_disconnect" ? QUESTION : "The API token isn't valid.");
      await settle();
      expect(field?.value ?? "").toBe("");
      expect($("dialog")).toBeNull();
      expect(document.activeElement).toBe(elsewhere);
      elsewhere.remove();
    }
    expect(errors).not.toHaveBeenCalled();
    expect(warnings).not.toHaveBeenCalled();
    vi.restoreAllMocks();
  },
);

test("a refused connect whose status read fails too forgets the token with the form", async () => {
  const backend = await open();
  const reads = backend.replies.hub_status!;
  backend.replies.hub_connect = () => Promise.reject("The API token isn't valid.");
  type(addressField(), SERVER);
  type(tokenField(), TOKEN);
  const field = tokenField();
  backend.replies.hub_status = () => Promise.reject("no backend");
  await use("Connect");
  expect(all("input")).toEqual([]);
  expect(field.value).toBe("");
  expect(document.activeElement).toBe($("h2"));

  backend.replies.hub_status = reads;
  await use("Try again");
  expect(addressField().value).toBe(SERVER);
  expect(tokenField().value).toBe("");
});

test("changing starts from the saved address and an empty token", async () => {
  const backend = await connected();
  await use("Change connection…");
  expect(addressField().value).toBe(SERVER);
  expect(tokenField().value).toBe("");
  expect(document.activeElement).toBe(addressField());
  expect(describing(tokenField())).toEqual(["Leaving this empty removes the saved token."]);
  expect(all("button").map(textIn)).toEqual(["Save", "Cancel"]);

  await use("Save");
  expect(backend.args("hub_connect")).toEqual([{ address: SERVER, token: "" }]);
  expect(textIn(stateLine())).toBe(`Connected to ${SERVER}. No API token is saved.`);
  expect(document.activeElement).toBe(stateLine());
});

test("with no token saved, nothing warns of removing one", async () => {
  await connected(statusOf({ token_set: false }));
  await use("Change connection…");
  expect(words()).not.toContain("removes");
  expect(tokenField().hasAttribute("aria-describedby")).toBe(false);
});

test("Cancel changes nothing, forgets the token and goes back to its button", async () => {
  const backend = await connected();
  await use("Change connection…");
  type(addressField(), "http://other.example.invalid");
  type(tokenField(), TOKEN);
  const field = tokenField();
  await use("Cancel");
  expect(backend.count("hub_connect")).toBe(0);
  expect(field.value).toBe("");
  expect(textIn(stateLine())).toBe(`Connected to ${SERVER}. An API token is saved.`);
  expect(document.activeElement).toBe(button("Change connection…"));
  await use("Change connection…");
  expect(addressField().value).toBe(SERVER);
  expect(tokenField().value).toBe("");
});

test("Cancel takes away why the change was refused", async () => {
  const backend = await connected();
  backend.replies.hub_connect = () => Promise.reject("The API token isn't valid.");
  await use("Change connection…");
  await use("Save");
  expect(alerts()).toHaveLength(1);
  await use("Cancel");
  expect(alerts()).toEqual([]);
});

test.each([
  ["http://hub.example.invalid", true],
  ["  HTTP://hub.example.invalid", true],
  ["https://hub.example.invalid", false],
  ["https://hub.example.invalid/?a=http://b", false],
  ["hub.example.invalid", false],
])("an unencrypted address is noted: %s, %s", async (address, isNoted) => {
  const backend = await open();
  type(addressField(), address);
  const note = "With http://, the connection isn't encrypted.";
  expect(words().includes(note)).toBe(isNoted);
  expect(describing(addressField())).toEqual(isNoted ? [note] : []);
  // It is a note only.
  await use("Connect");
  expect(backend.count("hub_connect")).toBe(1);
});

test.each([
  ["http://hub.example.invalid", true],
  [SERVER, false],
])("the connected view notes an unencrypted connection: %s, %s", async (address, isNoted) => {
  await connected(statusOf({ address }));
  const note = "With http://, the connection isn't encrypted.";
  expect(words().includes(note)).toBe(isNoted);
  expect(describing(stateLine())).toEqual(isNoted ? [note] : []);
  // While changing, the note is about what is typed, and is there once at most.
  await use("Change connection…");
  expect(describing(addressField())).toEqual(isNoted ? [note] : []);
  expect(describing(stateLine())).toEqual([]);
  type(addressField(), "https://other.example.invalid");
  expect(words()).not.toContain(note);
});

test("a saved connection that can't be used is explained, and can be replaced", async () => {
  const why = "~/.config/zanmarchy/hub/connection.json is not as Rook writes it";
  const backend = await connected(statusOf({ token_set: false, address: null, problem: why }));
  expect(textIn(stateLine())).toBe("A server is connected, but Rook can't use what is saved for it.");
  expect(alerts()).toEqual([`! ${why}`]);
  expect(all("button").map(textIn)).toEqual(["Change connection…", "Disconnect…"]);
  await use("Change connection…");
  expect(addressField().value).toBe("");
  expect(describing(tokenField())).toEqual(["Leaving this empty removes any saved token."]);
  await connect(SERVER, "", "Save");
  expect(backend.count("hub_connect")).toBe(1);
  expect(alerts()).toEqual([]);
});

test("a saved connection that can't be used can be disconnected", async () => {
  const backend = await connected(statusOf({ token_set: false, address: null, problem: "gone" }));
  await use("Disconnect…");
  await use("Disconnect");
  expect(backend.count("hub_disconnect")).toBe(1);
  expect(textIn(stateLine())).toContain("No server is connected.");
  expect(alerts()).toEqual([]);
});

/** Off, with a switch that doesn't count. */
const SPOILED = { ...OFF, problem: "the Connect a server setting is a link; Rook left it alone" };

test("off with a problem, it is shown and the owner can connect or disconnect", async () => {
  await open(new HubBackend(SPOILED));
  expect(alerts()).toEqual([`! ${SPOILED.problem}`]);
  expect(all("button").map(textIn)).toEqual(["Connect", "Disconnect…"]);
  expect(describing(tokenField())).toEqual(["Leaving this empty removes any saved token."]);
  await connect(SERVER);
  expect(alerts()).toEqual([]);
});

test("off with a problem, a confirmed disconnect clears it", async () => {
  const backend = await open(new HubBackend(SPOILED));
  await use("Disconnect…");
  expect(textIn($("dialog"))).toContain(QUESTION.description);
  expect(document.activeElement).toBe(button("Cancel"));
  await use("Cancel");
  expect(document.activeElement).toBe(button("Disconnect…"));
  expect(backend.count("hub_disconnect")).toBe(0);

  type(addressField(), SERVER);
  type(tokenField(), TOKEN);
  await use("Disconnect…");
  await use("Disconnect");
  expect(backend.args("hub_disconnect")).toEqual([{ confirmation: QUESTION.token }]);
  expect(alerts()).toEqual([]);
  expect(all("button").map(textIn)).toEqual(["Connect"]);
  expect(document.activeElement).toBe(stateLine());
  expect(addressField().value).toBe("");
  expect(tokenField().value).toBe("");
});

test("off with a problem, a disconnect that fails says why and can be tried again", async () => {
  const backend = await open(new HubBackend(SPOILED));
  const message = "the Connect a server setting: is a directory";
  const succeeds = backend.replies.hub_disconnect!;
  backend.replies.hub_disconnect = () => Promise.reject(message);
  type(tokenField(), TOKEN);
  await use("Disconnect…");
  await use("Disconnect");
  expect(alerts()).toEqual([`! ${SPOILED.problem}`, `! ${message}`]);
  expect(document.activeElement).toBe(button("Disconnect…"));
  // Nothing was disconnected, so what was typed stays.
  expect(tokenField().value).toBe(TOKEN);

  backend.replies.hub_disconnect = succeeds;
  await use("Disconnect…");
  await use("Disconnect");
  expect(backend.count("hub_disconnect")).toBe(2);
  expect(alerts()).toEqual([]);
});

test("Disconnect asks first, on Cancel, and Cancel or Escape changes nothing", async () => {
  const backend = await connected();
  for (const no of ["Enter", "Escape"]) {
    await use("Disconnect…");
    const dialog = $("dialog") as HTMLElement;
    expect(textIn(dialog.querySelector("h2"))).toBe("Disconnect from the server?");
    expect(textIn(dialog)).toContain(QUESTION.description);
    expect(document.activeElement).toBe(button("Cancel"));
    press(no);
    await settle();
    expect($("dialog")).toBeNull();
    expect(document.activeElement).toBe(button("Disconnect…"));
  }
  expect(backend.count("hub_ask_disconnect")).toBe(2);
  expect(backend.count("hub_disconnect")).toBe(0);
});

test("a yes disconnects with the question's token and goes to the off screen", async () => {
  const backend = await connected();
  const reply = held(backend, "hub_disconnect");
  await use("Disconnect…");
  await use("Disconnect");
  expect(backend.args("hub_disconnect")).toEqual([{ confirmation: QUESTION.token }]);
  expect(textIn($("[role=status]"))).toBe("Disconnecting…");
  expect(unavailable("Change connection…", "Disconnect…")).toEqual([true, true]);
  expect(document.activeElement).toBe(button("Disconnect…"));
  // Nothing else starts meanwhile.
  await use("Disconnect…");
  await use("Change connection…");
  expect(backend.count("hub_ask_disconnect")).toBe(1);
  expect(all("input")).toEqual([]);

  backend.status = OFF;
  reply.resolve(null);
  await settle();
  expect(textIn(stateLine())).toContain("No server is connected.");
  expect(document.activeElement).toBe(stateLine());
  expect(addressField().value).toBe("");
  expect(alerts()).toEqual([]);
});

test("after a cancelled change and a disconnect, the form is empty", async () => {
  await connected();
  await use("Change connection…");
  await use("Cancel");
  await use("Disconnect…");
  await use("Disconnect");
  expect(addressField().value).toBe("");
});

test("a refused confirmation says why and leaves the connection", async () => {
  const backend = await connected();
  const message = "A server was connected after you were asked; please confirm again.";
  backend.replies.hub_disconnect = () => Promise.reject(message);
  await use("Disconnect…");
  await use("Disconnect");
  expect(alerts()).toEqual([`! ${message}`]);
  expect(textIn(stateLine())).toContain(`Connected to ${SERVER}.`);
  expect(document.activeElement).toBe(button("Disconnect…"));
  // Asking again takes the old message away.
  await use("Disconnect…");
  expect(alerts()).toEqual([]);
});

test("a disconnect that leaves something behind says so on the off screen", async () => {
  const backend = await connected();
  const message = "Rook is now off. Delete the saved address and token yourself.";
  backend.replies.hub_disconnect = () => {
    backend.status = OFF;
    return Promise.reject(message);
  };
  await use("Disconnect…");
  await use("Disconnect");
  expect(alerts()).toEqual([`! ${message}`]);
  expect(textIn(stateLine())).toContain("No server is connected.");
  expect(document.activeElement).toBe(stateLine());
  expect(addressField().hasAttribute("aria-invalid")).toBe(false);
});

test("a question that can't be asked says why, and no dialog opens", async () => {
  const backend = await connected();
  backend.replies.hub_ask_disconnect = () => Promise.reject("No confirmation could be made.");
  await use("Disconnect…");
  expect($("dialog")).toBeNull();
  expect(alerts()).toEqual(["! No confirmation could be made."]);
  expect(document.activeElement).toBe(button("Disconnect…"));
  await use("Change connection…");
  expect(alerts()).toEqual([]);
});

test("while the question is on its way, nothing else starts", async () => {
  const backend = await connected();
  const reply = held(backend, "hub_ask_disconnect");
  await use("Disconnect…");
  await use("Disconnect…");
  await use("Change connection…");
  expect(unavailable("Change connection…", "Disconnect…")).toEqual([true, true]);
  expect(backend.count("hub_ask_disconnect")).toBe(1);
  expect(all("input")).toEqual([]);
  reply.resolve(QUESTION);
  await settle();
  expect($("dialog")).not.toBeNull();
});

test("Enter held down and the second click of a double click do nothing", async () => {
  const backend = await connected();
  button("Disconnect…").focus();
  press("Enter", { repeat: true });
  button("Disconnect…").dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, detail: 2 }));
  await settle();
  expect(backend.count("hub_ask_disconnect")).toBe(0);

  await use("Disconnect…");
  button("Disconnect").dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, detail: 2 }));
  await settle();
  expect(backend.count("hub_disconnect")).toBe(0);
  expect($("dialog")).not.toBeNull();
});

test("a status that can't be read is said, and can be read again", async () => {
  const backend = new HubBackend(statusOf());
  const reads = backend.replies.hub_status!;
  backend.replies.hub_status = () => Promise.reject("no backend");
  await open(backend);
  expect(alerts()[0]).toContain("no backend");
  expect(all("input")).toEqual([]);
  expect(all("button").map(textIn)).toEqual(["Try again"]);

  backend.replies.hub_status = reads;
  await use("Try again");
  expect(alerts()).toEqual([]);
  expect(document.activeElement).toBe(stateLine());
});

test("the focus goes to the heading if the status can't be read after a connect", async () => {
  const backend = await open();
  backend.replies.hub_status = () => Promise.reject("no backend");
  await connect(SERVER, TOKEN);
  expect(alerts()[0]).toContain("no backend");
  expect(document.activeElement).toBe($("h2"));
});

test("until the status has come, it says that it is reading", async () => {
  const backend = new HubBackend();
  held(backend, "hub_status");
  await open(backend);
  expect(textIn($("[role=status]"))).toBe("Reading the setting…");
  expect(all("input, button")).toEqual([]);
});
