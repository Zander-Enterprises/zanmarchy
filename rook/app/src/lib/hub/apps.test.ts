// Tests for "Apps" in Settings: what it lists, what it sends to the backend, when
// it reads the list again and where the focus goes.
import { flushSync } from "svelte";
import { afterEach, expect, test, vi } from "vitest";
import { appIcons } from "../components/icons";
import { appOf, APPS, BAD_ADDRESS, HubBackend, OFF, SERVER, statusOf } from "./fixtures/backend";
import {
  $,
  alerts,
  all,
  button,
  buttons,
  cleanUp,
  describing,
  elsewhereButton,
  found,
  held,
  labelled,
  leave,
  open,
  press,
  settle,
  textIn,
  type,
  use,
} from "./fixtures/screen";

afterEach(cleanUp);

const OTHER = "https://other.example.invalid";
const NAME_REFUSED = "An app needs a name of one line and at most 64 characters.";

const section = () => all("section").find((one) => textIn(one.querySelector("h2")) === "Apps");
const block = () => section() as HTMLElement;
const heading = () => block().querySelector("h2");
const rows = () => all("li", block());
const names = () => rows().map((row) => textIn(row.querySelector(".about p")));
const row = (name: string) => rows().find((one) => textIn(one.querySelector(".about p")) === name) as HTMLElement;
const nameField = () => labelled("Name", block()) as HTMLInputElement;
const addressField = () => labelled("Address", block()) as HTMLInputElement;
const radios = () => all("input[type=radio]", block()) as HTMLInputElement[];
/** What the block's live region, there all along, says now. */
const heard = () => textIn(block().querySelector("[role=status].heard"));
const unavailable = (...labels: string[]) =>
  labels.map((label) => button(label).getAttribute("aria-disabled") === "true");

const connected = () => open(new HubBackend(statusOf()));

/** Opens a form, fills in what is given and presses `press`. */
async function change(app: string, fields: { name?: string; address?: string }, done = "Save") {
  await use(`Edit ${app}`);
  if (fields.name !== undefined) type(nameField(), fields.name);
  if (fields.address !== undefined) type(addressField(), fields.address);
  await use(done, block());
}

async function addApp(name: string, address: string) {
  await use("Add an app…");
  type(nameField(), name);
  type(addressField(), address);
  await use("Add app");
}

/** Changes the connection to `address`, as the owner does above the list. */
async function connectTo(address: string) {
  await use("Change connection…");
  type(labelled("Server address") as HTMLInputElement, address);
  await use("Save");
}

test.each([
  ["off", OFF],
  ["off with a problem", { ...OFF, problem: "the Connect a server setting is a link" }],
  ["connected but unusable", statusOf({ address: null, problem: "connection.json is missing" })],
])("there is no Apps block and no list is asked for while %s", async (_how, status) => {
  const backend = await open(new HubBackend(status));
  expect(section()).toBeUndefined();
  expect(backend.count("hub_apps")).toBe(0);
});

test("the block goes if the setting can't be read any more", async () => {
  const backend = await connected();
  expect(section()).toBeDefined();
  backend.replies.hub_connect = () => Promise.reject("The API token isn't valid.");
  backend.replies.hub_status = () => Promise.reject("no backend");
  await connectTo(SERVER);
  expect(section()).toBeUndefined();
});

test("each app has its icon and name, and says in words how its address stands", async () => {
  await connected();
  expect(names()).toEqual(["Notes", "Mail", "Photos"]);
  expect(textIn(row("Notes"))).toContain("Address: /notes/");
  expect(textIn(row("Mail"))).toContain("No address yet.");
  expect(all("p", row("Photos")).map(textIn)).toContain(`! ${BAD_ADDRESS}`);
  expect(textIn(row("Photos"))).toContain("Saved address: https://old.example.invalid/");
  expect(row("Notes").querySelector("path")?.getAttribute("d")).toBe(appIcons.notes);
  expect(row("Mail").querySelector("path")?.getAttribute("d")).toBe(appIcons.mail);
  expect(buttons(row("Mail"))).toEqual(["Edit Mail", "Remove Mail"]);
  expect(alerts(block())).toEqual([]);
});

test("an address that isn't sent to the window is said to be saved", async () => {
  const backend = new HubBackend(statusOf());
  backend.apps = [appOf("a", "Hidden", { has_address: true, problem: BAD_ADDRESS })];
  await open(backend);
  expect(textIn(row("Hidden"))).toContain("The saved address isn't shown, as it may hold a name or password.");
  expect(textIn(row("Hidden"))).not.toContain("null");
});

test("an empty list says so, and an app can be added", async () => {
  const backend = new HubBackend(statusOf());
  backend.apps = [];
  await open(backend);
  expect(textIn(block())).toContain("No apps in the list.");
  expect(buttons(block())).toEqual(["Add an app…"]);
});

test("it says that it is reading, then why it can't, and tries again", async () => {
  const backend = new HubBackend(statusOf());
  const reads = backend.replies.hub_apps!;
  const reply = held(backend, "hub_apps");
  await open(backend);
  expect(textIn(block().querySelector("[role=status]"))).toBe("Reading the app list…");
  expect(buttons(block())).toEqual([]);

  reply.reject("apps.json is not as Rook writes it");
  await settle();
  expect(alerts(block())[0]).toContain("apps.json is not as Rook writes it");
  expect(buttons(block())).toEqual(["Try again"]);

  backend.replies.hub_apps = reads;
  await use("Try again");
  expect(alerts(block())).toEqual([]);
  expect(names()).toEqual(["Notes", "Mail", "Photos"]);
  expect(document.activeElement).toBe(heading());
});

test("adding sends the name, the address and the chosen icon", async () => {
  const backend = await connected();
  await use("Add an app…");
  expect(textIn(block().querySelector("h3"))).toBe("Add an app");
  expect(document.activeElement).toBe(nameField());
  expect(nameField().value).toBe("");
  expect(addressField().value).toBe("");
  expect(describing(addressField())).toEqual([
    "A path on your server, such as /jellyfin/, or a full address there. It can be set later.",
  ]);

  type(nameField(), "Library");
  type(addressField(), "/library/");
  radios()
    .find((one) => one.value === "shelf")
    ?.click();
  flushSync();
  await use("Add app");
  expect(backend.args("hub_app_add")).toEqual([{ name: "Library", icon: "shelf", address: "/library/" }]);
  expect(textIn(row("Library"))).toContain("Address: /library/");
  expect(all("input", block())).toEqual([]);
  expect(document.activeElement).toBe(button("Add an app…"));
});

test("the icon is a labelled choice of the design's ten", async () => {
  await connected();
  await use("Add an app…");
  expect(textIn(block().querySelector("legend"))).toBe("Icon");
  expect(radios().map((one) => textIn(one.closest("label")))).toEqual(
    ["Notes", "Mail", "Git", "Photos", "Books", "Passwords", "Shelf", "Globe", "Drives", "Server"],
  );
  expect(new Set(radios().map((one) => one.name)).size).toBe(1);
  expect(radios().filter((one) => one.checked).map((one) => one.value)).toEqual(["notes"]);
});

test.each([
  ["the name", () => nameField()],
  ["the address", () => addressField()],
  ["an icon", () => radios()[0] as HTMLInputElement],
])("Enter on %s adds, once however long it is held", async (_what, field) => {
  const backend = await connected();
  await use("Add an app…");
  type(nameField(), "Library");
  field().focus();
  press("Enter", { repeat: true });
  press("Enter", { isComposing: true });
  await settle();
  expect(backend.count("hub_app_add")).toBe(0);
  press("Enter");
  await settle();
  expect(backend.count("hub_app_add")).toBe(1);
});

test("renaming sends no address, so an unusable one doesn't stop it", async () => {
  const backend = await connected();
  await use("Edit Photos");
  expect(textIn(block().querySelector("h3"))).toBe("Edit Photos");
  expect(nameField().value).toBe("Photos");
  expect(addressField().value).toBe("https://old.example.invalid/");
  expect(describing(addressField())).toEqual([
    "The saved address can't be used on this server.",
    expect.stringContaining("A path on your server, such as /jellyfin/"),
  ]);
  expect(document.activeElement).toBe(nameField());
  expect(radios()).toEqual([]);

  type(nameField(), "Pictures");
  await use("Save");
  expect(backend.args("hub_app_edit")).toEqual([{ id: "photos", name: "Pictures", address: null }]);
  expect(names()).toEqual(["Notes", "Mail", "Pictures"]);
  expect(document.activeElement).toBe(button("Edit Pictures"));
});

test.each([
  ["Notes", "notes"],
  ["Mail", "mail"],
])("a changed address is sent: %s", async (name, app) => {
  const backend = await connected();
  await change(name, { address: "/new/" });
  expect(backend.args("hub_app_edit")).toEqual([{ id: app, name, address: "/new/" }]);
  expect(textIn(row(name))).toContain("Address: /new/");
  expect(document.activeElement).toBe(button(`Edit ${name}`));
});

test("emptying the address removes it, and the form says so", async () => {
  const backend = await connected();
  await use("Edit Notes");
  expect(describing(addressField())[0]).toContain("Leaving this empty removes the address.");
  type(addressField(), "");
  await use("Save");
  expect(backend.args("hub_app_edit")).toEqual([{ id: "notes", name: "Notes", address: "" }]);
  expect(textIn(row("Notes"))).toContain("No address yet.");
  expect(document.activeElement).toBe(button("Edit Notes"));
});

test.each([
  ["empty", ""],
  ["blank", "  "],
])("a hidden address is kept when the field is left %s, and the form says so", async (_how, typed) => {
  const backend = new HubBackend(statusOf());
  backend.apps = [appOf("a", "Hidden", { has_address: true, problem: BAD_ADDRESS })];
  await open(backend);
  await use("Edit Hidden");
  expect(addressField().value).toBe("");
  const said = describing(addressField()).join(" ");
  expect(said).toContain("may hold a name or password. Leave this empty to keep it, or type a new one to replace it.");
  expect(said).not.toContain("removes");
  type(addressField(), typed);
  await use("Save");
  expect(backend.args("hub_app_edit")).toEqual([{ id: "a", name: "Hidden", address: null }]);
});

test.each([
  ["address", BAD_ADDRESS, addressField, nameField],
  ["name", NAME_REFUSED, nameField, addressField],
])("a refused %s is said at its field, and what was typed stays", async (_which, message, blamed, other) => {
  for (const [opener, done, command] of [
    ["Add an app…", "Add app", "hub_app_add"],
    ["Edit Notes", "Save", "hub_app_edit"],
  ] as const) {
    const backend = await connected();
    backend.replies[command] = () => Promise.reject(message);
    await use(opener);
    type(nameField(), "Library");
    type(addressField(), "elsewhere");
    await use(done);
    expect(alerts()).toEqual([`! ${message}`]);
    expect(blamed().nextElementSibling?.textContent).toContain(message);
    expect(blamed().getAttribute("aria-invalid")).toBe("true");
    expect(describing(blamed()).slice(-1)).toEqual([`! ${message}`]);
    expect(other().hasAttribute("aria-invalid")).toBe(false);
    expect(document.activeElement).toBe(blamed());
    expect(nameField().value).toBe("Library");
    expect(addressField().value).toBe("elsewhere");
    expect(nameField().readOnly).toBe(false);
    await cleanUp();
  }
});

test("a failure about no field is said once, marks none, and the next try clears it", async () => {
  const backend = await connected();
  const succeeds = backend.replies.hub_app_edit!;
  backend.replies.hub_app_edit = () => Promise.reject("That app is not in the list.");
  await change("Notes", { name: "Jots" });
  expect(alerts()).toEqual(["! That app is not in the list."]);
  expect(all("[aria-invalid]")).toEqual([]);
  expect(document.activeElement).toBe(button("Save"));
  expect(nameField().value).toBe("Jots");

  backend.replies.hub_app_edit = succeeds;
  await use("Save");
  expect(alerts()).toEqual([]);
  expect(names()).toContain("Jots");
});

test("one thing at a time: an open form hides the other actions", async () => {
  await connected();
  await use("Edit Mail");
  expect(buttons(block())).toEqual(["Save", "Cancel"]);
  await use("Cancel");
  await use("Add an app…");
  expect(buttons(block())).toEqual(["Add app", "Cancel"]);
});

test.each(["Edit Notes", "Edit Photos", "Add an app…"].flatMap((opener) => [[opener, "Cancel"], [opener, "Escape"]]))(
  "after %s, %s sends nothing, forgets what was typed and goes back",
  async (opener = "", how = "") => {
    const backend = await connected();
    await use(opener);
    const before = [nameField().value, addressField().value];
    type(nameField(), "Changed");
    type(addressField(), "/changed/");
    // Escape first drops an input method's word.
    press("Escape", { isComposing: true });
    press("Escape", { keyCode: 229 });
    await settle();
    expect(nameField().value).toBe("Changed");
    if (how === "Cancel") await use("Cancel");
    else press("Escape");
    await settle();
    expect(all("input", block())).toEqual([]);
    expect(backend.calls.filter((call) => call.command.startsWith("hub_app_"))).toEqual([]);
    expect(document.activeElement).toBe(button(opener));
    await use(opener);
    expect([nameField().value, addressField().value]).toEqual(before);
  },
);

test("Escape with an icon choice focused is Cancel", async () => {
  const backend = await connected();
  await use("Add an app…");
  const choice = radios()[1] as HTMLInputElement;
  choice.focus();
  expect(document.activeElement).toBe(choice);
  press("Escape");
  await settle();
  expect(all("input", block())).toEqual([]);
  expect(backend.count("hub_app_add")).toBe(0);
  expect(document.activeElement).toBe(button("Add an app…"));
});

test("a save that is running is not sent again, nor changed or cancelled", async () => {
  const backend = await connected();
  const reply = held(backend, "hub_app_edit");
  await change("Notes", { name: "Jots" });
  expect(unavailable("Save", "Cancel")).toEqual([true, true]);
  expect(button("Save").disabled).toBe(false);
  expect(document.activeElement).toBe(button("Save"));
  expect(textIn(block())).toContain("Saving…");
  expect(heard()).toBe("Saving…");
  // Said once, by the live region.
  expect(all("[role=status]", block())).toHaveLength(1);
  expect(nameField().readOnly).toBe(true);
  expect(addressField().readOnly).toBe(true);
  await use("Save");
  nameField().focus();
  press("Enter");
  press("Escape");
  await use("Cancel");
  expect(backend.count("hub_app_edit")).toBe(1);
  expect(nameField().value).toBe("Jots");

  reply.resolve(null);
  await settle();
  expect(all("input", block())).toEqual([]);
});

test("the live region is there before a save, and says when it is done", async () => {
  await connected();
  const region = block().querySelector("[role=status].heard");
  expect(region?.textContent).toBe("");
  await change("Notes", { name: "Jots" });
  expect(heard()).toBe("Jots saved.");
  expect(block().querySelector("[role=status].heard")).toBe(region);
  await addApp("Library", "");
  expect(heard()).toBe("Library saved.");
  await use("Remove Library");
  await use("Remove app");
  expect(heard()).toBe("Library removed.");
  // The next action takes it away, so the same words are news again.
  await use("Edit Jots");
  expect(heard()).toBe("");
});

test.each([
  ["a save", "Jots saved.", () => change("Notes", { name: "Jots" })],
  [
    "a removal",
    "Mail removed.",
    async () => {
      await use("Remove Mail");
      await use("Remove app");
    },
  ],
])("after %s, a list that can't be read is said, and the focus goes to the heading", async (_what, said, act) => {
  const backend = await connected();
  backend.replies.hub_apps = () => Promise.reject("apps.json: permission denied");
  await act();
  expect(alerts(block())).toHaveLength(1);
  expect(alerts(block())[0]).toContain("apps.json: permission denied");
  expect(heard()).toBe(said);
  expect(buttons(block())).toEqual(["Try again"]);
  expect(document.activeElement).toBe(heading());
});

test("Try again that fails once more keeps the focus", async () => {
  const backend = new HubBackend(statusOf());
  backend.replies.hub_apps = () => Promise.reject("apps.json: permission denied");
  await open(backend);
  await use("Try again");
  expect(backend.count("hub_apps")).toBe(2);
  expect(alerts(block())[0]).toContain("apps.json: permission denied");
  expect(document.activeElement).toBe(button("Try again"));
});

test("each of the six starting apps can be given its address on the screen", async () => {
  const six = ["Notes", "Mail", "Git", "Photos", "Books", "Passwords"];
  const backend = new HubBackend(statusOf());
  backend.apps = six.map((name) => appOf(name.toLowerCase(), name));
  await open(backend);
  for (const name of six) await change(name, { address: `/${name.toLowerCase()}/` });
  expect(backend.args("hub_app_edit")).toEqual(
    six.map((name) => ({ id: name.toLowerCase(), name, address: `/${name.toLowerCase()}/` })),
  );
  for (const name of six) expect(textIn(row(name))).toContain(`Address: /${name.toLowerCase()}/`);
});

test("a save leaves the focus where the owner has moved it", async () => {
  const backend = await connected();
  const reply = held(backend, "hub_app_edit");
  await change("Notes", { name: "Jots" });
  const elsewhere = elsewhereButton();
  elsewhere.focus();
  reply.resolve(null);
  await settle();
  expect(document.activeElement).toBe(elsewhere);
});

test("a refused save never takes the focus from where the owner has gone", async () => {
  const backend = await connected();
  const reply = held(backend, "hub_app_edit");
  await change("Notes", { address: "elsewhere" });
  const elsewhere = elsewhereButton();
  elsewhere.focus();
  reply.reject(BAD_ADDRESS);
  await settle();
  expect(alerts()).toHaveLength(1);
  expect(document.activeElement).toBe(elsewhere);
});

test.each([
  [BAD_ADDRESS, addressField],
  ["apps.json: permission denied", nameField],
])("a refused save takes lost focus to a field: %s", async (message, field) => {
  const backend = await connected();
  const reply = held(backend, "hub_app_edit");
  await change("Notes", { address: "elsewhere" });
  (document.activeElement as HTMLElement).blur();
  reply.reject(message);
  await settle();
  expect(document.activeElement).toBe(field());
});

test("Remove asks first, on Cancel, and Cancel or Escape changes nothing", async () => {
  const backend = await connected();
  for (const no of ["Enter", "Escape"]) {
    await use("Remove Mail");
    const dialog = $("dialog") as HTMLElement;
    expect(textIn(dialog.querySelector("h2"))).toBe("Remove Mail?");
    expect(textIn(dialog)).toContain("Only Rook's entry for it goes");
    expect(textIn(dialog)).toContain("Nothing on your server is deleted.");
    expect(document.activeElement).toBe(button("Cancel"));
    press(no);
    await settle();
    expect($("dialog")).toBeNull();
    expect(document.activeElement).toBe(button("Remove Mail"));
  }
  expect(backend.count("hub_app_remove")).toBe(0);
});

test.each([
  ["Notes", "notes", "Edit Mail"],
  ["Mail", "mail", "Edit Photos"],
  ["Photos", "photos", "Edit Mail"],
])("a yes removes %s and goes to the app now in its place", async (name, app, next) => {
  const backend = await connected();
  await use(`Remove ${name}`);
  await use("Remove app");
  expect(backend.args("hub_app_remove")).toEqual([{ id: app }]);
  expect(names()).not.toContain(name);
  expect(names()).toHaveLength(2);
  expect(document.activeElement).toBe(button(next));
});

test("removing the only app goes to adding one", async () => {
  const backend = new HubBackend(statusOf());
  backend.apps = APPS.slice(0, 1);
  await open(backend);
  await use("Remove Notes");
  await use("Remove app");
  expect(textIn(block())).toContain("No apps in the list.");
  expect(document.activeElement).toBe(button("Add an app…"));
});

test("while an app is removed, nothing else starts", async () => {
  const backend = await connected();
  const reply = held(backend, "hub_app_remove");
  await use("Remove Mail");
  await use("Remove app");
  expect(unavailable("Edit Notes", "Remove Mail", "Add an app…")).toEqual([true, true, true]);
  expect(document.activeElement).toBe(button("Remove Mail"));
  expect(heard()).toBe("Removing…");
  expect(all("[role=status]", block())).toHaveLength(1);
  await use("Remove Mail");
  await use("Edit Notes");
  await use("Add an app…");
  expect($("dialog")).toBeNull();
  expect(all("input", block())).toEqual([]);
  expect(backend.count("hub_app_remove")).toBe(1);

  const elsewhere = elsewhereButton();
  elsewhere.focus();
  reply.resolve(null);
  await settle();
  expect(document.activeElement).toBe(elsewhere);
});

test("a removal that fails says why, reads the list again and keeps the focus", async () => {
  const backend = await connected();
  backend.replies.hub_app_remove = () => Promise.reject("apps.json: permission denied");
  await use("Remove Mail");
  await use("Remove app");
  expect(alerts()).toEqual(["! apps.json: permission denied"]);
  expect(heard()).toBe("");
  expect(backend.count("hub_apps")).toBe(2);
  expect(document.activeElement).toBe(button("Remove Mail"));
  // The next action takes the message away.
  await use("Edit Mail");
  expect(alerts()).toEqual([]);
});

test("Enter held down and the second click of a double click do nothing", async () => {
  await connected();
  button("Remove Mail").focus();
  press("Enter", { repeat: true });
  button("Remove Mail").dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, detail: 2 }));
  await settle();
  expect($("dialog")).toBeNull();
});

test("the list is read on connect, again for another server, and goes on disconnect", async () => {
  const backend = await open();
  expect(section()).toBeUndefined();

  type(labelled("Server address") as HTMLInputElement, SERVER);
  await use("Connect");
  expect(backend.count("hub_apps")).toBe(1);
  expect(names()).toEqual(["Notes", "Mail", "Photos"]);
  // The focus stays with what connected.
  expect(document.activeElement).toBe($("p[tabindex='-1']"));

  await use("Edit Notes");
  backend.apps = [appOf("notes", "Notes", { address: "/notes/", problem: BAD_ADDRESS })];
  await connectTo(OTHER);
  expect(backend.count("hub_apps")).toBe(2);
  // Nothing of the old server's form stays.
  expect(all("input", block())).toEqual([]);
  expect(names()).toEqual(["Notes"]);
  expect(textIn(row("Notes"))).toContain(BAD_ADDRESS);

  await use("Disconnect…");
  await use("Disconnect");
  expect(section()).toBeUndefined();
});

test("a refused connect leaves the list and what is being typed in it", async () => {
  const backend = await connected();
  await use("Edit Notes");
  type(nameField(), "Jots");
  backend.replies.hub_connect = () => Promise.reject("The API token isn't valid.");
  await connectTo(SERVER);
  expect(nameField().value).toBe("Jots");
  expect(backend.count("hub_apps")).toBe(1);
});

test("a late answer about the old server's list changes nothing", async () => {
  const backend = new HubBackend(statusOf());
  const reads = backend.replies.hub_apps!;
  const stale = held(backend, "hub_apps");
  await open(backend);

  backend.replies.hub_apps = reads;
  await connectTo(OTHER);
  stale.resolve([appOf("old", "Old")]);
  await settle();
  expect(names()).toEqual(["Notes", "Mail", "Photos"]);
});

test.each(["hub_apps", "hub_app_add", "hub_app_edit", "hub_app_remove"])(
  "leaving while %s is pending brings no error and moves no focus",
  async (command) => {
    const errors = vi.spyOn(console, "error");
    const warnings = vi.spyOn(console, "warn");
    for (const end of ["resolve", "reject"] as const) {
      const backend = new HubBackend(statusOf());
      const reply = command === "hub_apps" ? held(backend, command) : undefined;
      await open(backend);
      const pending = reply ?? held(backend, command);
      if (command === "hub_app_add") await addApp("Library", "");
      if (command === "hub_app_edit") await change("Notes", { name: "Jots" });
      if (command === "hub_app_remove") {
        await use("Remove Mail");
        await use("Remove app");
      }
      expect(backend.count(command)).toBe(1);

      await leave();
      const elsewhere = elsewhereButton();
      elsewhere.focus();
      pending[end](command === "hub_apps" ? [] : "That app is not in the list.");
      await settle();
      expect($("dialog")).toBeNull();
      expect(document.activeElement).toBe(elsewhere);
      await cleanUp();
    }
    expect(errors).not.toHaveBeenCalled();
    expect(warnings).not.toHaveBeenCalled();
    vi.restoreAllMocks();
  },
);

test("the block never speaks of other websites", async () => {
  await connected();
  await use("Add an app…");
  expect(found("Add app")).toBeDefined();
  expect(textIn(block())).not.toMatch(/web ?site/i);
});
