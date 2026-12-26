// A stand-in for the editor backend in tests, with files in memory. Stamps change
// with each write, and an answer can be held until the test lets it go.
import { mockIPC } from "@tauri-apps/api/mocks";
import type { Entry, Listing, OpenAnswer, SaveAnswer } from "../protocol";

type Reply = (args: Record<string, unknown>) => unknown;

interface MemoryFile {
  text: string;
  stamp: string;
  file: string;
}

interface Gate {
  command: string | null;
  reached: () => void;
  wait: Promise<void>;
}

/** A hold on one answer; `reached` settles when the command came. */
export interface Hold {
  reached: Promise<void>;
  release: () => void;
}

export const SESSION = 1;

export class EditorBackend {
  calls: { command: string; args: Record<string, unknown> }[] = [];
  replies: Record<string, Reply> = {};
  /** The paths whose open and save ask first. */
  asks = new Set<string>();
  /** Folders whose listing says there are more entries. */
  cut = new Set<string>();
  /** Tests that make a command fail can set this by command name. */
  errors: Record<string, string> = {};
  #files = new Map<number, Map<string, MemoryFile>>();
  #writes = 0;
  #gates: Gate[] = [];

  constructor(files: Record<string, string> = {}, session = SESSION) {
    this.seed(session, files);
    mockIPC(
      async (command, args) => {
        const given = (args ?? {}) as Record<string, unknown>;
        this.calls.push({ command, args: given });
        let answer: unknown;
        let failure: unknown = null;
        try {
          if (this.errors[command]) throw new Error(this.errors[command]);
          const reply = this.replies[command];
          answer = reply ? reply(given) : this.#answer(command, given);
        } catch (error) {
          failure = error;
        }
        await this.#passGate(command);
        if (failure !== null) throw failure;
        return answer;
      },
      { shouldMockEvents: true },
    );
  }

  /** What each call of `command` was given, in order. */
  given(command: string): Record<string, unknown>[] {
    return this.calls.filter((call) => call.command === command).map((call) => call.args);
  }

  /** Puts files on the disk of one session, as another program would. */
  seed(session: number, files: Record<string, string>): void {
    for (const [path, text] of Object.entries(files)) this.put(session, path, text);
  }

  /** Writes one file on the disk, with a new stamp and identity. */
  put(session: number, path: string, text: string): void {
    let files = this.#files.get(session);
    if (!files) {
      files = new Map();
      this.#files.set(session, files);
    }
    const count = ++this.#writes;
    files.set(path, { text, stamp: `${path}@${count}`, file: `file-${path}-${count}` });
  }

  /** Removes one file from the disk, as a deletion would. */
  remove(session: number, path: string): void {
    this.#files.get(session)?.delete(path);
  }

  /** What the disk holds now, or undefined when the file is gone. */
  read(session: number, path: string): string | undefined {
    return this.#files.get(session)?.get(path)?.text;
  }

  /** Holds the next answer of `command` (or any, for null) until released. */
  hold(command: string | null = null): Hold {
    let reached!: () => void;
    let release!: () => void;
    const reachedPromise = new Promise<void>((done) => {
      reached = () => done();
    });
    const wait = new Promise<void>((done) => {
      release = () => done();
    });
    this.#gates.push({ command, reached, wait });
    return { reached: reachedPromise, release };
  }

  async #passGate(command: string): Promise<void> {
    const index = this.#gates.findIndex((gate) => gate.command === null || gate.command === command);
    if (index < 0) return;
    const [gate] = this.#gates.splice(index, 1);
    gate!.reached();
    await gate!.wait;
  }

  #answer(command: string, args: Record<string, unknown>): unknown {
    const session = Number(args.session);
    const path = String(args.path ?? "");
    const folder = String(args.folder ?? "");
    if (command === "editor_list") return this.#list(session, folder);
    // Every line that the other text holds nowhere; the real search is the backend's.
    if (command === "editor_compare") {
      const only = (text: unknown, other: unknown) => {
        const there = new Set(String(other).split("\n"));
        return String(text).split("\n").flatMap((line, at) => (there.has(line) ? [] : [at + 1]));
      };
      return { kind: "marked", mine: only(args.mine, args.disk), disk: only(args.disk, args.mine) };
    }
    if (command === "editor_files") return { files: [...(this.#files.get(session)?.keys() ?? [])], cut: false };
    if (command === "editor_open") return this.#open(session, path, args.confirmed as string | null | undefined);
    if (command === "editor_save") {
      return this.#save(
        session,
        path,
        String(args.text),
        String(args.stamp),
        args.confirmed as string | null | undefined,
      );
    }
    return null;
  }

  #list(session: number, folder: string): Listing {
    const entries = new Map<string, Entry>();
    for (const path of this.#files.get(session)?.keys() ?? []) {
      const rest = folder === "" ? path : path.startsWith(`${folder}/`) ? path.slice(folder.length + 1) : null;
      if (rest === null || rest === "") continue;
      const parts = rest.split("/");
      const name = parts[0]!;
      const kind = parts.length > 1 ? "folder" : "file";
      const entryPath = folder === "" ? name : `${folder}/${name}`;
      if (!entries.has(entryPath) || kind === "folder") {
        entries.set(entryPath, { name, path: entryPath, kind });
      }
    }
    const listed = [...entries.values()].sort((a, b) => {
      if (a.kind !== b.kind) return a.kind === "folder" ? -1 : 1;
      return a.name < b.name ? -1 : a.name > b.name ? 1 : 0;
    });
    return { entries: listed, cut: this.cut.has(folder) };
  }

  #open(session: number, path: string, confirmed: string | null | undefined): OpenAnswer {
    const file = this.#files.get(session)?.get(path);
    if (!file) throw new Error(`${JSON.stringify(path)} does not exist`);
    if (this.asks.has(path) && confirmed !== file.file) return { kind: "ask", file: file.file };
    return { kind: "text", text: file.text, stamp: file.stamp };
  }

  #save(
    session: number,
    path: string,
    text: string,
    stamp: string,
    confirmed: string | null | undefined,
  ): SaveAnswer {
    const files = this.#files.get(session);
    const file = files?.get(path);
    if (!file) return { kind: "changed" };
    if (this.asks.has(path) && confirmed !== file.file) return { kind: "ask", file: file.file };
    if (file.stamp !== stamp) return { kind: "changed" };
    const count = ++this.#writes;
    const next: MemoryFile = { text, stamp: `${path}@${count}`, file: `file-${path}-${count}` };
    files!.set(path, next);
    return { kind: "saved", stamp: next.stamp, file: this.asks.has(path) ? next.file : null };
  }
}
