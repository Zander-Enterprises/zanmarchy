// Tests for what the Changes and the History view share: having the backend watch
// their repository, one view after the other.
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, expect, test, vi } from "vitest";
import { later } from "../chat/fixtures/backend";
import { HistoryBackend, historyOf } from "./history/fixtures/backend";
import { Watched } from "./watched.svelte";

afterEach(clearMocks);

class View extends Watched {
  looks = 0;
  again = () => {
    this.looks += 1;
    return Promise.resolve();
  };
}

const told = (backend: HistoryBackend) =>
  backend.calls.filter(({ command }) => /_(open|close)$/.test(command)).map(({ args }) => args);

test("a view that goes while it is opened is closed before the next one is watched", async () => {
  const backend = new HistoryBackend(historyOf([]));
  const slow = later<number>();
  backend.replies.git_changes_open = ({ repository }) => (repository === "first" ? slow.promise : 78);
  const [first, second] = [new View("first"), new View("second")];
  void first.open();
  await vi.waitFor(() => expect(told(backend).length).toBe(1));
  first.close();
  const opened = second.open();
  slow.resolve(77);
  await opened;
  expect(told(backend)).toEqual([{ repository: "first" }, { view: 77 }, { repository: "second" }]);

  // Only its own repository, and only while it is there.
  await backend.tell("first");
  await backend.tell("second");
  expect(second.looks).toBe(2);
  second.close();
  await backend.tell("second");
  expect(second.looks).toBe(2);
});

test("a view that goes before it is watched never is", async () => {
  const backend = new HistoryBackend(historyOf([]));
  const brief = new View("brief");
  const opened = brief.open();
  brief.close();
  await opened;
  await backend.tell("brief");
  expect([told(backend), brief.looks]).toEqual([[], 0]);

  // It goes while it waits for the one before it.
  const slow = later<number>();
  backend.replies.git_changes_open = () => slow.promise;
  const [first, waiting] = [new View("first"), new View("waiting")];
  void first.open();
  await vi.waitFor(() => expect(told(backend).length).toBe(1));
  const waited = waiting.open();
  await new Promise((done) => setTimeout(done));
  waiting.close();
  slow.resolve(77);
  await waited;
  expect(told(backend)).toEqual([{ repository: "first" }]);
  first.close();
});

test("trying again opens a view that could not be opened, and else only looks", async () => {
  const backend = new HistoryBackend(historyOf([]));
  backend.replies.git_changes_open = () => Promise.reject({ kind: "other", message: "no watch" });
  const view = new View("one");
  await view.open();
  expect([view.problem, view.looks]).toEqual(["no watch", 0]);
  backend.replies.git_changes_open = () => 77;
  await view.retry();
  await view.retry();
  expect(told(backend).length).toBe(2);
  expect(view.looks).toBe(2);
  view.close();
});
