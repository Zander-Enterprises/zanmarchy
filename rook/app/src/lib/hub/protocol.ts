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
