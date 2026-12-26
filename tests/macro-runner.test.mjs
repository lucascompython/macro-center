import { afterEach, expect, mock, test } from "bun:test";

const calls = [];
let rejectStart = false;
mock.module("@tauri-apps/api/core", () => ({
  Channel: class {},
  invoke: async (name, args) => {
    calls.push({ name, args });
    if (rejectStart && name === "start_macros") throw new Error("Shortcut unavailable");
  },
}));
const { MacroRunner } = await import("../src/lib/runner/MacroRunner.ts");
const saved = new Map();
const previous = Object.getOwnPropertyDescriptor(globalThis, "localStorage");
function setup() {
  Object.defineProperty(globalThis, "localStorage", {
    configurable: true,
    value: {
      get length() {
        return saved.size;
      },
      key: (i) => [...saved.keys()][i],
      getItem: (name) => saved.get(name),
      setItem: (name, value) => saved.set(name, value),
    },
  });
  const snapshots = [],
    errors = [],
    stops = [];
  const runner = new MacroRunner(
    (s) => snapshots.push(s),
    (e) => errors.push(e),
    () => stops.push(true),
  );
  return { runner, snapshots, errors, stops };
}
afterEach(() => {
  if (previous) Object.defineProperty(globalThis, "localStorage", previous);
  else delete globalThis.localStorage;
  calls.length = 0;
  saved.clear();
  rejectStart = false;
});

test("one start message sends the project and restores persistent values", async () => {
  const { runner, snapshots, stops } = setup();
  const project = { nodes: [], edges: [], variables: [], submacros: [] };
  saved.set("macro-center:persistent:counter", "12");
  saved.set("other", "0");
  await runner.start(project);
  expect(calls.map((c) => c.name)).toEqual(["start_macros"]);
  const { updates, persistent, project: sent } = calls[0].args;
  expect(sent).toBe(project);
  expect(persistent).toEqual({ counter: 12 });
  updates.onmessage({ snapshot: { counter: 13 } });
  updates.onmessage({ persistent: { counter: 13 } });
  expect(snapshots).toEqual([{ counter: 13 }]);
  expect(saved.get("macro-center:persistent:counter")).toBe("13");
  updates.onmessage({ stopped: true });
  expect(stops).toHaveLength(1);
});

test("stale worker events cannot disarm a replacement project", async () => {
  const { runner, snapshots, stops } = setup();
  await runner.start({});
  const old = calls[0].args.updates;
  await runner.cleanup();
  await runner.start({});
  old.onmessage({ stopped: true });
  old.onmessage({ snapshot: { stale: true } });
  expect(stops).toHaveLength(0);
  expect(snapshots).toHaveLength(0);
  expect(calls.map((c) => c.name)).toEqual(["start_macros", "stop_macros", "start_macros"]);
});

test("native registration failure disarms the editor and reports the error", async () => {
  const { runner, errors, stops } = setup();
  rejectStart = true;
  await runner.start({});
  expect(errors[0]).toContain("Shortcut unavailable");
  expect(stops).toHaveLength(1);
});
