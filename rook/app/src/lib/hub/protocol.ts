// What the window gets for "Connect a server", as docs/rook-hub.md has it. No
// answer holds an address or the API token. A failed command rejects with a
// message for the owner.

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
  /** Why the connection can't be used, or why a switch that is there doesn't count. */
  problem: string | null;
}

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
  /** Why the address can't be used, such as after the server changed. */
  problem: string | null;
}
