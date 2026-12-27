// What the backend says about the owner's other machines (`runtime/machines.rs`).

/** Its name is any text: the machine chose it. */
export interface Machine {
  id: string;
  name: string;
  system: string;
  is_online: boolean;
  has_expired: boolean;
}

export interface MachinesView {
  machines: Machine[];
  chosen: { id: string; name: string } | null;
  /** Why there is no list, in words for the owner. */
  problem: string | null;
}

export interface Answer {
  version: string;
  models: string[];
}

/** Systems as Tailscale names them. */
export const SYSTEMS: Record<string, string> = { linux: "Linux", windows: "Windows", macOS: "macOS" };
