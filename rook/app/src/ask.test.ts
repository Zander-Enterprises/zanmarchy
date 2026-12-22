import { emit } from "@tauri-apps/api/event";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, expect, test, vi } from "vitest";
import { addToDraft, receiveAsks } from "./ask";

afterEach(() => clearMocks());

test("adds asked text to the draft without losing what is there", () => {
  expect(addToDraft("", ["a"])).toBe("a");
  expect(addToDraft("mine", ["a", '-b\n"c"'])).toBe('mine\n\na\n\n-b\n"c"');
  expect(addToDraft("mine", [])).toBe("mine");
});

test("takes the text waiting at start and the text that arrives later", async () => {
  const waiting = [["first"], ["second\nline"]];
  mockIPC((command) => (command === "take_asks" ? (waiting.shift() ?? []) : undefined), {
    shouldMockEvents: true,
  });
  const put = vi.fn();
  receiveAsks(put);
  await vi.waitFor(() => expect(put).toHaveBeenCalledExactlyOnceWith(["first"]));
  await emit("rook://ask");
  await vi.waitFor(() => expect(put).toHaveBeenCalledWith(["second\nline"]));
});

test("reports it when the window may not listen", async () => {
  const error = vi.spyOn(console, "error").mockImplementation(() => {});
  mockIPC(() => Promise.reject("not allowed"));
  receiveAsks(vi.fn());
  await vi.waitFor(() => expect(error).toHaveBeenCalledWith(expect.any(String), "not allowed"));
  error.mockRestore();
});
