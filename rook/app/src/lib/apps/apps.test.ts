// Tests for the Apps page: every state of the plan, and that it offers no change.
import { mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, expect, test } from "vitest";
import { $, all, buttons, cleanUp, settle, show, textIn, use } from "../hub/fixtures/screen";
import { sections } from "../shell/navigation";
import Apps from "./Apps.svelte";

afterEach(cleanUp);

const app = (name: string, status: string, of = "user", reason: string | null = null) => ({
  package: name,
  class: of,
  source: status === "excluded" ? "excluded" : "repo",
  status,
  reason,
});
const report = (apps: unknown[]) => ({ kind: "report", data: { profile: "laptop", apps }, problems: [] });

async function open(answer: unknown) {
  const calls: string[] = [];
  mockIPC((command) => {
    calls.push(command);
    return answer;
  });
  show(Apps);
  await settle();
  return calls;
}

const page = () => textIn(document.body);
/** Each list under the headings that name it. */
const lists = () =>
  all("section").flatMap((section) =>
    all("ul", section).map((list) => [
      textIn(section.querySelector("h2")),
      textIn(document.getElementById(list.getAttribute("aria-labelledby") ?? "")),
      all("li", list).map(textIn),
    ]),
  );

test("Apps has its line in the sidebar", () => {
  expect(sections.find((section) => section.id === "apps")).toMatchObject({ label: "Apps", icon: "apps" });
});

test("the apps are grouped into yours and the system's, each by how it stands", async () => {
  const calls = await open(
    report([
      app("git", "present", "system"),
      app("firefox", "present"),
      app("gimp", "missing"),
      app("notion", "excluded", "user", "the web app is used"),
      app("vlc", "missing"),
    ]),
  );
  expect(lists()).toEqual([
    ["Apps you open", "Installed (1)", ["firefox"]],
    ["Apps you open", "Missing (2)", ["gimp", "vlc"]],
    ["Apps you open", "Left out on purpose (1)", ["notion the web app is used"]],
    ["System apps", "Installed (1)", ["git"]],
  ]);
  expect(page()).toContain("“laptop” profile");
  expect(page()).toContain("Installing from here isn't available yet.");
  expect(calls).toEqual(["zanmarchy_apps"]);
});

// A space in an id would split `aria-labelledby` into names that lead nowhere.
test("each list is named by a heading that is there", async () => {
  await open(report([app("firefox", "present"), app("old", "excluded", "system", "gone")]));
  const names = all("ul").map((list) =>
    (list.getAttribute("aria-labelledby") ?? "").split(" ").map((id) => textIn(document.getElementById(id))),
  );
  expect(names).toEqual([["Installed (1)"], ["Left out on purpose (1)"]]);
});

test("nothing offers to remove or install an app", async () => {
  await open(report([app("firefox", "present"), app("gimp", "missing"), app("old", "excluded", "system", "gone")]));
  expect(buttons()).toEqual(["Check again"]);
  expect(all("a, input, select, [role=button], [role=menuitem]")).toEqual([]);
  expect(page()).not.toMatch(/uninstall|remove|delete/i);
});

test("an empty list says so", async () => {
  await open(report([]));
  expect(page()).toContain("zanmarchy lists no apps for this profile.");
});

test.each([
  [{ kind: "missing" }, "zanmarchy was not found"],
  [{ kind: "unknown_schema", version: 7 }, "schema version 7"],
  [{ kind: "failed", why: "pacman -Qq failed" }, "pacman -Qq failed"],
])("it says why there is no list, and can ask again: %o", async (answer, words) => {
  const calls = await open(answer);
  expect(textIn($("[role=alert]"))).toContain(words);
  expect(lists()).toEqual([]);
  await use("Check again");
  expect(calls).toHaveLength(2);
});
