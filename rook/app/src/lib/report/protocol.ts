// What the window gets for one of `zanmarchy`'s reports (src-tauri/src/zanmarchy).

/** One entry of the report's `errors`. */
export interface Problem {
  id: string;
  message: string;
}

export type Answer<Data> =
  | { kind: "report"; data: Data; problems: Problem[] }
  | { kind: "missing" }
  | { kind: "unknown_schema"; version: number }
  | { kind: "failed"; why: string };
