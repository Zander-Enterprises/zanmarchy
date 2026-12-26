// A stand-in for the hub's backend in tests, on Tauri's mockIPC, with a made-up
// server. It keeps the setting and the app list as the real one would, unless a
// test replies.
import { mockIPC } from "@tauri-apps/api/mocks";
import type { App, DisconnectQuestion, DrivesReading, ServerReading, Status } from "../protocol";
import { drivesReading, serverReading } from "./figures";

type Reply = (args: Record<string, unknown>) => unknown;

/** `app` with an address that the backend accepted, or with none. */
const withAddress = (app: App, address: string): App => ({
  ...app,
  has_address: address !== "",
  address: address || null,
  problem: null,
});

export const SERVER = "https://hub.example.invalid";
export const TOKEN = "made-up-token-123";
export const OFF: Status = { connected: false, token_set: false, address: null, problem: null };

export const statusOf = (more: Partial<Status> = {}): Status => ({
  connected: true,
  token_set: true,
  address: SERVER,
  problem: null,
  ...more,
});

export const QUESTION: DisconnectQuestion = {
  description: "Disconnect deletes the server's address and API token.",
  token: "made-up-confirmation",
};

export const BAD_ADDRESS = "That address isn't valid. Use a path like /jellyfin/.";

export const appOf = (id: string, name: string, more: Partial<App> = {}): App => ({
  id,
  name,
  icon: "globe",
  has_address: Boolean(more.address),
  address: null,
  problem: null,
  ...more,
});

/** One app with an address, one without, and one whose address can't be used. */
export const APPS: App[] = [
  appOf("notes", "Notes", { icon: "notes", address: "/notes/" }),
  appOf("mail", "Mail", { icon: "mail" }),
  appOf("photos", "Photos", { icon: "photos", address: "https://old.example.invalid/", problem: BAD_ADDRESS }),
];

export class HubBackend {
  calls: { command: string; args: Record<string, unknown> }[] = [];
  status: Status;
  apps = APPS;
  drives: DrivesReading = drivesReading();
  server: ServerReading = serverReading();
  replies: Record<string, Reply>;

  constructor(status: Status = OFF) {
    this.status = status;
    this.replies = {
      hub_drives: () => (this.status.connected && this.status.address !== null ? this.drives : null),
      hub_server: () => (this.status.connected && this.status.address !== null ? this.server : null),
      hub_status: () => this.status,
      hub_connect: ({ address, token }) => {
        this.status = statusOf({ address: address as string, token_set: token !== "" });
        return null;
      },
      hub_ask_disconnect: () => QUESTION,
      hub_disconnect: () => {
        this.status = OFF;
        return null;
      },
      hub_apps: () => (this.status.connected ? this.apps : []),
      hub_app_add: ({ name, icon, address }) => {
        const added = appOf("app-added", name as string, { icon: icon as App["icon"] });
        this.apps = [...this.apps, withAddress(added, address as string)];
        return added.id;
      },
      hub_app_edit: ({ id, name, address }) => {
        const changed = (app: App) => {
          const renamed = { ...app, name: name as string };
          return address === null ? renamed : withAddress(renamed, address as string);
        };
        this.apps = this.apps.map((app) => (app.id === id ? changed(app) : app));
        return null;
      },
      hub_app_remove: ({ id }) => {
        this.apps = this.apps.filter((app) => app.id !== id);
        return null;
      },
    };
    mockIPC((command, args) => {
      const given = (args ?? {}) as Record<string, unknown>;
      // Settings has blocks of its own, whose calls are not the hub's.
      if (command.startsWith("hub_")) this.calls.push({ command, args: given });
      return this.replies[command]?.(given);
    });
  }

  args(command: string): Record<string, unknown>[] {
    return this.calls.filter((call) => call.command === command).map((call) => call.args);
  }

  count(command: string): number {
    return this.args(command).length;
  }
}
