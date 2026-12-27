// Component tests for the shell: each region, section switching, the folder
// notice and the places later views fill.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { createRawSnippet, flushSync, mount, unmount } from "svelte";
import { afterEach, expect, test, vi } from "vitest";
import type { SessionFolder } from "./location";
import { sections, type Section } from "./navigation";
import Shell from "./Shell.svelte";
import { viewOf } from "./fixtures/view";

const testSection: Section = {
  id: "test",
  label: "Test section",
  view: viewOf("Test section view"),
};
const otherSection: Section = {
  id: "other",
  label: "Other section",
  view: viewOf("Other section view"),
};

let shell: ReturnType<typeof mount> | undefined;

// The tests have no layout, so these rules themselves are read.
const styleRule = (file: string, selector: string) => {
  const source = readFileSync(join(import.meta.dirname, file), "utf8");
  return source.slice(source.lastIndexOf(`\n  ${selector} {`)).split("}")[0];
};

test("a short window leaves room for the chats in the sidebar", () => {
  expect(styleRule("Sidebar.svelte", "section")).toContain("min-height: calc(var(--hit) * 4);");
});

test("a page's own layers stay under the chat tray", () => {
  expect(styleRule("Shell.svelte", ".sectioned > .content")).toContain("isolation: isolate;");
});

afterEach(async () => {
  if (shell) await unmount(shell);
  shell = undefined;
});

function show(props: Record<string, unknown> = {}) {
  shell = mount(Shell, { target: document.body, props });
  flushSync();
}

const text = (html: string) => createRawSnippet(() => ({ render: () => `<p>${html}</p>` }));
const $ = (selector: string) => document.querySelector(selector);
const crumbs = () => [...document.querySelectorAll("nav[aria-label=Breadcrumb] li")].map((li) => li.textContent);
// The page's content: a section's view, or else the conversation.
const content = () => $("main section.content");
const tray = () => $("[role=region][aria-label='Chat tray']");
const toggle = () => $("button[aria-label='Chat tray']") as HTMLButtonElement;
const navButton = (label: string) =>
  [...document.querySelectorAll<HTMLButtonElement>("nav[aria-label=Sections] button")].find(
    (button) => button.textContent === label,
  );

function choose(label: string) {
  const button = navButton(label);
  if (!button) throw new Error(`no section button "${label}"`);
  button.click();
  flushSync();
}

test("the sync control's focus ring is drawn inside it", () => {
  expect(styleRule("../git/sync/SyncControl.svelte", "section:focus-visible")).toContain(
    "outline-offset: var(--ring-inset);",
  );
});

test("renders each region", () => {
  show();
  expect($("aside[aria-label=Workspace] nav[aria-label=Sections]")).not.toBeNull();
  expect($("main header nav[aria-label=Breadcrumb] ol")).not.toBeNull();
  expect(content()).not.toBeNull();
  expect($("section[aria-label=Composer] textarea")).not.toBeNull();
  expect($("footer[aria-label=Status] [data-folder-notice]")).not.toBeNull();
  expect(crumbs()).toEqual(["New session"]);
});

test("choosing a section switches the content and the breadcrumb", async () => {
  show({ sections: [testSection, otherSection], chat: text("The chat view") });
  expect(content()?.textContent).toContain("The chat view");

  choose("Test section");
  expect(crumbs()).toEqual(["Test section"]);
  expect(navButton("Test section")?.getAttribute("aria-current")).toBe("page");
  expect(navButton("Chat")?.getAttribute("aria-current")).toBeNull();
  await vi.waitFor(() => expect(content()?.textContent).toContain("Test section view"));
  expect(content()?.textContent).not.toContain("The chat view");
  expect(content()?.getAttribute("aria-label")).toBe("Test section");

  choose("Other section");
  expect(crumbs()).toEqual(["Other section"]);
  await vi.waitFor(() => expect(content()?.textContent).toContain("Other section view"));
  expect(content()?.textContent).not.toContain("Test section view");

  choose("Chat");
  expect(crumbs()).toEqual(["New session"]);
  expect(content()?.textContent).toContain("The chat view");
});

test("one entry added to the navigation list adds a section", async () => {
  show({ sections: [...sections, testSection] });
  const labels = [...document.querySelectorAll("nav[aria-label=Sections] button")].map((b) => b.textContent);
  expect(labels).toEqual(["Chat", ...sections.map((s) => s.label), "Test section"]);
  choose("Test section");
  await vi.waitFor(() => expect(content()?.textContent).toContain("Test section view"));
});

test("Server is not drawn like Models", () => {
  const iconOf = (id: string) => sections.find((section) => section.id === id)?.icon;
  expect(iconOf("server")).not.toBe(iconOf("models"));
});

test("the folder notice stays in every location", async () => {
  const home: SessionFolder = { kind: "home" };
  show({ sections: [testSection], folder: home, sessionTitle: "Fix sleep" });
  const notice = () => $("footer[aria-label=Status] [data-folder-notice]")?.textContent;
  expect(notice()).toBe("~/ · Home · Broad access");
  expect(crumbs()).toEqual(["Home", "Fix sleep"]);
  choose("Test section");
  await vi.waitFor(() => expect(content()?.textContent).toContain("Test section view"));
  // Not under the page, but in the tray, where a card is answered.
  expect($("main > .pane > .dock footer")).toBeNull();
  toggle().click();
  flushSync();
  expect(tray()?.querySelector(".tray-head [data-folder-notice]")?.textContent).toBe("~/ · Home · Broad access");
});

test("shows a project session's folder", () => {
  show({ folder: { kind: "project", path: "~/Documents/Projects/Moonseed" } });
  expect($("[data-folder-notice=project]")?.textContent).toBe("~/Documents/Projects/Moonseed · Project folder");
  expect(crumbs()).toEqual(["Moonseed", "New session"]);
});

test("puts each later view in its place", async () => {
  show({
    sections: [testSection],
    sessions: text("Sessions and folder picker"),
    chat: text("Chat view"),
    approvals: text("Approval card"),
    composerTools: text("Model picker"),
    status: text("Local only"),
  });
  expect($("aside[aria-label=Workspace] section[aria-label=Sessions]")?.textContent).toContain(
    "Sessions and folder picker",
  );
  expect(content()?.textContent).toContain("Chat view");
  expect($("section[aria-label=Composer]")?.textContent).toContain("Model picker");
  expect($("footer[aria-label=Status]")?.textContent).toContain("Local only");

  // Outside the chat, approval cards are in the tray.
  choose("Test section");
  await vi.waitFor(() => expect(content()?.textContent).toContain("Test section view"));
  expect(content()?.textContent).not.toContain("Approval card");
  toggle().click();
  flushSync();
  expect(tray()?.querySelector("section[aria-label=Approvals]")?.textContent).toContain("Approval card");
  expect(tray()?.querySelector("section[aria-label=Composer]")?.textContent).toContain("Model picker");
});

test("leaves out the regions of views that are not there yet", () => {
  show();
  expect($("section[aria-label=Sessions]")).toBeNull();
  expect($("section[aria-label=Approvals]")).toBeNull();
  expect(content()?.children.length).toBe(0);
  // The chat page has no tray and no button for one.
  expect(tray()).toBeNull();
  expect(toggle()).toBeNull();
});

test("the composer takes text and has no send button", () => {
  let draft = "Hello";
  show({
    get draft() {
      return draft;
    },
    set draft(value: string) {
      draft = value;
    },
  });
  const box = $("section[aria-label=Composer] textarea") as HTMLTextAreaElement;
  expect(box.value).toBe("Hello");
  expect(box.labels?.[0]?.textContent).toContain("Message");
  box.value = "Hello, Rook";
  box.dispatchEvent(new Event("input", { bubbles: true }));
  flushSync();
  expect(draft).toBe("Hello, Rook");
  expect($("section[aria-label=Composer] button")).toBeNull();
});

test("everything is reachable by keyboard", () => {
  show({ sections: [testSection, otherSection] });
  // Only native controls, in document order: no click handlers on plain
  // elements and no tabindex that reorders or removes them.
  const controls = [...document.querySelectorAll("button, textarea")];
  expect(controls.map((c) => c.textContent || c.tagName)).toEqual([
    "Chat",
    "Test section",
    "Other section",
    "TEXTAREA",
  ]);
  expect(document.querySelectorAll("[tabindex]").length).toBe(0);
  expect(controls.every((c) => !(c as HTMLButtonElement).disabled)).toBe(true);
  for (const button of document.querySelectorAll("button")) expect(button.type).toBe("button");
});

test("a section that does not load says so and leaves the rest of the shell", async () => {
  const broken: Section = { id: "broken", label: "Broken", view: () => Promise.reject(new Error("gone")) };
  show({ sections: [broken], folder: { kind: "home" } });
  choose("Broken");
  await vi.waitFor(() => expect(content()?.querySelector("[role=alert]")?.textContent).toContain("gone"));
  expect(crumbs()).toEqual(["Broken"]);
  toggle().click();
  flushSync();
  expect(tray()?.querySelector("[data-folder-notice=home]")).not.toBeNull();
  expect(tray()?.querySelector("section[aria-label=Composer] textarea")).not.toBeNull();
});

test("a section that failed to load is tried again when opened again", async () => {
  let calls = 0;
  const flaky: Section = {
    id: "flaky",
    label: "Flaky",
    view: () => (++calls === 1 ? Promise.reject(new Error("once")) : viewOf("Test section view")()),
  };
  show({ sections: [flaky] });
  choose("Flaky");
  await vi.waitFor(() => expect(content()?.querySelector("[role=alert]")).not.toBeNull());
  choose("Chat");
  choose("Flaky");
  await vi.waitFor(() => expect(content()?.textContent).toContain("Test section view"));
  expect(calls).toBe(2);
});

test("try again loads a section that failed", async () => {
  let calls = 0;
  const flaky: Section = {
    id: "flaky",
    label: "Flaky",
    view: () => (++calls === 1 ? Promise.reject(new Error("once")) : viewOf("Test section view")()),
  };
  show({ sections: [flaky] });
  choose("Flaky");
  await vi.waitFor(() => expect(content()?.querySelector("[role=alert] button")).not.toBeNull());
  // Choosing the same section again changes nothing; the button is the way.
  choose("Flaky");
  expect(content()?.querySelector("[role=alert]")).not.toBeNull();
  (content()?.querySelector("[role=alert] button") as HTMLButtonElement).click();
  flushSync();
  await vi.waitFor(() => expect(content()?.textContent).toContain("Test section view"));
  expect(calls).toBe(2);
});

test("a location whose section is gone falls back to the session", () => {
  show({ sections: [testSection], location: { kind: "section", id: "removed" }, chat: text("Chat view") });
  expect(crumbs()).toEqual(["New session"]);
  expect(content()?.textContent).toContain("Chat view");
  expect(navButton("Chat")?.getAttribute("aria-current")).toBe("page");
});

test("try again keeps keyboard focus, on the current section", async () => {
  const broken: Section = { id: "broken", label: "Broken", view: () => Promise.reject(new Error("gone")) };
  show({ sections: [broken] });
  choose("Broken");
  await vi.waitFor(() => expect(content()?.querySelector("[role=alert] button")).not.toBeNull());
  const button = content()?.querySelector("[role=alert] button") as HTMLButtonElement;
  button.focus();
  button.click();
  flushSync();
  expect(document.activeElement).toBe(navButton("Broken"));
});

test("a section that does not load has the page's heading", async () => {
  const broken: Section = { id: "broken", label: "Broken", view: () => Promise.reject(new Error("gone")) };
  show({ sections: [broken] });
  choose("Broken");
  await vi.waitFor(() => expect(content()?.querySelector("h1")?.textContent).toContain("Broken did not load"));
});

test("the composer's hint describes the text box in both of its places", async () => {
  show({ sections: [testSection], composerHint: "Nothing is sent." });
  const described = () => {
    const id = $("section[aria-label=Composer] textarea")?.getAttribute("aria-describedby");
    return id ? document.getElementById(id)?.textContent : undefined;
  };
  expect(described()).toBe("Nothing is sent.");
  choose("Test section");
  await vi.waitFor(() => expect(content()?.textContent).toContain("Test section view"));
  expect(described()).toBe("Nothing is sent.");
});

test("without a hint the text box has no description", () => {
  show();
  expect($("section[aria-label=Composer] textarea")?.hasAttribute("aria-describedby")).toBe(false);
});

test("a section's icon does not change its name", () => {
  show({ sections: [{ ...testSection, icon: "storage" }] });
  expect(navButton("Test section")?.querySelector("svg[aria-hidden=true]")).not.toBeNull();
});

test("a reused id does not stop the shell", () => {
  show({ sections: [testSection, { ...otherSection, id: "test" }] });
  expect(navButton("Other section")).toBeDefined();
});
