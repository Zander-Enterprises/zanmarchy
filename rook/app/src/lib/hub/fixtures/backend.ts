// A stand-in for the hub's backend in tests, on Tauri's mockIPC, with a made-up
// server. It keeps the setting as the real one would, unless a test replies.
import { mockIPC } from "@tauri-apps/api/mocks";
import type { DisconnectQuestion, Status } from "../protocol";

type Reply = (args: Record<string, unknown>) => unknown;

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

export class HubBackend {
  calls: { command: string; args: Record<string, unknown> }[] = [];
  status: Status;
  replies: Record<string, Reply>;

  constructor(status: Status = OFF) {
    this.status = status;
    this.replies = {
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
    };
    mockIPC((command, args) => {
      const given = (args ?? {}) as Record<string, unknown>;
      this.calls.push({ command, args: given });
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
