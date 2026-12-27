// Component tests for the shell: each region, the sidebar and its groups, the
// chats' panel, the folder notice and the places later views fill.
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

test("a short window scrolls the pages and keeps the foot of the sidebar", () => {
  expect(styleRule("Sidebar.svelte", ".pages")).toContain("overflow-y: auto;");
});

afterEach(async () => {
  if (shell) await unmount(shell);
  shell = undefined;
  document.body.replaceChildren();
  vi.unstubAllGlobals();
});

function show(props: Record<string, unknown> = {}) {
  shell = mount(Shell, { target: document.body, props });
  flushSync();
}

const text = (html: string) => createRawSnippet(() => ({ render: () => `<p>${html}</p>` }));
const $ = <E extends HTMLElement = HTMLElement>(selector: string) => document.querySelector<E>(selector);
const all = (selector: string) => [...document.querySelectorAll<HTMLElement>(selector)];
const crumbs = () => all("nav[aria-label=Breadcrumb] li").map((li) => li.textContent);
// The page's content: a section's view, or else the conversation.
const content = () => $("main section.content");
const navButtons = () => all("nav[aria-label=Sections] button") as HTMLButtonElement[];
const navButton = (label: string) => navButtons().find((button) => button.textContent === label);
const navLabels = () => navButtons().map((button) => button.textContent);
const chatsPanel = () => $("[role=dialog]")?.parentElement;
const banner = () => $("[aria-label='Waiting for your permission']");

function choose(label: string) {
  const button = navButton(label);
  if (!button) throw new Error(`no section button "${label}"`);
  button.click();
  flushSync();
}

function press(key: string, at: EventTarget = document.activeElement ?? document.body, more: KeyboardEventInit = {}) {
  const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...more });
  at.dispatchEvent(event);
  flushSync();
  return event;
}

const settled = () => new Promise((done) => setTimeout(done));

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
  expect(crumbs()).toEqual(["Chat"]);
});

test("the sidebar has the design's order, with the pages of a group in its own list", () => {
  show();
  expect(navLabels()).toEqual(["Chat", "Editor", "Git", "This PC", "Systems", "Hub", "Notifications", "Settings"]);
});

test.each([
  ["This PC", ["Overview", "Apps", "Models", "Storage", "Security"]],
  ["Systems", ["Server", "Drives"]],
  ["Hub", ["Web apps"]],
  ["Settings", ["Appearance", "Editor look", "Accounts", "Team", "Memory"]],
])("%s opens its first page and its list, with a way back", async (group, pages) => {
  show();
  choose(group);
  await settled();
  flushSync();
  expect(crumbs()).toEqual([group, pages[0]!]);
  const back = $("button[aria-label='Back to all pages']");
  expect(back?.textContent?.trim()).toBe(group);
  const inGroup = navButtons()
    .filter((button) => button !== back)
    .map((button) => button.textContent);
  expect(inGroup).toEqual([...pages, "Notifications", "Settings"]);
  expect(document.activeElement).toBe(navButton(pages[0]!));

  back?.click();
  await settled();
  flushSync();
  expect(navButton("Chat")).toBeDefined();
  expect(document.activeElement).toBe(navButton(group));
  // The page stays; only the list changed.
  expect(crumbs()).toEqual([group, pages[0]]);
});

test("Escape in a group's list leads back", async () => {
  show();
  choose("Systems");
  await settled();
  expect(press("Escape").defaultPrevented).toBe(true);
  await settled();
  expect(document.activeElement).toBe(navButton("Systems"));
});

test("F finds a page, Enter opens the first one and Escape gives up", async () => {
  show();
  const find = () => $<HTMLInputElement>("input[aria-label='Find a page']") as HTMLInputElement;
  const type = (value: string) => {
    find().value = value;
    find().dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();
  };
  expect(press("f", document.body).defaultPrevented).toBe(true);
  await settled();
  expect(document.activeElement).toBe(find());
  type("mod");
  expect(navLabels()).toEqual(["Models"]);
  press("Enter");
  await settled();
  flushSync();
  expect(crumbs()).toEqual(["This PC", "Models"]);
  expect(find().value).toBe("");

  press("f", document.body);
  await settled();
  type("nothing like it");
  expect($("nav[aria-label=Sections] [role=status]")?.textContent).toBe("No page found");
  press("Escape");
  expect(find().value).toBe("");
});

test("F typed into a box is a letter, and with Ctrl it is not Find", () => {
  show();
  const box = $("textarea") as HTMLElement;
  box.focus();
  expect(press("f", box).defaultPrevented).toBe(false);
  expect(press("f", document.body, { ctrlKey: true }).defaultPrevented).toBe(false);
});

test("folded to icons, every line keeps its name", () => {
  show();
  $("button[aria-label='Collapse sidebar']")?.click();
  flushSync();
  expect($("aside")?.classList.contains("compact")).toBe(true);
  expect(navLabels()).toEqual(["Chat", "Editor", "Git", "This PC", "Systems", "Hub", "Notifications", "Settings"]);
  for (const button of navButtons()) expect(button.title).toBe(button.textContent);
  expect($("button[aria-label='Find a page']")).not.toBeNull();
  expect($("button[aria-label='Expand sidebar']")).not.toBeNull();
});

test("a window that becomes narrow folds the sidebar by itself", () => {
  show();
  expect($("aside")?.classList.contains("compact")).toBe(false);
  // What tokens.css sets in a narrow window; the test window loads no styles.
  document.documentElement.style.setProperty("--navigation-folds", "1");
  window.dispatchEvent(new Event("resize"));
  flushSync();
  expect($("aside")?.classList.contains("compact")).toBe(true);
  document.documentElement.style.removeProperty("--navigation-folds");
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
  expect(crumbs()).toEqual(["Chat"]);
  expect(content()?.textContent).toContain("The chat view");
});

test("one entry added to the navigation list adds a section", async () => {
  show({ sections: [...sections, testSection] });
  choose("Test section");
  await vi.waitFor(() => expect(content()?.textContent).toContain("Test section view"));
});

test("Server is not drawn like Models", () => {
  const iconOf = (id: string) => sections.find((section) => section.id === id)?.icon;
  expect(iconOf("server")).not.toBe(iconOf("models"));
});

test("the chat's parts are out of sight on another page, and its title heads its own", async () => {
  const home: SessionFolder = { kind: "home" };
  show({ sections: [testSection], folder: home, sessionTitle: "Fix sleep", heading: "Fix sleep" });
  expect($("footer[aria-label=Status] [data-folder-notice]")?.textContent).toBe("~/ · Home · Broad access");
  expect(crumbs()).toEqual(["Home", "Chat"]);
  expect($("main .pane h1")?.textContent).toBe("Fix sleep");
  choose("Test section");
  await vi.waitFor(() => expect(content()?.textContent).toContain("Test section view"));
  expect($("main .pane")?.classList.contains("hidden")).toBe(true);
});

test("shows a project session's folder", () => {
  show({ folder: { kind: "project", path: "~/Documents/Projects/Moonseed" } });
  expect($("[data-folder-notice=project]")?.textContent).toBe("~/Documents/Projects/Moonseed · Project folder");
  expect(crumbs()).toEqual(["Moonseed", "Chat"]);
});

test("puts each later view in its place", () => {
  show({
    sessions: text("Sessions and folder picker"),
    chat: text("Chat view"),
    approvals: text("Approval card"),
    composerTools: text("Model picker"),
    status: text("Local only"),
  });
  expect($("[role=dialog] section[aria-label=Sessions]")?.textContent).toContain("Sessions and folder picker");
  expect(content()?.textContent).toContain("Chat view");
  expect($("section[aria-label=Approvals]")?.textContent).toContain("Approval card");
  expect($("section[aria-label=Composer]")?.textContent).toContain("Model picker");
  expect($("footer[aria-label=Status]")?.textContent).toContain("Local only");
});

test("the chats' panel opens by its button, holds the rest still and closes by Escape", async () => {
  show({ sessions: text("Sessions and folder picker") });
  expect(chatsPanel()?.hidden).toBe(true);
  const opener = all("main header button").find((button) => button.textContent === "Sessions") as HTMLElement;
  opener.focus();
  opener.click();
  await settled();
  flushSync();
  expect(chatsPanel()?.hidden).toBe(false);
  expect($(".behind")?.hasAttribute("inert")).toBe(true);
  press("Escape", $("[role=dialog]") as HTMLElement);
  await settled();
  expect(chatsPanel()?.hidden).toBe(true);
  expect($(".behind")?.hasAttribute("inert")).toBe(false);
  expect(document.activeElement).toBe(opener);
});

test("a waiting card is said over every other page, and its button only shows the chat", async () => {
  show({ sections: [testSection], sessionTitle: "Fix sleep", waiting: true });
  // Its own page shows the card itself.
  expect(banner()).toBeNull();
  choose("Test section");
  expect(banner()?.textContent).toContain("Rook waits for your permission in “Fix sleep”.");
  expect(navButton("Chat")).toBeDefined();
  expect(all("[aria-label='Waiting for your permission'] button").map((b) => b.textContent)).toEqual([
    "Open the chat",
  ]);
  (banner()?.querySelector("button") as HTMLElement).click();
  await settled();
  flushSync();
  expect(crumbs()).toEqual(["Chat"]);
  expect(banner()).toBeNull();
  expect(document.activeElement).toBe($("textarea"));
});

test("a card waiting in another chat is said on the chat page too", () => {
  const open = vi.fn();
  show({ waitingElsewhere: { title: "Other chat", open } });
  expect(banner()?.textContent).toContain("in the chat “Other chat”");
  (banner()?.querySelector("button") as HTMLElement).click();
  expect(open).toHaveBeenCalledOnce();
});

test.each([
  ["an answer", { answering: true }, "answering", "Rook is answering."],
  ["a draft", { drafted: true }, "draft", "Text in the chat was not sent."],
  ["a card before an answer", { waiting: true, answering: true }, "waiting", "waits for your permission"],
])("Chat is marked for %s", (_, props, mark, says) => {
  show({ sections: [testSection], ...props });
  choose("Test section");
  const chat = navButton("Chat") as HTMLElement;
  expect(chat.dataset.mark).toBe(mark);
  expect(document.getElementById(chat.getAttribute("aria-describedby")!)?.textContent).toContain(says);
});

test("leaves out the regions of views that are not there yet", () => {
  show();
  expect($("section[aria-label=Sessions]")).toBeNull();
  expect($("section[aria-label=Approvals]")).toBeNull();
  expect(content()?.children.length).toBe(0);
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
  const controls = all("button, input, textarea") as HTMLButtonElement[];
  expect(controls.map((c) => c.getAttribute("aria-label") || c.textContent || c.tagName)).toEqual([
    "Collapse sidebar",
    "Find a page",
    "Chat",
    "Editor",
    "Test section",
    "Other section",
    "TEXTAREA",
  ]);
  expect(document.querySelectorAll("[tabindex]").length).toBe(0);
  expect(controls.every((c) => !c.disabled)).toBe(true);
  for (const button of document.querySelectorAll("button")) expect(button.type).toBe("button");
});

test("a section that does not load says so and leaves the rest of the shell", async () => {
  const broken: Section = { id: "broken", label: "Broken", view: () => Promise.reject(new Error("gone")) };
  show({ sections: [broken], folder: { kind: "home" } });
  choose("Broken");
  await vi.waitFor(() => expect(content()?.querySelector("[role=alert]")?.textContent).toContain("gone"));
  expect(crumbs()).toEqual(["Broken"]);
  choose("Chat");
  expect($("[data-folder-notice=home]")).not.toBeNull();
  expect($("section[aria-label=Composer] textarea")).not.toBeNull();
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
  expect(crumbs()).toEqual(["Chat"]);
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

test("the composer's hint describes the text box on and off its page", async () => {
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
