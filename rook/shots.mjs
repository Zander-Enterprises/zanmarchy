#!/usr/bin/env node
// Pictures of the built Rook frontend and of the handoff's first frame, at the
// design's window sizes, to compare them. Run it only as
//   tests/walled node rook/shots.mjs
// or with a word after it, such as git, for only the pictures whose name has it
// (npm ci in rook/app first). It opens no window: Chromium runs headless inside
// the wall, with no network or display, and the pictures land in
// rook/app/node_modules/.rook-shots, one of the wall's writable folders.
import { spawn, spawnSync } from "node:child_process";
import { createServer } from "node:http";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, extname, join, normalize } from "node:path";
import { fileURLToPath } from "node:url";

if (process.env.ZANMARCHY_WALLED !== "1" || existsSync("/dev/dri") || existsSync("/run/dbus/system_bus_socket")) {
  console.error("rook/shots.mjs: run it as tests/walled node rook/shots.mjs; nothing was started");
  process.exit(2);
}

// With a word, only the pictures whose name holds it are taken.
const only = process.argv[2] ?? "";

const rook = dirname(fileURLToPath(import.meta.url));
const app = join(rook, "app");
const out = join(app, "node_modules/.rook-shots");
const dist = join(out, "dist");
mkdirSync(out, { recursive: true });

/** Builds the app, or with `more` another page, into `to`. */
function build(to, ...more) {
  const words = ["build", ...more, "--outDir", to, "--emptyOutDir"];
  const { status } = spawnSync(join(app, "node_modules/.bin/vite"), words, { cwd: app, stdio: "inherit" });
  if (status !== 0) process.exit(1);
}
build(dist);

// The Git page's GitHub-only question, on a page of its own.
const question = join(out, "question");
mkdirSync(question, { recursive: true });
const asked = { id: "paper-planet", name: "paper-planet", to_confirm: "https://github.com/o/paper-planet" };
writeFileSync(join(question, "index.html"), '<!doctype html><body><script type="module" src="./main.js"></script></body>');
writeFileSync(
  join(question, "main.js"),
  `import { mount } from "svelte";
import ${JSON.stringify(join(app, "src/lib/tokens/index.css"))};
import { Frame } from ${JSON.stringify(join(app, "src/lib/git/frame/frame.svelte.ts"))};
import Question from ${JSON.stringify(join(app, "src/lib/git/frame/GitHubOnlyQuestion.svelte"))};
mount(Question, { target: document.body, props: { frame: new Frame(), repository: ${JSON.stringify(asked)}, onanswer() {} } });
`,
);
build(join(dist, "question"), question, "--config", "vite.config.ts", "--base", "/question/");

// The app is served with the policy it ships with, so anything the policy
// would block in the real window is missing here too.
const { app: config } = JSON.parse(readFileSync(join(app, "src-tauri/tauri.conf.json"), "utf8"));
// Stands in for Tauri: answers app_version and opens a short conversation, or
// fails like a dead backend.
// Asked a minute ago, so that a running answer's clock reads like one.
const message = { state: "complete", engine: null, model: null, problem: null, created_ms: Date.now() - 65_000 };
const answer = { ...message, role: "assistant", engine: "opencode", model: "qwen3.5:4b-q4_K_M" };
const view = {
  session: 1,
  seq: 0,
  folder: { kind: "home", path: "/home/user", missing: false },
  messages: [
    { ...message, id: 1, role: "user", text: "How do I list files?" },
    { ...answer, id: 2, text: "Like this:\n```sh\nls -l\n```\nIt shows one file on each line." },
    { ...message, id: 3, role: "user", text: "And the hidden ones?" },
    { ...answer, id: 4, state: "stopped", text: "Add" },
  ],
  card: null,
  refused: [],
  mode: "ask_always",
  can_read_unasked: false,
  unasked: {},
  changed: {},
  pinned_model: null,
  chosen_model: null,
};
const installed = ["qwen3.5:4b-q4_K_M", "gemma:12b", "a-long-model-name:30b-instruct-q4_K_M"].map((name) => ({
  name,
  engine: "opencode",
  place: "this_pc",
}));
const running = [...view.messages.slice(0, 3), { ...answer, id: 4, state: "running", model: null, text: "Add" }];
const missing = { ...view, folder: { kind: "project", path: "/home/user/Documents/Projects/gone", missing: true } };
/** A running answer that waits at a card to read one file. */
function asking(named, path, also = []) {
  const files = [{ path, kind: "file" }];
  const card = { number: 1, tool: "read", action: "read", input: { path: named }, files, also, can_allow: true };
  return { ...view, messages: running, card };
}
/** A project's chat that reads without asking, with a long list of what it read. */
function reading() {
  const folder = { kind: "project", path: "/home/user/Documents/Projects/app", missing: false };
  const read = (path, kind = "file", action = "read") => ({ path: `${folder.path}/${path}`, kind, action });
  const pages = Array.from({ length: 12 }, (_, at) => read(`src/page-${at + 1}.md`));
  const files = [
    read(`${"a-long-folder-name/".repeat(8)}notes.txt`),
    read("src", "folder"),
    read("src/gone.txt", "missing"),
    read("docs", "folder", "search"),
    ...pages,
  ];
  return { ...view, folder, mode: "read_in_folder", can_read_unasked: true, unasked: { 2: files } };
}
/** A running answer that waits at a card for a change to one of a project's files. */
function changing(name, texts, more = {}) {
  const folder = { kind: "project", path: "/home/user/Documents/Projects/app", missing: false };
  const form = { bom: false, ending: "unix", final_newline: true };
  let [old, now] = [0, 0];
  const lines = texts.map((text) => {
    const kind = { "+": "added", "-": "removed" }[text[0]] ?? "context";
    if (kind !== "added") old++;
    if (kind !== "removed") now++;
    const numbers = { old: kind === "added" ? null : old, new: kind === "removed" ? null : now };
    return { kind, ...numbers, text: text.slice(1), windows_ending: false, no_newline: false };
  });
  const added = lines.filter((line) => line.kind === "added").length;
  const removed = lines.filter((line) => line.kind === "removed").length;
  const hunks = [{ old_start: 1, old_lines: old, new_start: 1, new_lines: now, lines, cut: false }];
  const kept = { windows_endings: false, start_mark: false };
  const change = { added, removed, before: form, after: form, kept, starts_programs: false, hunks, ...more };
  const files = [{ path: `${folder.path}/${name}`, kind: change.before ? "file" : "missing" }];
  const can_allow = change.before === null || change.added + change.removed > 0;
  const card = { number: 1, tool: "write", action: "write", input: null, files, also: [], change, can_allow };
  return { ...view, folder, messages: running, card };
}
/** A finished chat whose answers list the files they changed, or tried to. */
function changed() {
  const folder = { kind: "project", path: "/home/user/Documents/Projects/app", missing: false };
  const file = (id, name, state, note = null) => ({ id, path: `${folder.path}/${name}`, added: 3, removed: 1, state, note });
  const unsure = 'Rook can\'t tell whether "src/orbit.ts" was written. Read the file to see what it holds now.';
  const files = [
    file(1, "src/tides.ts", "written"),
    file(2, `${"a-long-folder-name/".repeat(8)}harbour.ts`, "not_written", 'Rook did not write "harbour.ts": Another program made something there first. The file was not changed.'),
    file(3, "src/orbit.ts", "unknown", unsure),
    file(4, "src/p\u0430y.py", "not_written"),
  ];
  return { ...view, folder, changed: { 2: files } };
}
/** The same card for a change whose lines Rook can't show. */
function unshown(name, why_unshown, is_impossible) {
  const { card, ...rest } = changing(name, []);
  return { ...rest, card: { ...card, change: { why_unshown, is_impossible }, can_allow: false } };
}
const tides = [
  " export function tide(moon: Moon, hour: number): number {",
  "-  return moon.pull * Math.sin(hour / 6);",
  "+  const turn = (hour / 6.21) * Math.PI;",
  "+  return moon.pull * Math.sin(turn);",
  " }",
];
// The page's address picks one: "/?streaming".
const views = {
  "": view,
  "?change": changing("src/tides.ts", tides),
  "?change-long": changing("src/harbours.ts", Array.from({ length: 640 }, (_, at) => `+export const harbour${at} = ${at};`)),
  // A new file that can start programs, with what the lines don't show.
  "?change-warning": changing("Makefile", ["+all:", "+\t./count-tides.sh"], {
    before: null,
    after: { bom: true, ending: "windows", final_newline: false },
    starts_programs: true,
  }),
  // The same with more lines than their box holds.
  "?change-warning-long": changing("Makefile", Array.from({ length: 40 }, (_, step) => `+\t./step-${step + 1}.sh`), {
    before: null,
    starts_programs: true,
  }),
  // Characters that can't be seen, text that only reads like one, and blanks at line ends.
  "?change-hidden": changing("notes.txt", [
    "+a real mark: in\u202egnp.txt and a zero\u200bwidth space",
    "+only its text: in\\u{202e}gnp.txt and a zero\\u{200b}width space",
    "+two spaces at the end  ",
    "+a tab at the end\t",
    "+spaces that aren't one: if\u00a0(ready) wide\u3000gap and a blank\u2800pattern, a lone\rreturn",
    "+right to left: move(\u05d0\u05d1, \u05d2\u05d3); // \u0661\u0662 then \u0627\u0644\u0639",
    " an unchanged line",
  ]),
  // Letters that pass for others, text in one other alphabet, and tabs beside spaces.
  "?change-lookalike": changing("src/pay.py", [
    '+host = "p\u0430ypal.com"  # one Cyrillic letter',
    "+\u0394t = \uff11 * 5  # a Greek letter as a unit, a full-width digit",
    '+label = "\u041e\u043f\u043b\u0430\u0442\u0430"  # all one alphabet',
    "+\uff52\uff55\uff4e(\ud835\udc1a)  # full width, mathematical",
    "+def pay(order):",
    "+\tif order:",
    "+\t\treturn\ttotal(order)",
    "+        return None  # spaces",
    '+print("\u0418\u0442\u043e\u0433:\\n\u0421\u0443\u043c\u043c\u0430")',
  ]),
  // A file whose name holds a Cyrillic letter, and one whose name starts right to left.
  "?change-name": changing("src/p\u0430y.py", ["+total = 1"]),
  "?change-rtl-name": changing("\u05d0.txt.sh", ["+echo hi"]),
  "?change-blank-name": changing("src /pay.py ", ["+total = 1"]),
  // A file with Windows line breaks, which the engine left out and Rook kept.
  "?change-crlf": changing("notes.txt", ["-moon", "+Moon"], {
    before: { bom: false, ending: "windows", final_newline: true },
    after: { bom: false, ending: "windows", final_newline: true },
    kept: { windows_endings: true, start_mark: false },
  }),
  // The same with its start mark kept too, which is in the first line.
  "?change-mark": changing("notes.txt", [" \ufeffmoon", "-tide", "+Tide"], {
    before: { bom: true, ending: "windows", final_newline: true },
    after: { bom: true, ending: "windows", final_newline: true },
    kept: { windows_endings: true, start_mark: true },
  }),
  // A start mark that the engine's text brings, which the file didn't have.
  "?change-mark-added": changing("notes.txt", ["-moon", "+\ufeffmoon"], {
    after: { bom: true, ending: "unix", final_newline: true },
  }),
  // A second command pushed far to the right, and the same run of blanks with nothing after it.
  "?change-gap": changing("run.sh", [`+echo ok${" ".repeat(100_000)}; second command`, `+echo ok${" ".repeat(100_000)}`]),
  // The text the file holds already, in a chat that asks before each read.
  "?change-same": changing("notes.txt", [], { hunks: [] }),
  // The longest of the reasons a card gives for showing no lines.
  "?change-unshown": unshown(
    "notes.txt",
    'the lines of this change to "notes.txt" hold more than 30,000 separate groups of tabs or of right-to-left letters, more than Rook can draw without freezing.',
  ),
  // The longest of the fixed reasons why Rook could never make a change.
  "?change-impossible": unshown(
    "notes.txt",
    "It is on a kind of drive that Rook can't change files on safely, such as a Windows drive or a network folder.",
    true,
  ),
  "?changed": changed(),
  "?streaming": { ...view, messages: running },
  "?reading": reading(),
  // A card in such a chat, which says why this read asks.
  "?reading-card": { ...reading(), messages: running, card: asking(".env", "/home/user/Documents/Projects/app/.env").card },
  "?permission": asking("notes.txt", "/home/user/notes.txt"),
  "?permission-long": asking(`${"a-long-folder-name/".repeat(12)}notes.txt`, `/home/user/${"a-long-folder-name/".repeat(12)}notes.txt`),
  // A line break and two direction marks, in the path and in the input.
  "?permission-hidden": asking("in\n\u202egnp.txt", "/home/user/in\n\u202egnp\u202c.txt"),
  // A project's session, and a read outside it, which was refused without a card.
  "?refused-outside": {
    ...view,
    messages: running,
    folder: { kind: "project", path: "/home/user/Documents/Projects/app", missing: false },
    refused: [{ tool: "read", why: `"../site/notes.txt" is outside this chat's folder, so Rook refuses it without asking. Only files in that folder can be read. If it is already in that folder, name it by its path inside it. If it holds no password, key, token or other sign-in, you can put a copy of it there.` }],
  },
  // Folders named in right-to-left letters, and files the read brings with it.
  "?permission-brought": asking("מסמכים/פרטי/notes.txt", "/home/user/מסמכים/פרטי/notes.txt", [
    "/home/user/מסמכים/AGENTS.md",
    "/home/user/מסמכים/פרטי/AGENTS.md",
  ]),
  "?ask": view,
  "?missing": missing,
  "?missing-ask": missing,
  "?long": { ...view, messages: Array.from({ length: 240 }, (_, at) => ({ ...view.messages[at % 2], id: at + 1 })) },
};
const projects = "/home/user/Documents/Projects";
// Each was last used a day before the one listed above it.
const listed = (session, title, folder, doing = "nothing") => {
  const used_ms = Date.now() - (session - 1) * 24 * 60 * 60 * 1000;
  return { session, title, folder, doing, used_ms };
};
const sessions = [
  listed(1, "How do I list files?", view.folder),
  listed(2, "Why does the build of the settings window fail?", { ...view.folder, kind: "project", path: `${projects}/app` }, "answering"),
  listed(3, "", view.folder),
  listed(4, "Rename the module", missing.folder),
];
// The Storage page: the design's figures, and a scan with gaps and tiny parts.
const measured = (sizes, more = []) => ({
  parts: Object.entries(sizes).map(([kind, gib]) => ({ kind, bytes: gib * 1024 ** 3, at_least: more.includes(kind) })),
  stopped: more.length > 0,
  unread: more.length > 0,
});
const scans = {
  "": measured({ models: 96, media: 64, projects: 40, caches: 30, documents: 18, downloads: 10 }),
  "?disk-part": measured({ models: 96, media: 0, projects: 3, caches: 30, documents: 0.2, downloads: 0.01 }, ["media", "caches"]),
};
// The Git page: "/?git" is well, "/?git-unreached" has never reached Forgejo, and
// in "/?git-origin" only a name ties a clone of GitHub to Forgejo. The texts are
// those of src-tauri/src/git/rule.rs.
const no = (reason, more = {}) => ({ listed: true, remote: null, access: "no_network", reason, ...more });
const nowhere = no("This repository is on neither Forgejo nor GitHub, and Rook pushes only to those.");
const noGitHub = no("This copy has no GitHub remote.");
const repository = (name, kind, forgejo, github, more = {}) => ({
  ...{ id: name, name, path: `${projects}/${name}`, kind, forgejo, github },
  origin_warning: null,
  to_confirm: null,
  ...more,
});
const promoted = no("This repository is on Forgejo, and GitHub is only updated from there with `promote`.", {
  remote: "github",
  access: "read_only",
});
const repositories = [
  repository("moonseed", "forgejo_first", no(null, { remote: "origin", access: "write" }), promoted),
  repository("night-orchard", "this_pc", nowhere, nowhere),
  repository(
    "paper-planet",
    "github_only",
    no("This repository is not on Forgejo.", { listed: false }),
    no("Confirm once that this repository is on GitHub only and has no copy on Forgejo.", {
      remote: "origin",
      access: "asks_first",
    }),
    { to_confirm: asked.to_confirm },
  ),
];
// Before Forgejo's first answer Rook knows no Forgejo remote either.
const readOnly = (remote) => no(null, { remote, access: "read_only" });
const unreached = [
  repository("moonseed", "unknown", no(null), readOnly("github")),
  repository("night-orchard", "unknown", no(null), noGitHub),
  repository("paper-planet", "unknown", no(null), readOnly("origin")),
];
const byName =
  "Forgejo has a repository with the name of this folder or of the repository in a remote's address, and GitHub is only updated from there with `promote`. If that is another repository, rename what has its name: this folder, or the repository on its host and then the address in its remote. Only if it is this repository: To make `origin` Forgejo, run these in a terminal in this repository: `git remote rename origin github`, `git remote set-url --push github DISABLED`, `git remote add origin <its address on Forgejo>` and `git fetch origin`. If it already has a `github` remote, run `git remote set-url origin <its address on Forgejo>` in place of the rename and the add.";
const fromGitHub = repository(
  "moonseed",
  "forgejo_first",
  no("This copy has no Forgejo remote."),
  no(byName, { remote: "origin", access: "read_only" }),
  { origin_warning: byName },
);
const last = { host: "forgejo", repository: "moonseed" };
const git = {
  "?git": { repositories, forgejo: { reached: true, problem: null }, last },
  "?git-unreached": {
    repositories: unreached,
    forgejo: { reached: false, problem: { kind: "no_answer", why: "Forgejo did not answer: it took too long" } },
    last,
  },
  "?git-origin": { repositories: [fromGitHub], forgejo: { reached: true, problem: null }, last },
};
// The same page with other changes: see `looks`.
for (const state of ["?git-conflict", "?git-elsewhere", "?git-many"]) git[state] = git["?git"];
// And with other next steps: see `syncs`.
const otherSteps = ["?git-behind", "?git-both", "?git-diverged", "?git-empty", "?git-pushing", "?git-unfinished"];
for (const state of otherSteps) git[state] = git["?git"];
// Forgejo answered before, but not now. The owner has confirmed that paper-planet is only on GitHub.
const silent = "Forgejo did not answer: it took too long";
const unsure = `Rook cannot tell whether Forgejo has a copy of this repository (${silent})`;
git["?git-unchecked"] = {
  repositories: [
    repositories[0],
    repository("night-orchard", "unknown", no(unsure), no(unsure)),
    repository("paper-planet", "unknown", no(unsure), no(unsure, { remote: "origin", access: "read_only" })),
  ],
  forgejo: { reached: true, problem: { kind: "no_answer", why: silent } },
  last: { host: "github", repository: "paper-planet" },
};
for (const state of Object.keys(git)) views[state] = view;
for (const state of ["?disk-part", "?disk-slow", "?disk-failed"]) views[state] = view;
// Its Changes view: files in every state, and the two sides of some of them.
const named = (shown) => ({ shown, id: shown });
const change = (name, staged, unstaged, more = {}) => ({
  path: named(name),
  from: null,
  staged,
  unstaged,
  conflict: null,
  submodule: false,
  ...more,
});
const person = { name: "Robin Example", email: "robin@example.com" };
const changesLook = {
  number: 1,
  status: {
    branch: named("main"),
    commit: "c0ffee",
    upstream: null,
    operation: null,
    total: 5,
    changes: [
      change("README.md", "modified", null),
      change("assets/moon.bin", null, "modified"),
      change("src/orbit.ts", "modified", "modified"),
      change("src/tides.ts", "renamed", null, { from: named("src/waves.ts") }),
      change("src/very/long/folder/names/that/go/on/and/on/until/they/no/longer/fit/in/one/line/crater.ts", null, "untracked"),
    ],
  },
  to_commit: { branch: named("main"), commit: "c0ffee", files: 4, author: person, committer: person, staged: "1" },
  refused: null,
  on_default_branch: true,
};
// With a file in conflict, the backend lets nothing be committed.
const conflictLook = {
  ...changesLook,
  status: {
    ...changesLook.status,
    operation: "merge",
    total: 6,
    changes: [...changesLook.status.changes, change("notes/ideas.txt", null, null, { conflict: "both_modified" })],
  },
  to_commit: null,
  refused: "A merge is half finished here: finish or stop it first.",
};
// More files than are shown at first, 5 of them with "docs" in their name.
const manyChanges = Array.from({ length: 300 }, (_, at) => change(`${at < 5 ? "docs" : "src"}/page-${at}.md`, null, "modified"));
const manyLook = {
  ...changesLook,
  status: { ...changesLook.status, total: manyChanges.length, changes: manyChanges },
  to_commit: { ...changesLook.to_commit, files: 0 },
};
/** What each look of a state gets. Its last one is for all that follow. */
const looks = {
  "?git-many": [manyLook],
  "?git": [changesLook],
  "?git-conflict": [conflictLook],
  "?git-elsewhere": [changesLook, { ...changesLook, number: 2, to_commit: { ...changesLook.to_commit, staged: "2" } }],
  // Nothing has changed.
  "?git-clean": [
    {
      ...changesLook,
      status: { ...changesLook.status, total: 0, changes: [] },
      to_commit: { ...changesLook.to_commit, files: 0 },
      last: undefined,
    },
  ],
};
git["?git-clean"] = git["?git"];
views["?git-clean"] = view;

// The last commit under the commit box, with the words of `git/commit/last.rs`.
const lastCommit = {
  commit: "c0ffee1234567890",
  branch: named("main"),
  title: "Count the tides twice a day",
  description: "The harbour's table has two high waters.",
  off: null,
  amend_off: null,
  way_back:
    "To get the old commit back, run this in a terminal with main checked out, before you commit again:\ngit reset --soft c0ffee1234567890",
};
const earlierCommit = { ...lastCommit, commit: "beef001234567890", title: "Read the harbour's table", description: "" };
// Three staged files, as the list above it shows.
const threeStaged = { ...changesLook, to_commit: { ...changesLook.to_commit, files: 3 } };
const withLast = (more) => ({ ...threeStaged, last: { ...lastCommit, ...more } });
looks["?git-last"] = [withLast()];
const isPushed =
  "origin/main has the last commit, so it is on a server, or came from one. Rook leaves it as it is: changed here and unchanged there, the two histories would no longer fit. To change something, make a new commit.";
looks["?git-last-pushed"] = [withLast({ off: isPushed, amend_off: isPushed })];
looks["?git-last-old"] = [
  withLast({
    amend_off:
      "Amending needs Git 2.54 or newer, and this is Git 2.53.0: an older one can't be told to replace only the commit you saw. Update Git, or amend in a terminal.",
  }),
];
looks["?git-last-undone"] = [withLast(), { ...threeStaged, number: 2, last: earlierCommit }];
const namedCommit = "the commit “Count the tides twice a day” (c0ffee1234) on main";
const lastReplies = {
  git_amend_ask: {
    description: `Replace ${namedCommit} with a new one.\nWhat is staged is added to it. It keeps who wrote it, and when.\n${lastCommit.way_back}`,
    token: "1",
  },
  git_undo_ask: {
    description: `Undo ${namedCommit}, and go back to the commit before it.\nYour files stay as they are, and what the commit changed stays staged, and so does what you staged after it. If a file is in both, your newer staged version is kept.\n${lastCommit.way_back}`,
    token: "1",
  },
  git_undo: null,
};
const amendFailure = {
  kind: "other",
  message: `The commit was not amended: a hook or Git stopped it, and the old commit is as it was. Your new message is kept. Fix what is said below, stage it, and press Amend commit again.
src/orbit.ts:5: TIDE is not used
1 problem found
`,
};
/** A part of a diff from texts such as "+new", "-old" and " same". */
const part = (start, texts) => {
  let [old, now] = [start - 1, start - 1];
  const lines = texts.map((text) => {
    const kind = { "+": "added", "-": "removed" }[text[0]] ?? "context";
    if (kind !== "added") old++;
    if (kind !== "removed") now++;
    const numbers = { old: kind === "added" ? null : old, new: kind === "removed" ? null : now };
    return { kind, ...numbers, text: text.slice(1), windows_ending: false, no_newline: false };
  });
  return { old_start: start, old_lines: old - start + 1, new_start: start, new_lines: now - start + 1, lines, cut: false };
};
const side = (name, area, content, no_lines = null) => ({
  path: named(name),
  from: null,
  area,
  old_mode: "100644",
  new_mode: "100644",
  content,
  no_file: null,
  no_lines,
});
const text = (...hunks) => ({ kind: "text", hunks, cut: false });
const orbit = [
  part(3, [
    " export function orbit(moon: Moon): Path {",
    "-  const speed = moon.speed;",
    "+  const speed = moon.speed * TIDE;",
    "+  if (speed === 0) return [];",
    "   return pathOf(moon, speed);",
    " }",
  ]),
  part(40, [" // The far side", "-// is dark.", `+// ${"is only dark half of the time, ".repeat(6)}as the near side is.`]),
];
const changedFiles = {
  "src/orbit.ts": {
    unstaged: side("src/orbit.ts", "unstaged", text(...orbit)),
    staged: side("src/orbit.ts", "staged", text(part(1, ['+import { TIDE } from "./tides";', " "]))),
  },
  "assets/moon.bin": {
    unstaged: side("assets/moon.bin", "unstaged", { kind: "binary", old: 2048, new: 4096 }, "This change has no lines to choose from."),
    staged: null,
  },
};
// Its History view: a merge, commits that are not pushed, and older pages.
const commitAt = (at, more = {}) => ({
  ...{ id: String(at).padStart(40, "c0ffee"), parents: ["b"], author: person, time: 1_700_000_000 - at * 5000 },
  ...{ marks: [], is_cut_off: false, title: `Moves the moon by ${at + 1} degrees`, not_pushed: false },
  ...more,
});
const here = [{ kind: "head" }, { kind: "local", name: named("main") }];
const there = [{ kind: "remote", name: named("origin/main") }, { kind: "tag", name: named("v0.3.0") }];
const history = {
  number: 1,
  branch: named("main"),
  commits: Array.from({ length: 100 }, (_, at) => commitAt(at)),
  more: true,
  not_pushed: { against: { kind: "branches", has_this: true }, count: 2, more: false },
};
history.commits.splice(
  0,
  3,
  commitAt(0, { title: "Merge branch 'tides'", parents: ["a", "b"], marks: here, not_pushed: true }),
  commitAt(1, { title: `Counts the tide ${"and the one after it ".repeat(8)}`, not_pushed: true }),
  commitAt(2, { marks: there }),
);
const histories = { "?git": history, "?git-empty": { ...history, commits: [], more: false, not_pushed: null } };
const committedFiles = [
  { path: named("src/orbit.ts"), from: null, kind: "modified", submodule: false },
  { path: named("src/tides.ts"), from: named("src/waves.ts"), kind: "renamed", submodule: false },
];
// Stashes on the Changes view, and the question before a discard.
const stashReplies = {
  git_stash_list: [
    { commit: "a1", title: "On main: half a tide table", time: fetchedStash(0) },
    { commit: "b2", title: `On tides: ${"a long name that goes on ".repeat(5)}`, time: fetchedStash(1) },
  ],
  git_stash_contents: {
    changed: { entry: { id: "a1" }, files: committedFiles, total: 2 },
    new: { entry: { id: "a2" }, files: [{ path: named("notes/ideas.txt"), from: null, kind: "added", submodule: false }], total: 1 },
  },
  git_stash_ask_delete: {
    description:
      "Delete the stash On main: half a tide table? The changes in it are then gone from the list. Until Git cleans up, this brings it back: git stash store -m 'On main: half a tide table' c0ffee1234567890c0ffee1234567890c0ffee12",
    token: "1",
    lost: 0,
  },
  git_changes_discard_ask: {
    description:
      "Discard these changes?\nsrc/orbit.ts: all unstaged changes\n\nRook first puts a copy of each file, as it is now, in the Trash. If a file holds a password or another secret, so does the copy, until you empty the Trash.",
    token: "1",
    files: [{ path: named("src/orbit.ts"), never_in_git: false, goes: false }],
    lines: 6,
  },
};
function fetchedStash(days) {
  return 1767000000 - days * 86_400;
}
const refusal = {
  kind: "other",
  message: "This file has changed since it was shown, so nothing was done: look at it again.",
};
const hookFailure = {
  kind: "other",
  message: `The commit was not made: a hook or Git stopped it. A hook is a program, often a check, that this repository runs at every commit. Your message is kept. Fix what is said below, stage it again, and commit.
Checking 4 files…
src/orbit.ts:5: TIDE is not used
src/tides.ts:12: a line is longer than 100 characters
2 problems found
`,
};
// The branch menu and the sync control. In "/?git-diverged" the server has refused
// a push, in "/?git-both" not yet, and in "/?git-pushing" one runs. A pull and a
// switch are refused, and in "/?git-unchecked" Forgejo can't be asked before a pull.
for (const state of [...otherSteps, "?git-unchecked"]) looks[state] = looks["?git"];
const fetched = 1767000000;
const syncLook = (step, more = {}) => ({
  ...{ branch: named("main"), commit: "c0ffee", step, theirs: null },
  ...{ asks_first: false, last_fetch: fetched, force: null, running: null },
  promote: {
    branch: named("main"),
    is_fetched: true,
    between: { only_forgejo: 4, only_github: 0 },
    forgejo_fetch: fetched,
    github_fetch: fetched,
    command: "~/apps/promote/promote moonseed",
  },
  ...more,
});
const bothSides = { kind: "both_sides", here: 1, there: 2, no_push: null };
const onTides = { branch: named("tides"), theirs: named("origin/tides"), promote: null };
const unfinished = syncLook({ kind: "unfinished", operation: "merge" });
const syncs = {
  "?git": syncLook({ kind: "push", commits: 2 }),
  "?git-conflict": unfinished,
  "?git-empty": syncLook({ kind: "no_commits" }, { commit: null }),
  "?git-behind": syncLook({ kind: "pull", commits: 3 }),
  "?git-both": syncLook(bothSides, onTides),
  "?git-diverged": syncLook(bothSides, { ...onTides, force: { never: null } }),
  "?git-pushing": syncLook({ kind: "push", commits: 2 }, { running: { host: "forgejo", doing: "push", can_stop: true } }),
  "?git-unchecked": syncLook({ kind: "pull", commits: 1 }, { promote: null }),
  "?git-unfinished": unfinished,
};
const gitHubSync = syncLook({ kind: "not_allowed", reason: promoted.reason });
const branch = (name, more = {}) => ({
  ...{ name: named(name), is_remote: false, is_current: false, is_default: false, commit: "c0ffee" },
  ...{ title: "Counts the moons", time: fetched, upstream: null, open_in: null, points_to: null },
  ...more,
});
const branches = {
  branches: [
    branch("main", {
      is_current: true,
      is_default: true,
      upstream: { name: named("origin/main"), standing: { known: { ahead: 2, behind: 0 } } },
    }),
    branch("tides", { upstream: { name: named("origin/tides"), standing: "gone" } }),
    branch("origin/main", { is_remote: true }),
    branch("origin/craters", { is_remote: true }),
  ],
  more: false,
};
const forceQuestion = {
  description:
    "Replace the branch tides on \"origin\" with the one here? The server's branch then loses 2 commit(s) that are not here. The server's branch is now at c0ffee. Others who work on it keep what they have, but have to bring it onto the new branch by hand. To keep those commits here, first run this in a terminal: git branch 'a-new-name' c0ffee",
  token: "1",
  lost: 2,
};
const inTheWay = {
  kind: "local_changes",
  message:
    "The other branch has other content for files that are changed here, so nothing was done. Commit your changes first, but not files that are left from a switch that ended in the middle:\nREADME.md\nsrc/orbit.ts",
};
const notPulled = {
  kind: "local_changes",
  message:
    "The new commits change files that are also changed here, so nothing was done. The pull can wait, and your changes stay as they are. If you commit them first, both sides have new commits, which then have to be merged. Don't commit files that are left from a pull that ended in the middle:\nREADME.md\nsrc/orbit.ts",
};
const pullQuestion = {
  description:
    "Forgejo gave no answer. Rook therefore can't check whether this repository is there too. If it is, pull it from Forgejo once that answers again: GitHub may have older commits. A pull sends nothing to any server. It only adds GitHub's new commits on main to your branch and files.",
  token: "1",
  lost: 0,
};
// The merge view (G18): "/?git-unfinished" has a merge under way, and in "/?git-merge"
// main and the server's main both have new commits.
git["?git-merge"] = git["?git"];
looks["?git-merge"] = looks["?git"];
syncs["?git-merge"] = syncLook(bothSides, { theirs: named("origin/main"), promote: null });
const sideOf = (name, commit) => ({ branch: named(name), commit });
const mergeQuestion = (description) => ({ description, token: "1", lost: 0 });
const inConflict = (path, conflict, in_theirs) => ({ path: named(path), conflict, in_ours: true, in_theirs, submodule: false });
const unfinishedMerge = {
  ...{ ours: sideOf("main", "c0ffee1234567890"), theirs: sideOf("tides", "7ab5eed012345678"), by_rook: false, more: false },
  files: [inConflict("src/orbit.ts", "both_modified", true), inConflict("notes/craters.md", "deleted_by_them", false)],
  message: "Merge branch 'tides'",
};
const merges = {
  git_merge_state: { now: "nothing", finish: null, refused: null },
  git_merge_look: {
    ...{ number: 1, into: named("main"), from_shown: "origin/main", commits: 2, is_default: true },
    outcome: { conflicts: [named("src/orbit.ts")] },
    incoming: {
      commits: [
        { id: "a1", title: "Counts the tide twice a day", author: { name: "Robin Example", email: "robin@example.com" } },
        { id: "b2", title: "Names the craters", author: { name: "Robin Example", email: "robin@example.com" } },
      ],
      more: false,
    },
  },
  git_merge_ask: mergeQuestion(
    "Merge origin/main into main? main is the default branch, or may be it. This brings in the server's new commits. This merge stays on this PC until you push.",
  ),
  git_merge_ask_finish: mergeQuestion(
    "Finish the merge of tides into main? main is the default branch, or may be it, and Rook did not begin this merge. Others build on that one. The usual way is a pull request: abort this merge, push tides and open one, so that the change can be looked at and checked first. The merge stays on this PC until you push.",
  ),
  git_merge_ask_keep: {
    goes: false,
    question: mergeQuestion(
      "Keep only the version of tides for src/orbit.ts? The file becomes exactly as on tides. What main did to it, and anything you edited in it since, is left out of the merge. The file as it is now goes to the Trash first.",
    ),
  },
  git_merge_ask_abort: mergeQuestion(
    "Abort the merge of tides into main? Rook can't tell which changes are yours. Every file that the merge changed or that is staged goes back to the last commit. These go to the Trash first, as they are now:\nsrc/orbit.ts",
  ),
};
// More states of the merge view: ready to finish, a half-finished rebase, and a long branch name.
const longName = "tides/count_every_harbour_of_the_north_coast_twice_a_day_for_a_year";
const mergeStates = {
  "?git-unfinished": { now: { merging: unfinishedMerge }, finish: null, refused: null },
  "?git-finish": { now: { merging: { ...unfinishedMerge, files: [] } }, finish: 1, refused: null },
  "?git-rebase": { now: { other: "rebase" }, finish: null, refused: null },
  "?git-long-unfinished": {
    now: { merging: { ...unfinishedMerge, theirs: sideOf(longName, "7ab5eed012345678") } },
    finish: null,
    refused: null,
  },
};
for (const state of ["?git-finish", "?git-rebase", "?git-long", "?git-long-unfinished"]) {
  git[state] = git["?git"];
  looks[state] = looks["?git"];
  syncs[state] = unfinished;
}
syncs["?git-rebase"] = syncLook({ kind: "unfinished", operation: "rebase" });
syncs["?git-long"] = syncLook(bothSides, { theirs: named(`origin/${longName}`), promote: null });
const longLook = { ...merges.git_merge_look, into: named(longName), from_shown: `origin/${longName}` };
const longBranches = { ...branches, branches: [...branches.branches, branch(`origin/${longName}`, { is_remote: true })] };
// The pull requests (G11): "/?git-pulls" has two open ones and a merged one, and
// "/?git-pulls-unreached" a host that gives no answer.
for (const state of ["?git-pulls", "?git-pulls-unreached"]) git[state] = git["?git"];
for (const state of ["?git-last", "?git-last-pushed", "?git-last-old", "?git-last-undone"]) git[state] = git["?git"];
const onTidesPushed = { branch: named("tides"), theirs: named("origin/tides"), promote: null };
syncs["?git-pulls"] = syncLook({ kind: "nothing_to_do" }, onTidesPushed);
const pullBranches = {
  branches: [
    branch("main", { is_default: true }),
    branch("tides", { is_current: true }),
    branch("origin/main", { is_remote: true, is_default: true }),
  ],
  more: false,
};
const textOf = (text) => ({ text, cut: false });
const headCommit = "c0ffee".padEnd(40, "0");
const pullRequest = (number, title, more = {}) => ({
  ...{ number, title: textOf(title), author: textOf("Robin Example"), source: textOf("craters") },
  ...{ from_fork: false, target: textOf("main"), head: headCommit, state: "open", draft: false, mergeable: true },
  description: textOf("Names each crater once.\n\nSee https://example.com/craters or https://bücher.example/craters."),
  page: `https://forge.example.com/o/moonseed/pulls/${number}`,
  ...more,
});
const openPulls = [
  pullRequest(12, "Counts the tide twice a day", { source: textOf("orbit") }),
  pullRequest(11, "Names the craters", { draft: true }),
];
const pullList = {
  open: { items: openPulls, whole: true },
  closed: { items: [pullRequest(9, "Draws the far side", { state: "merged" })], whole: true },
};
const pullChecks = {
  commit: headCommit,
  overall: "failed",
  checks: {
    items: [
      { name: textOf("build"), state: "passed", word: "success" },
      { name: textOf("lint"), state: "failed", word: "failure" },
    ],
    whole: true,
  },
};
const pullAnswers = {
  git_pull_list: pullList,
  git_pull_checks: pullChecks,
  git_pull_show: {
    pull: openPulls[0],
    hurdle: null,
    commits: {
      items: [{ id: headCommit, title: textOf("Counts the tide twice a day"), author: textOf("Robin Example") }],
      whole: true,
    },
    commits_problem: null,
    checks: pullChecks,
    checks_problem: null,
  },
  git_pull_merge_ask: {
    pull: openPulls[0],
    into_default: true,
    methods: ["merge", "squash"],
    method: "squash",
    checks: pullChecks,
    deletes_branch: false,
    // As `git/forge/commands.rs` words it.
    description: [
      "Merge pull request #12 of o/moonseed on Forgejo.",
      "Branch: “orbit” → “main”",
      "“main” is the default branch: this changes it for everyone, and may start a deployment.",
      "Squashed: all its commits become one on “main”.",
      "Commit: c0ffee000000",
      "Warning: checks failed: “lint”.",
      "Its title: Counts the tide twice a day",
    ].join("\n"),
    token: "1",
  },
  git_pull_merge: { state: "merged", message: "Pull request #12 is merged." },
};
// An answer in Markdown: "/?answer" whole, "/?waiting" before its first words.
const rich = [
  "## Listing files",
  "Use `ls`. It takes **flags**, which *combine*:",
  "- `-l` for one file on each line\n- `-a` for the hidden ones\n  1. also `.` and `..`\n  2. and [the manual](https://www.gnu.org/software/coreutils/manual/ls)",
  "```sh\nls -la ~/Documents\n# newest first\nls -lt | head -n 5\n```",
  "| Flag | What it shows | Order | Example of a call |\n|:--|:--|:-:|--:|\n| `-l` | owner, size and date | by name | `ls -l /var/log` |\n| `-t` | nothing more | newest first | `ls -t ~/Downloads` |",
  "> A name that begins with a dot is hidden.",
  "---",
  "### Last\nThat is all.",
].join("\n\n");
const asks = view.messages[0];
views["?answer"] = { ...view, messages: [asks, { ...answer, id: 2, text: rich }] };
views["?waiting"] = { ...view, messages: [asks, { ...answer, id: 2, state: "running", model: null, text: "" }] };

// The server API's made-up samples, as the Drives and Server screens get them.
const sample = (name) => {
  const fixture = readFileSync(new URL(`../server/hub-api/fixtures/${name}.json`, import.meta.url), "utf8");
  return JSON.parse(fixture).body;
};
const figures = {
  hub_drives: { data: sample("drives-failed"), age_ms: 0 },
  hub_server: { data: { server: sample("server"), apps: sample("apps") }, age_ms: 0 },
};
// The editor: "/?editor", a project's chat, with the files of its folder.
const editorFolder = { kind: "project", path: `${projects}/moonseed`, missing: false };
views["?editor"] = { ...view, folder: editorFolder };
const inFolder = (path, kind = "file", more = {}) => ({ name: path.split("/").at(-1), path, kind, ...more });
const editorLists = {
  "": [
    inFolder("src", "folder"),
    inFolder("tests", "folder"),
    inFolder(".env"),
    inFolder("Cargo.toml"),
    inFolder("README.md"),
    inFolder("deploy.key", "file", { refused: true }),
  ],
  src: [
    inFolder("src/harbour", "folder"),
    inFolder("src/lib.rs"),
    inFolder("src/main.rs"),
    inFolder("src/tides.rs"),
    inFolder("src/a_very_long_file_name_that_does_not_fit_in_the_tree.rs"),
  ],
  "src/harbour": [inFolder("src/harbour/lib.rs")],
};
const rustText = `//! The tides of one harbour.

use std::f64::consts::PI;

/// How high the water stands at an hour of the day.
pub fn height(moon: &Moon, hour: f64) -> f64 {
    let turn = (hour / 6.21) * PI;
    // Two high waters a day.
    moon.pull * turn.sin()
}

pub struct Moon {
    pub pull: f64,
    pub name: &'static str,
}
${Array.from({ length: 30 }, (_, at) => `\nconst HARBOUR_${at}: u32 = ${at};`).join("")}
`;
const editorTexts = {
  "src/tides.rs": rustText,
  "src/lib.rs": "pub mod tides;\n",
  "src/harbour/lib.rs": "// The harbour.\n",
  "README.md": "# moonseed\n\nTide tables for one harbour.\n",
  ".env": "TIDE_KEY=example\n",
};
const bridge = `const views = ${JSON.stringify(views)};
const editorLists = ${JSON.stringify(editorLists)};
const editorTexts = ${JSON.stringify(editorTexts)};
const git = ${JSON.stringify(git)};
const sync = ${JSON.stringify(syncs)}[location.search] ?? ${JSON.stringify(syncs["?git"])};
const changedFiles = ${JSON.stringify(changedFiles)};
const looks = ${JSON.stringify(looks)}[location.search] ?? [];
const histories = ${JSON.stringify(histories)};
window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: () => {} };
const callbacks = [];
window.__TAURI_INTERNALS__ = { transformCallback: (callback) => callbacks.push(callback) - 1, invoke: async (command, args) => {
  if (command === "plugin:event|listen" && args.event === "rook://git-closing") window.askToClose = callbacks[args.handler];
  if (command === "git_is_pushing") return true;
  if (command === "notices_on") return true;
  if (command === "text_size") return 100;
  // "?hub-off" has no server connected.
  const figures = ${JSON.stringify(figures)};
  if (location.search === "?hub" && figures[command]) return figures[command];
  if (location.search === "?hub-off" && figures[command]) return null;
  if (command === "editor_list") return { entries: editorLists[args.folder] ?? [], cut: args.folder === "src/harbour" };
  if (command === "editor_open") {
    if (args.path === ".env" && args.confirmed === null) return { kind: "ask", file: "1" };
    if (!(args.path in editorTexts)) throw "This file is not text, so Rook's editor does not open it.";
    // With "#changed", the disk holds other text by the time it is read again.
    const isChanged = location.hash === "#changed" && window.isSaved;
    const text = editorTexts[args.path];
    return isChanged ? { kind: "text", text: text.replace("6.21", "6.0"), stamp: "2" } : { kind: "text", text, stamp: "1" };
  }
  if (command === "editor_save") {
    window.isSaved = true;
    return location.hash === "#changed" ? { kind: "changed" } : { kind: "saved", stamp: "2", file: null };
  }
  // With "#earlier", a merge from before the page was opened is still on its way.
  if (command === "git_pull_sending") return location.hash === "#earlier" ? "merge" : null;
  if (command === "git_pull_browse" && /[^ -~]/.test(args.url)) throw "Rook did not open this address. It opens only http and https addresses written in plain characters, so none with an international domain name, and none with a user name.";
  if (command === "git_pull_list" && location.search === "?git-pulls-unreached") {
    return { problem: { kind: "no_answer", why: "Forgejo did not answer: it took too long" } };
  }
  // With "#slow", the merge stays on its way.
  if (command === "git_pull_merge" && location.hash === "#slow") return new Promise(() => {});
  const pullAnswers = ${JSON.stringify(pullAnswers)};
  if (location.search.startsWith("?git-pulls") && pullAnswers[command]) return pullAnswers[command];
  if (location.search === "?git-pulls" && command === "git_branches") return ${JSON.stringify(pullBranches)};
  const lastReplies = ${JSON.stringify(lastReplies)};
  if (command in lastReplies) return lastReplies[command];
  const stashReplies = ${JSON.stringify(stashReplies)};
  if (command === "git_stash_list" && location.search !== "?git") return [];
  if (command in stashReplies) return stashReplies[command];
  if (command === "git_stash_file") return ${JSON.stringify(changedFiles["src/orbit.ts"].unstaged)};
  if (command === "git_amend") throw ${JSON.stringify(amendFailure)};
  if (command === "plugin:event|unlisten") return null;
  if (command === "git_changes_open") return 1;
  if (command === "git_changes_look" && looks.length > 0) return looks.length > 1 ? looks.shift() : looks[0];
  if (command === "git_changes_stage") throw ${JSON.stringify(refusal)};
  if (command === "git_commit") throw ${JSON.stringify(hookFailure)};
  if (command === "git_changes_refresh" || command === "git_changes_close") return null;
  if (command === "git_changes_file" && changedFiles[args.file]) {
    const change = { path: { shown: args.file, id: args.file }, from: null, staged: null, unstaged: null, conflict: null, submodule: false };
    return { number: 1, change, ...changedFiles[args.file] };
  }
  const isUnchecked = location.search === "?git-unchecked";
  if (command === "git_sync_look") return args.host === "github" && !isUnchecked ? ${JSON.stringify(gitHubSync)} : sync;
  if (command === "git_branches") return location.search === "?git-long" ? ${JSON.stringify(longBranches)} : ${JSON.stringify(branches)};
  const mergeState = ${JSON.stringify(mergeStates)}[location.search];
  if (command === "git_merge_state" && mergeState) return mergeState;
  if (command === "git_merge_look" && location.search === "?git-long") return ${JSON.stringify(longLook)};
  if (command.startsWith("git_merge_")) return ${JSON.stringify(merges)}[command];
  if (command === "git_sync_ask_force") return ${JSON.stringify(forceQuestion)};
  if (command === "git_sync_ask_pull") return ${JSON.stringify(pullQuestion)};
  if (command === "git_sync_pull") throw isUnchecked ? { kind: "ask_again", message: "" } : ${JSON.stringify(notPulled)};
  if (command === "git_branch_switch") throw ${JSON.stringify(inTheWay)};
  if (command === "git_branch_create") return { not_switched: ${JSON.stringify(inTheWay)} };
  if (command === "git_history_look" && histories[location.search]) return histories[location.search];
  if (command === "git_history_commit") {
    const { not_pushed, ...entry } = histories[location.search].commits.find((commit) => commit.id === args.commit);
    const message = entry.title + "\\n\\nThe moon pulls the sea.\\n" + "So the orbit has to know the tide.\\n".repeat(40);
    const files = ${JSON.stringify(committedFiles)};
    return { entry, not_pushed, committer: entry.author, committed: entry.time, message, message_is_cut: false, files, total: 2 };
  }
  if (command === "git_history_diff") return changedFiles["src/orbit.ts"].unstaged;
  if (command === "session_list" && views[location.search]) {
    return ${JSON.stringify(sessions)}.map((entry) => entry.session === 1 ? { ...entry, folder: views[location.search].folder } : entry);
  }
  if (command === "session_search") {
    return { more: false, found: ${JSON.stringify([
      { ...sessions[1], before: "…the settings window ", found: "build", after: " fails after the update, and the log says nothing about it…" },
      { ...sessions[3], before: "Rename it, then ", found: "build", after: " again." },
    ])} };
  }
  if (command === "project_list") return ${JSON.stringify({ path: projects, real: projects, names: ["app", "site"], left_out: 1 })};
  if (command === "chat_open" && views[location.search]) return views[location.search];
  if (command === "model_list") return ${JSON.stringify(installed)};
  if (command === "disk_usage") {
    const scans = ${JSON.stringify(scans)};
    if (args.scan && location.search === "?disk-failed") throw "A scan is already running. Try again in half a minute.";
    if (args.scan && location.search === "?disk-slow") return new Promise(() => {});
    const gib = 1024 ** 3;
    const disk = { total: 512 * gib, used: 412 * gib, free: 100 * gib, btrfs: location.search === "?disk-part" };
    return { ...disk, scan: args.scan ? scans[location.search] ?? scans[""] : null };
  }
  if (command === "git_look" && git[location.search]) return git[location.search];
  if (command === "git_ask_forgejo" || command === "git_remember") return null;
  if (command === "plugin:event|listen") return 1;
  if (command === "take_asks") return location.search.endsWith("ask") ? ["A line of a long text.\\n".repeat(60)] : [];
  if (command === "app_version" && !location.search.includes("down")) return "0.1.0";
  throw "no backend";
} };`;
const types = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".svg": "image/svg+xml", ".ttf": "font/ttf" };

const server = createServer((request, response) => {
  const path = normalize(new URL(request.url, "http://localhost").pathname);
  const isDesign = path.startsWith("/design/");
  if (!isDesign) response.setHeader("Content-Security-Policy", config.security.csp);
  try {
    let body;
    if (path === "/bridge.js") body = bridge;
    else body = readFileSync(isDesign ? join(rook, path) : join(dist, path === "/" ? "index.html" : path));
    if (path === "/") body = String(body).replace("<head>", '<head><script src="/bridge.js"></script>');
    response.setHeader("Content-Type", types[path === "/" ? ".html" : extname(path)] ?? "application/octet-stream");
    response.end(body);
  } catch {
    response.writeHead(404).end();
  }
});
await new Promise((ready) => server.listen(0, "127.0.0.1", ready));
const origin = `http://127.0.0.1:${server.address().port}`;

const profile = mkdtempSync("/tmp/rook-shots-");
const browser = spawn(
  "chromium",
  ["--headless=new", "--disable-gpu", "--no-first-run", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "about:blank"],
  { stdio: "ignore" },
);
const ended = new Promise((resolve) => browser.once("exit", resolve));
const pause = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/** Chromium's debugging port, which it writes to its profile once it is up. */
async function debuggingPort() {
  const file = join(profile, "DevToolsActivePort");
  for (let tries = 0; tries < 100; tries++) {
    if (browser.exitCode !== null) throw new Error(`chromium stopped with ${browser.exitCode}`);
    if (existsSync(file)) {
      const port = readFileSync(file, "utf8").split("\n")[0];
      if (port) return port;
    }
    await pause(100);
  }
  throw new Error("chromium did not start in 10 s");
}

const targets = await (await fetch(`http://127.0.0.1:${await debuggingPort()}/json`)).json();
const socket = new WebSocket(targets.find((target) => target.type === "page").webSocketDebuggerUrl);
await new Promise((open, fail) => {
  socket.addEventListener("open", open, { once: true });
  socket.addEventListener("error", () => fail(new Error("no connection to chromium")), { once: true });
});
const waiting = new Map();
const complaints = [];
socket.addEventListener("message", ({ data }) => {
  const message = JSON.parse(data);
  if (message.id) {
    const { resolve, reject } = waiting.get(message.id);
    waiting.delete(message.id);
    if (message.error) reject(new Error(message.error.message));
    else resolve(message.result);
  } else if (message.method === "Log.entryAdded") {
    const { text, url = "" } = message.params.entry;
    complaints.push(`${text} ${url}`.trim());
  } else if (message.method === "Runtime.exceptionThrown") complaints.push(message.params.exceptionDetails.text);
});
// Nothing answers once Chromium is gone, so a pending call fails instead of hanging.
socket.addEventListener("close", () => {
  for (const { reject } of waiting.values()) reject(new Error("chromium closed the connection"));
  waiting.clear();
});
let calls = 0;
const call = (method, params = {}) =>
  new Promise((resolve, reject) => {
    if (socket.readyState !== WebSocket.OPEN) return reject(new Error("no connection to chromium"));
    waiting.set(++calls, { resolve, reject });
    socket.send(JSON.stringify({ id: calls, method, params }));
  });
const evaluate = async (expression) =>
  (await call("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true })).result.value;

await call("Page.enable");
await call("Log.enable");
await call("Runtime.enable");

const KEY_CODES = { Tab: 9, ArrowRight: 39 };

/**
 * Opens a page at a window size, as for the color `scheme` if one is given,
 * waits `held` ms, scrolls the element of `first` to its foot, clicks the button
 * named `click` (or several, in order), then the first element of each CSS
 * selector in `press`, right-clicks `menu` and clicks each of `inMenu`, scrolls the element of `end` to its end, searches the
 * changed files for `search`, commits with the title `commit`, and chooses `choose` in the first select, if they are given,
 * presses Tab `tabs` times and then each of `keys`, types `typed` in the text box with an Enter after it,
 * if there is any, scrolls the content to `top`, if it is given, or the end of
 * the element `into` into view, closes the window
 * during a push, if `closes` is true, waits `wait` ms more and saves a picture.
 */
async function shot(name, path, width, height, options = {}) {
  if (!name.includes(only)) return;
  const { click = "", press = [], search = "", commit = "", choose = "", tabs = 0, typed = "", top, closes = false, wait = 0 } =
    options;
  const { scheme = "", held = 0, first = "", end = "", into = "", keys = [], back = 0, menu = "", inMenu = [] } = options;
  // For the editor: text typed into it, then the buttons pressed after, and a row of the tree to focus.
  const { edit = "", after = [], focus = "" } = options;
  complaints.length = 0;
  await call("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: false });
  const features = scheme ? [{ name: "prefers-color-scheme", value: scheme }] : [];
  await call("Emulation.setEmulatedMedia", { features });
  // Through about:blank, so a change of #frame alone still loads the page.
  await call("Page.navigate", { url: "about:blank" });
  await call("Page.navigate", { url: origin + path });
  await pause(800);
  await evaluate("document.fonts.ready.then(() => true)");
  await pause(held);
  // Scrolled to its foot before anything is pressed, as someone would to reach the buttons.
  if (first) {
    await evaluate(`document.querySelector(${JSON.stringify(first)}).scrollTop = 1e7`);
    await pause(200);
  }
  for (const label of [click].flat().filter(Boolean)) {
    await evaluate(`[...document.querySelectorAll("button")].find((b) => b.textContent === ${JSON.stringify(label)}).click()`);
    await pause(200);
  }
  for (const selector of press) {
    await evaluate(`document.querySelector(${JSON.stringify(selector)}).click()`);
    await pause(200);
  }
  // A right click, and then what is pressed in what it opened.
  if (menu) {
    await evaluate(
      `document.querySelector(${JSON.stringify(menu)}).dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true }))`,
    );
    await pause(200);
  }
  for (const selector of inMenu) {
    await evaluate(`document.querySelector(${JSON.stringify(selector)}).click()`);
    await pause(200);
  }
  if (end) {
    await evaluate(`document.querySelector(${JSON.stringify(end)}).scrollTop = 1e7`);
    await pause(200);
  }
  if (search) {
    await evaluate(`document.querySelector("[aria-label='Changed files'] input").focus()`);
    await call("Input.insertText", { text: search });
    await pause(200);
  }
  // Typed into the box over the chats.
  if (options.find) {
    await evaluate(`document.querySelector("[aria-label='Search messages or projects']").focus()`);
    await call("Input.insertText", { text: options.find });
    await pause(500);
  }
  if (commit) {
    await evaluate(`document.querySelector("[aria-label=Commit] input").focus()`);
    await call("Input.insertText", { text: commit });
    await evaluate(`document.querySelector("[aria-label=Commit] button").click()`);
    await pause(200);
  }
  if (choose) {
    await evaluate(`{
      const select = document.querySelector("select");
      select.value = ${JSON.stringify(choose)};
      select.dispatchEvent(new Event("change", { bubbles: true }));
    }`);
    await pause(200);
  }
  if (edit) {
    await evaluate(`document.querySelector(".code > div").shadowRoot.querySelector(".cm-content").focus()`);
    await call("Input.insertText", { text: edit });
    await pause(200);
  }
  for (const key of [...Array(tabs).fill("Tab"), ...keys]) {
    for (const type of ["keyDown", "keyUp"]) {
      const chord = { type, key: "s", code: "KeyS", modifiers: 2, windowsVirtualKeyCode: 83 };
      const plain = { type, key, code: key, windowsVirtualKeyCode: KEY_CODES[key] };
      await call("Input.dispatchKeyEvent", key === "save" ? chord : plain);
    }
    await pause(key === "save" ? 200 : 0);
  }
  for (const label of after) {
    await evaluate(`[...document.querySelectorAll("button")]
      .find((b) => (b.getAttribute("aria-label") ?? b.textContent) === ${JSON.stringify(label)}).click()`);
    await pause(200);
  }
  if (focus) {
    await evaluate(`[...document.querySelectorAll("[role=treeitem]")]
      .find((b) => b.querySelector(".name").textContent === ${JSON.stringify(focus)}).focus()`);
    await pause(200);
  }
  if (typed) {
    // Not with Tab: in a short window that scrolls, and one more button appears.
    await evaluate(`document.querySelector("textarea").focus()`);
    await call("Input.insertText", { text: typed });
    for (const type of ["keyDown", "keyUp"]) {
      await call("Input.dispatchKeyEvent", { type, key: "Enter", code: "Enter", windowsVirtualKeyCode: 13 });
    }
    await pause(200);
  }
  if (top !== undefined) {
    await evaluate(`document.querySelector("main section.content").scrollTop = ${top}`);
    await pause(200);
  }
  if (into) {
    await evaluate(`document.querySelector(${JSON.stringify(into)}).scrollIntoView({ block: "end" })`);
    await pause(200);
  }
  if (closes) {
    await evaluate("window.askToClose({ payload: null })");
    await pause(200);
  }
  await pause(wait);
  // Scrolled back by `back` pixels from the end after the wait, as someone may to read a line again.
  if (back) {
    await evaluate(`document.querySelector(${JSON.stringify(end)}).scrollTop -= ${back}`);
    await pause(200);
  }
  const { data } = await call("Page.captureScreenshot", { format: "png" });
  writeFileSync(join(out, `${name}.png`), Buffer.from(data, "base64"));
  const facts = await evaluate(`({
    size: innerWidth + "x" + innerHeight,
    geist: [...document.fonts].some((font) => font.family === "Geist" && font.status === "loaded"),
    overflows: document.documentElement.scrollWidth > innerWidth,
    // The text box and Stop, if the foot of one is scrolled out of sight.
    hidden: [...document.querySelectorAll("textarea, button")]
      .filter((control) => control.matches("textarea") || control.textContent.trim() === "Stop")
      .filter((control) => {
        const { x, y, width, height } = control.getBoundingClientRect();
        return !control.contains(document.elementFromPoint(x + width / 2, y + height - 2));
      })
      .map((control) => control.textContent.trim() || "the text box"),
    // Where a card's Refuse stands: a review must not move it.
    refuse: [...document.querySelectorAll("button")]
      .filter((control) => control.textContent.trim() === "Refuse")
      .map((control) => {
        const { x, y, width } = control.getBoundingClientRect();
        return [x, y, width].map(Math.round).join(" ");
      })[0],
    // In a review: how much of the box of lines can be seen, and of the file's name in it.
    lines: [...document.querySelectorAll("[aria-label^='What would change']")].map((box) => {
      const dock = box.closest(".controls").getBoundingClientRect();
      const seen = (element) => {
        const { top, bottom } = element.getBoundingClientRect();
        return Math.round(Math.max(0, Math.min(bottom, dock.bottom) - Math.max(top, dock.top)));
      };
      return { box: seen(box), name: seen(box.previousElementSibling) };
    })[0],
    focus: document.activeElement?.textContent?.trim().slice(0, 30) || document.activeElement?.tagName,
    // The yes to a change: how much of its height can be seen, and whether it takes a press.
    yes: [...document.querySelectorAll("button")]
      .filter((control) => /^(Create|Change) the file$/.test(control.textContent.trim()))
      .map((control) => {
        const { top, bottom, height } = control.getBoundingClientRect();
        const clips = [control.closest("[aria-label^='What would change']"), control.closest(".controls")];
        const edges = clips.map((clip) => clip.getBoundingClientRect());
        const seen = Math.min(bottom, ...edges.map((edge) => edge.bottom)) - Math.max(top, ...edges.map((edge) => edge.top));
        return { seen: Math.round(Math.max(0, seen)), of: Math.round(height), on: !control.disabled };
      })[0],
  })`);
  console.log(name, JSON.stringify({ ...facts, complaints }));
}

/** A press on the file tree's row with this name. */
const inTree = (name) => `[role=treeitem][title$="${name}"]`;

/** The editor's pictures: the files page of a project's chat, with files open. */
async function editorShots() {
  const files = [inTree("src"), inTree("harbour"), inTree("src/harbour/lib.rs"), inTree("src/lib.rs"), inTree("tides.rs")];
  const typed = { press: files, edit: "// Spring tides run higher.\n" };
  const editor = (name, width, height, more = {}, hash = "") =>
    shot(`editor-${name}`, `/?editor${hash}`, width, height, { click: "Files", ...more });
  await editor("1440-tree", 1440, 900, { press: files });
  await editor("1440-unsaved", 1440, 900, typed);
  await editor("1440-changed", 1440, 900, { ...typed, keys: ["save"] }, "#changed");
  const compare = { ...typed, keys: ["save"], after: ["Compare"] };
  await editor("1440-compare", 1440, 900, compare, "#changed");
  await editor("1440-secret", 1440, 900, { press: [inTree(".env")] });
  await editor("1440-close", 1440, 900, { ...typed, after: ["Close src/tides.rs"] });
  await editor("1000-empty", 1000, 700);
  await editor("1000-refused", 1000, 700, { press: [inTree("src")], focus: "deploy.key" });
  await editor("1000-not-opened", 1000, 700, { press: [inTree("Cargo.toml")] });
  await editor("690", 690, 700, typed);
  await editor("690-changed", 690, 700, { ...typed, keys: ["save"] }, "#changed");
  await editor("690-compare", 690, 700, compare, "#changed");
  await editor("600-high", 1000, 600, typed);
  await shot("editor-header", "/?editor", 1000, 700);
}

try {
  await editorShots();
  for (const [width, height] of [[1440, 900], [1280, 800], [1000, 700], [960, 700]]) {
    await shot(`app-${width}`, "/", width, height);
    await shot(`design-${width}`, "/design/Rook.html#v1", width, height);
  }
  await shot("app-1440-focus-sidebar", "/", 1440, 900, { tabs: 3 });
  await shot("answer-1440", "/?answer", 1440, 900, { top: 0 });
  await shot("answer-1440-end", "/?answer", 1440, 900);
  await shot("answer-600", "/?answer", 600, 900, { top: 0 });
  await shot("answer-600-end", "/?answer", 600, 900);
  await shot("answer-waiting", "/?waiting", 1000, 700);
  // Into the text box, by Tab.
  await shot("app-1440-focus-composer", "/", 1440, 900, { tabs: 9 });
  // The chats' panel: a chat's buttons, the search and the questions.
  const chats = "Sessions";
  for (const width of [1280, 600]) {
    const remove = ["[aria-label='Delete chat: Rename the module']"];
    await shot(`app-${width}-delete-question`, "/", width, 700, { click: chats, press: remove });
    await shot(`app-${width}-search`, "/", width, 700, { click: chats, find: "build" });
    const rename = ["[aria-label='Rename chat: Rename the module']"];
    await shot(`app-${width}-rename`, "/", width, 700, { click: chats, press: rename });
  }
  await shot("app-1000-new-session", "/", 1000, 700, { click: [chats, "New session"] });
  const relink = { click: [chats, "Relink…"] };
  await shot("app-1000-relink", "/?missing", 1000, 700, relink);
  await shot("app-600-relink", "/?missing", 600, 700, relink);
  await shot("app-1000-relink-chosen", "/?missing", 1000, 700, { ...relink, choose: "app" });
  await shot("app-600-relink-chosen", "/?missing", 600, 700, { ...relink, choose: "app" });
  await shot("app-1000-relink-short", "/?missing", 1000, 500, relink);
  // The frame, in the design's sizes and at 700 px with the largest text (a 350 px page).
  const frame = [
    ["chat", "/?answer", {}],
    ["sessions", "/", { click: chats }],
    ["this-pc", "/", { click: "This PC" }],
    ["systems", "/?hub", { click: "Systems" }],
    ["systems-drives", "/?hub", { click: ["Systems", "Drives"] }],
    ["hub", "/?hub", { click: "Hub" }],
    ["notifications", "/", { click: "Notifications" }],
    ["settings-appearance", "/", { click: "Settings" }],
    ["settings-accounts", "/", { click: ["Settings", "Accounts"] }],
    ["banner", "/?permission", { click: "Git" }],
  ];
  for (const [name, path, more] of frame) {
    await shot(`frame-1280-${name}`, path, 1280, 800, more);
    await shot(`frame-700-${name}`, path, 700, 800, more);
  }
  await shot("frame-1280-folded", "/", 1280, 800, { press: ["[aria-label='Collapse sidebar']"] });
  await shot("frame-largest-chat", "/?answer", 350, 400);
  await shot("frame-largest-sessions", "/", 350, 400, { click: chats });
  await shot("frame-largest-banner", "/?permission", 350, 400, { click: "Git" });
  for (const state of ["streaming", "permission", "missing"]) await shot(`app-1000-${state}`, `/?${state}`, 1000, 700);
  // Waited for, so that "Allow this once" is on. The cards in a short and in a narrow window too.
  await shot("app-1000-refused-outside", "/?refused-outside", 1000, 700);
  await shot("app-600-refused-outside", "/?refused-outside", 600, 700);
  for (const card of ["permission", "permission-long", "permission-hidden", "permission-brought"]) {
    await shot(`card-1000-${card}`, `/?${card}`, 1000, 700, { wait: 600 });
    await shot(`card-1000x500-${card}`, `/?${card}`, 1000, 500, { wait: 600 });
    await shot(`card-600-${card}`, `/?${card}`, 600, 700, { wait: 600 });
  }
  // A card for a change: first, with every line open, and then the other kinds.
  // Rook has one theme, so the light pictures show what a light desktop gets.
  for (const [width, scheme] of [1280, 600].flatMap((width) => ["dark", "light"].map((scheme) => [width, scheme]))) {
    const card = (name, state, more = {}) =>
      shot(`change-${width}-${scheme}-${name}`, `/?${state}`, width, 700, { scheme, held: 600, ...more });
    const review = { click: "Review changes" };
    await card("first", "change");
    await card("review", "change", review);
    await card("long", "change-long", review);
    await card("long-end", "change-long", { ...review, end: "[aria-label^='What would change']" });
    // The yes, below the last line: of a short change, and once all of a long one is shown.
    const end = "[aria-label^='What would change']";
    await card("yes", "change", { ...review, end, wait: 1100 });
    await card("long-yes", "change-long", { click: ["Review changes", "Show more lines (140 more)"], end, wait: 1100 });
    await card("new-yes", "change-warning", { ...review, end, wait: 1100 });
    // On, then scrolled partly out of view: off again.
    await card("yes-partly", "change", { ...review, end, wait: 1100, back: 30 });
    // Not scrolled to: the yes stays off, however long it waits below the lines.
    await card("long-unseen", "change-long", { click: ["Review changes", "Show more lines (140 more)"], wait: 1100 });
    await card("warning", "change-warning");
    await card("warning-review", "change-warning", review);
    await card("warning-long-review", "change-warning-long", review);
    await card("escapes", "change-hidden", review);
    await card("lookalike-first", "change-lookalike");
    await card("lookalike", "change-lookalike", review);
    await card("name", "change-name");
    await card("name-review", "change-name", review);
    await card("rtl-name", "change-rtl-name");
    await card("rtl-name-review", "change-rtl-name", review);
    await card("blank-name", "change-blank-name");
    await card("blank-name-review", "change-blank-name", review);
    await card("crlf", "change-crlf");
    await card("crlf-review", "change-crlf", review);
    await card("mark", "change-mark");
    await card("mark-review", "change-mark", review);
    await card("mark-added", "change-mark-added");
    await card("mark-added-review", "change-mark-added", review);
    await card("gap", "change-gap", review);
    await card("same", "change-same");
    await card("unshown", "change-unshown");
    await card("impossible", "change-impossible");
  }
  // The shortest window, with the warning and with many lines read to the end.
  const short = (name, state, more = {}) => shot(`change-600x500-${name}`, `/?${state}`, 600, 500, { held: 600, ...more });
  const review = { click: "Review changes" };
  await short("warning", "change-warning");
  await short("unshown", "change-unshown");
  await short("warning-review", "change-warning", review);
  await short("long-end", "change-long", { ...review, end: "[aria-label^='What would change']" });
  await short("warning-long-review", "change-warning-long", review);
  // Worst case: opened after scrolling to the text box, which leaves the least room above Refuse.
  await short("warning-long-review-foot", "change-warning-long", { ...review, first: ".controls" });
  const end = "[aria-label^='What would change']";
  await short("yes", "change", { ...review, end, wait: 1100 });
  await short("yes-still-off", "change", { ...review, end });
  await short("warning-long-yes", "change-warning-long", { ...review, end, wait: 1100 });
  // Lower than any window should be: the box keeps room for the yes and a line.
  await shot("change-600x380-yes", "/?change-warning-long", 600, 380, { ...review, held: 600, end, wait: 1100 });
  await shot("change-1280x1000-yes", "/?change", 1280, 1000, { ...review, held: 600, end, wait: 1100 });
  await shot("app-1000-changed", "/?changed", 1000, 700, { top: 0 });
  await shot("app-600x500-changed", "/?changed", 600, 500, { into: "article [aria-labelledby$='-changed']" });
  // And once at once, while "Allow this once" is still off.
  await shot("card-1000-permission-new", "/?permission", 1000, 700);
  // The mode's switch and the list of what it read, then the card that asks all the same.
  for (const width of [1000, 600]) {
    await shot(`app-${width}-reading`, "/?reading", width, 700, { top: 0 });
    await shot(`app-${width}-reading-card`, "/?reading-card", width, 700, { wait: 600 });
  }
  await shot("app-1000-long-ask", "/?ask", 1000, 500);
  await shot("app-1000-missing-long-ask", "/?missing-ask", 1000, 500);
  await shot("app-1000-long-top", "/?long", 1000, 700, { top: 0 });
  await shot("app-1000-long-middle", "/?long", 1000, 700, { top: 900 });
  // The Git page at the sizes it is judged at.
  // At 916 the page is about 700 wide.
  for (const [width, height] of [[1440, 900], [1000, 700], [916, 900]]) {
    const git = (name, state, more) => shot(`git-${width}-${name}`, `/?${state}`, width, height, more);
    const chosen = { click: "Git", press: ['[aria-label="Changed files"] li:nth-child(3) button', "[data-line]"] };
    await git("changes", "git", chosen);
    await git("history", "git", {
      click: ["Git", "History"],
      press: ["[aria-label^=Commits] li button", "[aria-label^='Files of'] li button"],
    });
    await git("repositories", "git", { ...chosen, click: ["Git", "Repository: moonseed"] });
    await git("clean", "git-clean", { click: "Git" });
  }
  // A low window with what takes the most room: a merge panel, or a long note, under a banner.
  await shot("git-low-merge", "/?git-unfinished", 1000, 600, { click: "Git" });
  await shot("git-low-merge-foot", "/?git-unfinished", 1000, 600, { click: "Git", end: ".git" });
  await shot("git-low-pull-refused", "/?git-behind", 1000, 600, { click: ["Git", "Pull 3 commits from Forgejo"] });
  await shot("git-low-origin", "/?git-origin", 1000, 600, { click: "Git" });
  // The popovers that open near an edge.
  const about = "[aria-label='About this repository'] button";
  await shot("git-info-repository", "/?git", 1000, 700, { click: "Git", press: [about] });
  await shot("git-info-amend", "/?git-last-old", 1000, 700, { click: "Git", press: ["[aria-label='Why Amend is off']"] });
  await shot("git-info-history", "/?git", 1000, 700, { click: ["Git", "History"], press: ["[aria-label='What this list holds']"] });
  await shot("git-branches-690", "/?git", 690, 700, { click: ["Git", "Branch: main"] });
  await shot("git-branches-855", "/?git", 855, 700, { click: ["Git", "Branch: main"] });
  await shot("app-1000-git", "/?git", 1000, 700, { click: "Git" });
  const onGitHub = ["input[type=radio][value=github]"];
  await shot("app-1000-git-github", "/?git", 1000, 700, { click: "Git", press: onGitHub });
  await shot("app-1000-git-list", "/?git", 1000, 700, { click: ["Git", "Repository: moonseed"], tabs: 1 });
  await shot("app-600-git-list", "/?git", 600, 700, { click: ["Git", "Repository: moonseed"] });
  await shot("app-1000-git-unreached", "/?git-unreached", 1000, 700, { click: "Git" });
  await shot("app-1000-git-origin", "/?git-origin", 1000, 700, { click: "Git" });
  await shot("app-1000-git-behind", "/?git-behind", 1000, 900, { click: "Git" });
  await shot("app-1000-git-pushing", "/?git-pushing", 1000, 900, { click: "Git" });
  await shot("app-1000-git-diverged", "/?git-diverged", 1000, 900, { click: "Git" });
  await shot("app-1000-git-force", "/?git-diverged", 1000, 900, { click: ["Git", "Replace the branch on Forgejo…"] });
  await shot("app-1000-git-both", "/?git-both", 1000, 900, { click: "Git" });
  await shot("app-1000-git-unfinished", "/?git-unfinished", 1000, 900, { click: "Git" });
  await shot("app-1000-git-pull-refused", "/?git-behind", 1000, 900, { click: ["Git", "Pull 3 commits from Forgejo"] });
  await shot("app-1000-git-pull-unchecked", "/?git-unchecked", 1000, 900, { click: ["Git", "Pull 1 commit from GitHub"] });
  await shot("app-1000-git-closing", "/?git-pushing", 1000, 900, { click: "Git", closes: true });
  await shot("app-1000-git-branches", "/?git", 1000, 900, { click: ["Git", "Branch: main"], top: 200 });
  await shot("app-600-git-branches", "/?git", 600, 900, { click: ["Git", "Branch: main"], top: 200 });
  await shot("app-1000-git-switch-refused", "/?git", 1000, 900, { click: ["Git", "Branch: main", "tides"], top: 100 });
  // The third file is partly staged, the second is binary.
  const fileAt = (place) => `[aria-label="Changed files"] li:nth-child(${place}) button`;
  const partly = [fileAt(3), "[data-line]"];
  const split = [...partly, "input[type=checkbox]"];
  await shot("app-1000-git-changes", "/?git", 1000, 900, { click: "Git", top: 300 });
  await shot("app-1000-git-changes-conflict", "/?git-conflict", 1000, 900, { click: "Git", top: 300 });
  await shot("app-1000-git-changes-opened", "/?git", 1000, 900, { click: "Git", press: [fileAt(3)], top: 300 });
  await shot("app-1000-git-changes-lines", "/?git", 1000, 900, { click: "Git", press: partly, top: 700 });
  await shot("app-1440-git-changes-split", "/?git", 1440, 900, { click: "Git", press: split, top: 600 });
  await shot("app-600-git-changes-split", "/?git", 600, 700, { click: "Git", press: split, top: 900 });
  await shot("app-1000-git-changes-binary", "/?git", 1000, 900, { click: "Git", press: [fileAt(2)], top: 700 });
  await shot("app-1000-git-changes-many", "/?git-many", 1000, 900, { click: "Git", top: 200 });
  await shot("app-1000-git-changes-search", "/?git-many", 1000, 900, { click: "Git", search: "docs", top: 200 });
  // Marks a line, and then opens another file.
  await shot("app-1000-git-changes-unmarked", "/?git", 1000, 900, { click: "Git", press: [...partly, fileAt(2)], top: 300 });
  // A file's discard menu, the question behind it, and the stashes.
  const inGit = { click: "Git", top: 300 };
  const discardItem = [`[role="menuitem"]`];
  await shot("app-1000-git-discard-menu", "/?git", 1000, 900, { ...inGit, menu: fileAt(3) });
  await shot("app-1000-git-discard-question", "/?git", 1000, 900, { ...inGit, menu: fileAt(3), inMenu: discardItem });
  await shot("app-1000-git-stash-open", "/?git", 1000, 900, {
    ...inGit,
    press: ["[aria-label=Stashes] li button", "[aria-label=Stashes] .files button"],
  });
  await shot("app-600-git-stash-open", "/?git", 600, 700, { click: "Git", press: ["[aria-label=Stashes] li button"], top: 600 });
  await shot("app-1000-git-stash-name", "/?git", 1000, 900, { ...inGit, press: ["[aria-label=Stashes] .head button"] });
  await shot("app-1000-git-stash-delete", "/?git", 1000, 900, {
    ...inGit,
    press: ["[aria-label=Stashes] li button", "[aria-label=Stashes] .details .row button:last-child"],
  });
  // The stand-in refuses to stage, and its hook stops every commit.
  const stage = [fileAt(3), "[data-side=unstaged] button"];
  await shot("app-1000-git-changes-refused", "/?git", 1000, 900, { click: "Git", press: stage, top: 700 });
  // Something else staged before the button was pressed.
  await shot("app-1000-git-changes-elsewhere", "/?git-elsewhere", 1000, 900, { click: "Git", press: stage, top: 1100 });
  await shot("app-1000-git-commit-failed", "/?git", 1000, 900, { click: "Git", commit: "Counts the tide", top: 700 });
  // The first commit is a merge. No page after the first can be read.
  await shot("app-1000-hub-drives", "/?hub", 1000, 900, { click: ["Systems", "Drives"] });
  await shot("app-600-hub-drives", "/?hub", 600, 900, { click: ["Systems", "Drives"] });
  await shot("app-1000-hub-server", "/?hub", 1000, 700, { click: "Systems" });
  await shot("app-600-hub-off", "/?hub-off", 600, 700, { click: ["Systems", "Drives"] });
  const inHistory = { click: ["Git", "History"] };
  const merge = "[aria-label^=Commits] li button";
  const diff = [merge, "[aria-label^='Files of'] li button"];
  await shot("app-1000-git-history", "/?git", 1000, 900, { ...inHistory, top: 300 });
  await shot("app-600-git-history", "/?git", 600, 700, { ...inHistory, top: 400 });
  await shot("app-1000-git-history-merge", "/?git", 1000, 900, { ...inHistory, press: [merge] });
  await shot("app-600-git-history-merge", "/?git", 600, 700, { ...inHistory, press: [merge] });
  await shot("app-1000-git-history-diff", "/?git", 1000, 900, { ...inHistory, press: diff });
  await shot("app-1000-git-history-none", "/?git-empty", 1000, 900, inHistory);
  await shot("app-1000-git-history-failed", "/?git", 1000, 900, {
    click: ["Git", "History", "Show older commits"],
    top: 600,
  });
  const fromDiverged = ["Git", "Merge origin/main into your branch…"];
  await shot("app-1000-git-merge-offered", "/?git-merge", 1000, 900, { click: "Git" });
  await shot("app-1000-git-merge-dialog", "/?git-merge", 1000, 900, { click: fromDiverged });
  await shot("app-1000-git-merge-default", "/?git-merge", 1000, 900, { click: [...fromDiverged, "Merge into main"] });
  await shot("app-600-git-merge-dialog", "/?git-merge", 600, 900, { click: fromDiverged });
  await shot("app-1000-git-merge-conflicts", "/?git-unfinished", 1000, 900, { click: "Git" });
  await shot("app-600-git-merge-conflicts", "/?git-unfinished", 600, 900, { click: "Git" });
  await shot("app-1000-git-merge-keep", "/?git-unfinished", 1000, 900, { click: ["Git", "Keep tides's version…"] });
  await shot("app-1000-git-merge-abort", "/?git-unfinished", 1000, 900, { click: ["Git", "Abort the merge…"] });
  await shot("app-1000-git-merge-finish", "/?git-finish", 1000, 900, { click: "Git" });
  await shot("app-600-git-merge-finish", "/?git-finish", 600, 900, { click: "Git", top: 500 });
  await shot("app-1000-git-merge-finish-question", "/?git-finish", 1000, 900, { click: ["Git", "Finish the merge"] });
  await shot("app-600-git-merge-rebase", "/?git-rebase", 600, 700, { click: "Git" });
  const longButton = "Merge origin/tides/count_every_harbour_of_the_north_coast_twice_a_day_for_a_year into your branch…";
  await shot("app-600-git-merge-long-offered", "/?git-long", 600, 900, { click: "Git" });
  await shot("app-600-git-merge-long-dialog", "/?git-long", 600, 900, { click: ["Git", longButton] });
  await shot("app-600-git-merge-long-conflicts", "/?git-long-unfinished", 600, 900, { click: "Git" });
  // The pull requests: the list, one of them, its merge question, the form, and the other states.
  const inPulls = { click: ["Git", "Pull requests"] };
  const onePull = { ...inPulls, press: ["[aria-label^='Pull requests on'] li button"] };
  const merging = [...onePull.press, "[aria-label='The chosen pull request'] button.primary"];
  await shot("app-1000-git-pulls", "/?git-pulls", 1000, 900, { ...inPulls, top: 300 });
  await shot("app-1000-git-pulls-one", "/?git-pulls", 1000, 900, { ...onePull, top: 800 });
  await shot("app-600-git-pulls-one", "/?git-pulls", 600, 900, { ...onePull, top: 900 });
  await shot("app-1000-git-pulls-merge", "/?git-pulls", 1000, 900, { ...inPulls, press: merging });
  await shot("app-600-git-pulls-merge", "/?git-pulls", 600, 900, { ...inPulls, press: merging });
  // In a low window the question scrolls, and opens at its top.
  await shot("app-600-git-pulls-merge-low", "/?git-pulls", 600, 380, { ...inPulls, press: merging });
  // After a yes: what is on its way, and what came of it, stay in view.
  const agreed = [...merging, "dialog .row > div:last-child button"];
  await shot("app-600-git-pulls-merging", "/?git-pulls#slow", 600, 900, { ...inPulls, press: agreed, top: 300 });
  await shot("app-600-git-pulls-merged", "/?git-pulls", 600, 900, { ...inPulls, press: agreed, top: 300 });
  await shot("app-600-git-pulls-earlier", "/?git-pulls#earlier", 600, 900, { ...inPulls, top: 300 });
  // The second link of the description has an international domain name, which is not opened.
  const refusing = [...onePull.press, "[aria-label='The chosen pull request'] p button:last-of-type"];
  await shot("app-1000-git-pulls-refused-link", "/?git-pulls", 1000, 900, { ...inPulls, press: refusing, top: 900 });
  await shot("app-600-git-pulls-refused-link", "/?git-pulls", 600, 900, { ...inPulls, press: refusing, top: 1100 });
  for (const width of [1000, 600]) {
    await shot(`app-${width}-git-pulls-form`, "/?git-pulls", width, 900, {
      click: [...inPulls.click, "Open a pull request from “tides”…"],
      top: 400,
    });
    const top = width === 600 ? 420 : 200;
    await shot(`app-${width}-git-pulls-read-only`, "/?git-pulls", width, 900, {
      click: inPulls.click,
      press: onGitHub,
      top,
    });
    await shot(`app-${width}-git-pulls-unreached`, "/?git-pulls-unreached", width, 900, { ...inPulls, top: 300 });
  }
  await shot("app-600-git-pulls", "/?git-pulls", 600, 900, { ...inPulls, top: 300 });
  // The last commit: on, off with the reason, both questions, and after an undo.
  const lastSection = { into: "[aria-label='Last commit']" };
  for (const width of [1000, 600]) {
    const picture = (name, state, click) =>
      shot(`app-${width}-git-last${name}`, `/?${state}`, width, 900, { click: ["Git", ...click], ...lastSection });
    await picture("", "git-last", []);
    await picture("-pushed", "git-last-pushed", []);
    await picture("-old-git", "git-last-old", []);
    await picture("-form", "git-last", ["Amend"]);
    await picture("-amend-question", "git-last", ["Amend", "Amend commit"]);
    await picture("-amend-failed", "git-last", ["Amend", "Amend commit", "Yes, amend"]);
    await picture("-undo-question", "git-last", ["Undo"]);
    await picture("-undone", "git-last-undone", ["Undo", "Yes, undo"]);
  }
  // The Storage page: before a scan, while it runs, done, partly done and failed.
  const press = "Measure folders";
  const inStorage = { click: ["This PC", "Storage", press] };
  for (const width of [1280, 700]) {
    await shot(`storage-${width}-start`, "/", width, 800, { click: ["This PC", "Storage"] });
    await shot(`storage-${width}-done`, "/", width, 800, inStorage);
    await shot(`storage-${width}-list`, "/", width, 800, { click: ["This PC", "Storage", press, "List"] });
    await shot(`storage-${width}-partial`, "/?disk-part", width, 800, inStorage);
  }
  await shot("storage-1280-measuring", "/?disk-slow", 1280, 800, inStorage);
  await shot("storage-1280-failed", "/?disk-failed", 1280, 800, inStorage);
  await shot("storage-1280-focus", "/", 1280, 800, { ...inStorage, tabs: 3 });
  await shot("app-1000-git-question", "/question/index.html", 1000, 700);
  await shot("app-600", "/", 600, 700);
  for (const [width, height] of [[1440, 900], [600, 700]]) {
    await shot(`app-${width}-models`, "/", width, height, { press: ["[aria-label=Composer] .model button"] });
  }
  // The stand-in knows no chat_send, so this fails.
  await shot("app-1000-failed-send", "/", 1000, 700, { typed: "Is this kept?" });
  await shot("app-1440-backend-down", "/?down", 1440, 900);
  console.log(`pictures are in ${out}`);
} finally {
  // Asks Chromium to close itself; nothing is signalled. It may close the
  // connection before it answers, so wait for its exit, not for a reply.
  call("Browser.close").catch(() => {});
  await ended;
  server.close();
}
