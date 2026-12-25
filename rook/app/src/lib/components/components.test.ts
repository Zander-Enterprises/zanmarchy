// Tests for the shared components: names, roles and what a click does.
import { type Component, createRawSnippet, flushSync, mount, unmount } from "svelte";
import { afterEach, expect, test, vi } from "vitest";
import Button from "./Button.svelte";
import EmptyState from "./EmptyState.svelte";
import ErrorPanel from "./ErrorPanel.svelte";
import IconButton from "./IconButton.svelte";
import Logo from "./Logo.svelte";
import NavItem from "./NavItem.svelte";
import Spinner from "./Spinner.svelte";

let shown: ReturnType<typeof mount> | undefined;

afterEach(async () => {
  if (shown) await unmount(shown);
  shown = undefined;
});

function show(component: Component<any>, props: Record<string, unknown>) {
  shown = mount(component, { target: document.body, props });
  flushSync();
}

const text = (words: string) => createRawSnippet(() => ({ render: () => `<span>${words}</span>` }));
const $ = (selector: string) => document.querySelector(selector);

test("a button never submits and runs its action", () => {
  const onclick = vi.fn();
  show(Button, { onclick, children: text("Try again") });
  const button = $("button") as HTMLButtonElement;
  expect(button.type).toBe("button");
  button.click();
  expect(onclick).toHaveBeenCalledOnce();
});

test("a button has the form it is given, secondary by default", async () => {
  show(Button, { onclick: () => {}, children: text("Close") });
  expect($("button")?.classList.contains("secondary")).toBe(true);
  for (const form of ["primary", "danger", "ghost"]) {
    if (shown) await unmount(shown);
    show(Button, { form, onclick: () => {}, children: text("Go") });
    expect($("button")?.classList.contains(form)).toBe(true);
    expect($("button")?.classList.contains("secondary")).toBe(false);
  }
});

test("a disabled button does nothing", () => {
  const onclick = vi.fn();
  show(Button, { form: "primary", disabled: true, onclick, children: text("Send") });
  const button = $("button") as HTMLButtonElement;
  expect(button.disabled).toBe(true);
  button.click();
  expect(onclick).not.toHaveBeenCalled();
});

test("a button that is unavailable for now says so and can keep the focus", async () => {
  show(Button, { unavailable: true, onclick: () => {}, children: text("Save") });
  const button = $("button") as HTMLButtonElement;
  expect(button.getAttribute("aria-disabled")).toBe("true");
  expect(button.disabled).toBe(false);
  button.focus();
  expect(document.activeElement).toBe(button);
  if (shown) await unmount(shown);
  show(Button, { onclick: () => {}, children: text("Save") });
  expect($("button")?.hasAttribute("aria-disabled")).toBe(false);
});

test("an icon button is named by its label and runs its action", () => {
  const onclick = vi.fn();
  show(IconButton, { label: "Open settings", icon: "settings", form: "ghost", onclick });
  const button = $("button") as HTMLButtonElement;
  expect(button.getAttribute("aria-label")).toBe("Open settings");
  expect(button.textContent).toBe("");
  expect(button.classList.contains("square")).toBe(true);
  expect(button.querySelector("svg")?.getAttribute("aria-hidden")).toBe("true");
  expect(button.classList.contains("ghost")).toBe(true);
  button.click();
  expect(onclick).toHaveBeenCalledOnce();
});

test("a sidebar item is named by its label alone, with or without an icon", () => {
  const onclick = vi.fn();
  show(NavItem, { label: "Storage", icon: "storage", current: true, onclick });
  const button = $("button") as HTMLButtonElement;
  expect(button.textContent).toBe("Storage");
  expect(button.querySelector("svg")?.getAttribute("aria-hidden")).toBe("true");
  expect(button.getAttribute("aria-current")).toBe("page");
  button.click();
  expect(onclick).toHaveBeenCalledOnce();
});

test("a sidebar item that is not open is not marked, and needs no icon", () => {
  show(NavItem, { label: "Other", current: false, onclick: () => {} });
  expect($("button")?.hasAttribute("aria-current")).toBe(false);
  expect($("button svg")).toBeNull();
});

test("an error panel announces what failed, why, and offers a way on", () => {
  show(ErrorPanel, { title: "Doctor did not load", reason: "gone", children: text("Try again") });
  const alert = $("[role=alert]");
  // Svelte drops a space at the end of an element unless it is written as text.
  expect(alert?.querySelector("h2")?.textContent).toBe("! Doctor did not load");
  expect(alert?.textContent).toContain("gone");
  expect(alert?.textContent).toContain("Try again");
});

test("an error panel that is the whole page has the page's heading", () => {
  show(ErrorPanel, { title: "Doctor did not load", reason: "gone", level: 1, children: text("Try again") });
  expect($("[role=alert] h1")?.textContent).toContain("Doctor did not load");
  expect($("[role=alert] h2")).toBeNull();
});

test("a spinner says in words what is happening", () => {
  show(Spinner, { children: text("Loading Doctor…") });
  expect($("[role=status]")?.textContent).toBe("Loading Doctor…");
});

test("an empty state has a heading and its explanation", () => {
  show(EmptyState, { title: "Nothing here", children: text("Not built yet.") });
  expect($("[role=group][aria-label='Nothing here'] h1")?.textContent).toBe("Nothing here");
  expect($("[role=group] p")?.textContent).toContain("Not built yet.");
});

test("the logo is named Rook", () => {
  show(Logo, {});
  expect($("svg[role=img]")?.getAttribute("aria-label")).toBe("Rook");
});
