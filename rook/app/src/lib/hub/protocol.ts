// What the window gets from the hub's commands, as docs/rook-hub.md has it. No
// answer holds the API token; the status holds the server's address and the app
// list each app's. A failed command rejects with a message for the owner.

/** The design's icons. Any app may take any of them. */
export type Icon =
  | "notes"
  | "mail"
  | "git"
  | "photos"
  | "books"
  | "passwords"
  | "shelf"
  | "globe"
  | "drives"
  | "server";

/** `hub_status`. */
export interface Status {
  /** False is off: Rook shows no hub. */
  connected: boolean;
  token_set: boolean;
  /** The server's address, while its saved connection can be used. */
  address: string | null;
  /** Why the connection can't be used, or why a switch that is there doesn't count. */
  problem: string | null;
}

/** How `hub_connect` begins a message about one field (hub/error.rs). */
export const REFUSED_ADDRESS = "The server address isn't valid";
export const REFUSED_TOKEN = "The API token isn't valid";
/** How a reading of a saved `http://` server begins (hub/api.rs). */
export const NEEDS_HTTPS = "The Drives and Server screens need an https:// address";

/** `hub_ask_disconnect`. */
export interface DisconnectQuestion {
  /** What the owner is asked to confirm. */
  description: string;
  /** Goes back as `confirmation` to `hub_disconnect`, once. Not the API token. */
  token: string;
}

/** One item of `hub_apps`, which is empty while no server is connected. */
export interface App {
  id: string;
  name: string;
  icon: Icon;
  has_address: boolean;
  /** The saved address; null if there is none, or it may hold a name or password. */
  address: string | null;
  /** Why the address can't be used, such as after the server changed. */
  problem: string | null;
}

/** How `hub_app_add` and `hub_app_edit` begin a message about one field. */
export const REFUSED_APP_ADDRESS = "That address isn't valid";
export const REFUSED_NAME = "An app needs a name";

/** Raised on the window by a screen that sends the owner to Connect a server. */
export const OPEN_SETTINGS = "rook://open-settings";

/** One answer, with how old it was when the backend sent it. */
export interface Reading<T> {
  data: T;
  age_ms: number;
}

export interface Space {
  used_bytes: number;
  total_bytes: number;
}

export interface Gpu {
  name: string;
  used_percent: number | null;
  memory: Space | null;
}

/** `GET /api/v1/server`. */
export interface ServerFacts {
  checked_at: string;
  uptime_seconds: number | null;
  cpu_percent: number | null;
  memory: Space | null;
  disk: Space | null;
  gpu: Gpu | null;
}

export type AppState = "healthy" | "restarting" | "stopped" | "unknown";

export interface AppHealth {
  id: string;
  name: string;
  state: AppState;
}

/** `GET /api/v1/apps`. */
export interface Apps {
  checked_at: string;
  apps: AppHealth[];
}

/** What `hub_server` answers with. */
export interface ServerFigures {
  server: ServerFacts;
  apps: Apps;
}

export type ServerReading = Reading<ServerFigures>;

export type Health = "passed" | "failing" | "unknown";

export interface Hardware {
  model: string | null;
  health: Health;
  temperature_c: number | null;
  hours_on: number | null;
  wear_percent: number | null;
}

export interface MainDrive {
  name: string;
  hardware: Hardware;
  space: Space | null;
}

export type DriveState =
  | "not_set_up"
  | "not_connected"
  | "failing"
  | "read_errors"
  | "copying"
  | "failed"
  | "overdue"
  | "incomplete"
  | "unknown"
  | "healthy";

export type DriveConnection = "connected" | "not_connected" | "not_set_up";

export type RunResult = "completed" | "completed_with_warnings" | "failed" | "unknown";

export type Reason =
  | "some_files_unreadable"
  | "no_space"
  | "drive_too_small"
  | "drive_unavailable"
  | "other";

export interface Run {
  result: RunResult;
  reason: Reason | null;
  started_at: string | null;
  finished_at: string | null;
}

export interface Copying {
  started_at: string | null;
  progress_percent: number | null;
}

export interface KeptCopies {
  count: number;
  oldest_at: string | null;
  newest_at: string | null;
}

export type CheckResult = "passed" | "errors_found" | "unknown";

export interface ReadCheck {
  result: CheckResult;
  finished_at: string | null;
}

export type Blocked =
  | "not_set_up"
  | "not_connected"
  | "failing"
  | "copy_running"
  | "read_check_running"
  | "no_space"
  | "too_soon";

export interface BackupDrive {
  id: string;
  name: string;
  daily_at: string | null;
  state: DriveState;
  connection: DriveConnection;
  hardware: Hardware;
  space: Space | null;
  last_good_at: string | null;
  last_run: Run | null;
  copy: Copying | null;
  kept_copies: KeptCopies | null;
  read_check: ReadCheck | null;
  backup_blocked: Blocked | null;
}

/** `GET /api/v1/drives`. */
export interface Drives {
  checked_at: string;
  main: MainDrive;
  backups: BackupDrive[];
}

export type DrivesReading = Reading<Drives>;

/** `hub_ask_backup`. Nothing has started. */
export type BackupQuestion =
  | {
      kind: "question";
      /** Goes back as `confirmation` to `hub_back_up`, once. */
      token: string;
      name: string;
      last_good_at: string | null;
    }
  | { kind: "blocked"; blocked: Blocked };

/** `hub_back_up`. A rejection instead means that nothing started. */
export type BackedUp =
  | { kind: "started"; requested_at: string }
  | { kind: "blocked"; blocked: Blocked }
  /** The yes came after Rook's time to answer: nothing was sent. */
  | { kind: "too_late" }
  /** The server no longer counted the yes, for a reason it doesn't give. */
  | { kind: "not_counted" }
  /** The request may have arrived; no answer says what came of it. */
  | { kind: "unknown" };
