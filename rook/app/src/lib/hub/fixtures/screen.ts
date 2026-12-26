// What the hub's screen tests share: showing Settings, finding what is on it and
// using it as the keyboard does.
import { clearMocks } from "@tauri-apps/api/mocks";
import { type Component, flushSync, mount, unmount } from "svelte";
import { later } from "../../chat/fixtures/backend";
import Settings from "../../settings/Settings.svelte";
import { HubBackend } from "./backend";

let shown: ReturnType<typeof mount> | undefined;

export function show(component: Component) {
  shown = mount(component, { target: document.body, props: {} });
}

export async function leave() {
  if (shown) await unmount(shown);
  shown = undefined;
}

export const settle = async () => {
  for (let turns = 0; turns < 8; turns++) await new Promise((done) => setTimeout(done));
  flushSync();
};

/** For `afterEach`. */
export async function cleanUp() {
  await leave();
  await settle();
  clearMocks();
  document.body.replaceChildren();
}

export async function open(backend = new HubBackend()) {
  show(Settings);
  await settle();
  return backend;
}

export const $ = <E extends HTMLElement>(selector: string) => document.querySelector<E>(selector);
/** All but what is in the app's own block, which these tests aren't about. */
export const all = (selector: string, within: ParentNode = document) =>
  [...within.querySelectorAll<HTMLElement>(selector)].filter((one) => !one.closest("[data-app-settings]"));
export const textIn = (element: Element | null | undefined) => element?.textContent?.replace(/\s+/g, " ").trim() ?? "";
export const alerts = (within?: ParentNode) => all("[role=alert]", within).map(textIn);

/** A button's name: its label, or else its words. */
const nameOf = (one: Element) => one.getAttribute("aria-label") ?? textIn(one);
export const buttons = (within?: ParentNode) => all("button", within).map(nameOf);
export const found = (name: string, within?: ParentNode) =>
  all("button", within).find((one) => nameOf(one) === name) as HTMLButtonElement | undefined;
export const button = (name: string, within?: ParentNode) => {
  const one = found(name, within);
  if (!one) throw new Error(`no button "${name}" in ${buttons(within).join(", ")}`);
  return one;
};

/** The field that a `label for` names. */
export const labelled = (label: string, within?: ParentNode) => {
  const name = all("label", within).find((one) => textIn(one) === label) as HTMLLabelElement | undefined;
  return (name && document.getElementById(name.htmlFor)) as HTMLInputElement | null;
};

/** What a screen reader reads about a field, beside its name. */
export const describing = (field: HTMLElement) =>
  (field.getAttribute("aria-describedby")?.split(" ") ?? []).map((id) => textIn(document.getElementById(id)));

export function type(field: HTMLInputElement, value: string) {
  field.value = value;
  field.dispatchEvent(new Event("input", { bubbles: true }));
  flushSync();
}

/** A key as a browser handles it, which turns Enter on a button into a click. */
export function press(key: string, more: KeyboardEventInit = {}) {
  const focused = document.activeElement;
  const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...more });
  focused?.dispatchEvent(event);
  if (key === "Enter" && !event.defaultPrevented && focused instanceof HTMLButtonElement) focused.click();
  flushSync();
}

export async function use(name: string, within?: ParentNode) {
  button(name, within).focus();
  press("Enter");
  await settle();
}

/** A button outside what is shown, to move the focus to. */
export const elsewhereButton = () => document.body.appendChild(document.createElement("button"));

/** A reply that the test gives later. */
export function held(backend: HubBackend, command: string) {
  const reply = later<unknown>();
  backend.replies[command] = () => reply.promise;
  return reply;
}
