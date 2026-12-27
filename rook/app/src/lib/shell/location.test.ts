// Tests for the breadcrumb, the folder notice and the section-list check.
import { expect, test } from "vitest";
import { breadcrumb, folderNotice, problems, sameLocation } from "./location";
import { sections, type Section } from "./navigation";
import { viewOf } from "./fixtures/view";

const view = viewOf("Doctor view");
const doctor: Section = { id: "doctor", label: "Doctor", view };

test("the navigation list has no problems", () => {
  expect(problems(sections)).toEqual([]);
});

test("a section list with a bad id, a reused id or an empty label has problems", () => {
  expect(
    problems([
      doctor,
      { id: "Doctor Two", label: "Two", view },
      { id: "doctor", label: "Again", view },
      { id: "blank", label: "  ", view },
    ]),
  ).toEqual([
    'section 2: id "Doctor Two" is not lowercase letters, digits and dashes',
    'section 3: id "doctor" is used twice',
    "section 4: label is empty",
  ]);
});

test("the breadcrumb of a section is its label", () => {
  expect(breadcrumb(doctor, null)).toEqual(["Doctor"]);
  expect(breadcrumb({ ...doctor, group: "This PC" }, null)).toEqual(["This PC", "Doctor"]);
});

test("the breadcrumb of a session starts with its folder", () => {
  expect(breadcrumb(undefined, { kind: "home" })).toEqual(["Home", "Chat"]);
  expect(breadcrumb(undefined, { kind: "project", path: "~/Documents/Projects/Moonseed/" })).toEqual([
    "Moonseed",
    "Chat",
  ]);
  expect(breadcrumb(undefined, null)).toEqual(["Chat"]);
});

test("a path with characters nobody would see has them written out", () => {
  const folder = { kind: "project", path: "/home/user/Documents/Projects/a\u202eb" } as const;
  expect(folderNotice(folder)).toContain("Projects/a\\u{202e}b");
  expect(breadcrumb(undefined, folder)).toEqual(["a\\u{202e}b", "Chat"]);
});

test("the folder notice says a Home session has broad access", () => {
  expect(folderNotice({ kind: "home" })).toBe("~/ · Home · Broad access");
  expect(folderNotice({ kind: "project", path: "~/Documents/Projects/Moonseed" })).toBe(
    "~/Documents/Projects/Moonseed · Project folder",
  );
  expect(folderNotice(null)).toBe("No session folder");
});

test("two locations are the same place only when kind and section match", () => {
  const session = { kind: "session" } as const;
  const one = { kind: "section", id: "one" } as const;
  expect(sameLocation(session, { kind: "session" })).toBe(true);
  expect(sameLocation(one, { kind: "section", id: "one" })).toBe(true);
  expect(sameLocation(one, { kind: "section", id: "two" })).toBe(false);
  expect(sameLocation(one, session)).toBe(false);
  expect(sameLocation(session, one)).toBe(false);
  // A chat's files are no item of the sidebar.
  const files = { kind: "files" as const, session: 1 };
  expect([sameLocation(files, session), sameLocation(files, one)]).toEqual([false, false]);
  expect(sameLocation(files, files)).toBe(true);
});

test("a chat in a worktree is named by its project and the worktree", () => {
  const folder = {
    kind: "project",
    path: "/home/user/Documents/Projects/.rook-worktrees/app/fix\u202e",
    worktree: { project: "app", name: "fix\u202e" },
  } as const;
  expect(folderNotice(folder)).toBe("app / fix\\u{202e} · Worktree");
  expect(breadcrumb(undefined, folder)).toEqual(["app / fix\\u{202e}", "Chat"]);
});
