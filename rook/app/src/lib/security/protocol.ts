// What the Security backend sends the page. An id and a summary come from the
// file, so the page passes them through `visibleLine`.

export type Status = "FAIL" | "WARN" | "SKIP" | "INFO" | "PASS";

export interface Result {
  id: string;
  status: Status;
  count: number;
  summary: string;
}

export type Report =
  | { state: "none" }
  | { state: "unreadable" }
  | { state: "refused"; why: "link" | "not_a_file" | "owner" | "mode" | "too_large" }
  | { state: "unknown_version" }
  | { state: "damaged" }
  | { state: "report"; age: "fresh" | "old" | "ahead"; time: string; results: Result[] };
