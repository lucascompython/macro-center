import { afterEach, expect, mock, test } from "bun:test";

import type { MacroProjectData, MacroValue } from "../src/lib/types";

type Values = Record<string, MacroValue>;
type StartArgs = {
  project: MacroProjectData;
  persistent: Values;
  updates: {
    onmessage(update: { snapshot: Values } | { persistent: Values } | { stopped: true }): void;
  };
};
const calls: { name: string; args: StartArgs }[] = [];
function project(nodes: MacroProjectData["nodes"] = []): MacroProjectData {
  return { nodes, edges: [], variables: [], submacros: [] };
}
function shellNode(command = "original") {
  return { id: "shell", type: "shellCommandNode", position: { x: 0, y: 0 }, data: { command } };
}
const confirm = mock(async () => true);
const message = mock(async () => {});
let blocked = false;
mock.module("@tauri-apps/plugin-dialog", () => ({ confirm, message }));
let rejectStart = false;
mock.module("@tauri-apps/api/core", () => ({
  Channel: class {},
  invoke: async (name: string, args: StartArgs) => {
    if (name === "project_compatibility") return { blocked, summary: "Desktop report" };
    calls.push({ name, args });
    if (rejectStart && name === "start_macros") throw new Error("Shortcut unavailable");
  },
}));
const { MacroRunner } = await import("../src/lib/runner/MacroRunner");
const saved = new Map<string, string>();
const previous = Object.getOwnPropertyDescriptor(globalThis, "localStorage");
function setup() {
  Object.defineProperty(globalThis, "localStorage", {
    configurable: true,
    value: {
      get length() {
        return saved.size;
      },
      key: (i: number) => [...saved.keys()][i],
      getItem: (name: string) => saved.get(name),
      setItem: (name: string, value: string) => saved.set(name, value),
    },
  });
  const snapshots: Values[] = [],
    errors: string[] = [],
    stops: boolean[] = [];
  const status: string[] = [];
  const runner = new MacroRunner(
    (s) => snapshots.push(s),
    (e) => errors.push(e),
    () => stops.push(true),
    () => status.push("armed"),
  );
  return { runner, snapshots, errors, stops, status };
}
afterEach(() => {
  if (previous) Object.defineProperty(globalThis, "localStorage", previous);
  else Reflect.deleteProperty(globalThis, "localStorage");
  confirm.mockClear();
  message.mockClear();
  blocked = false;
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
  expect(sent).toEqual(project);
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
  await runner.start(project());
  const old = calls[0].args.updates;
  await runner.cleanup();
  await runner.start(project());
  old.onmessage({ stopped: true });
  old.onmessage({ snapshot: { stale: true } });
  expect(stops).toHaveLength(0);
  expect(snapshots).toHaveLength(0);
  expect(calls.map((c) => c.name)).toEqual(["start_macros", "stop_macros", "start_macros"]);
});

test("native registration failure disarms the editor and reports the error", async () => {
  const { runner, errors, stops } = setup();
  rejectStart = true;
  await runner.start(project());
  expect(errors[0]).toContain("Shortcut unavailable");
  expect(stops).toHaveLength(1);
});

test("declining imported shell commands prevents arming, including submacros", async () => {
  const { runner, stops } = setup();
  confirm.mockResolvedValueOnce(false).mockResolvedValueOnce(false);
  const nodes = [shellNode()];
  await runner.start(project(nodes), true);
  await runner.start(
    {
      ...project(),
      submacros: [
        {
          ...project(nodes),
          id: "sub",
          name: "sub",
          entryNodeIds: [],
          triggerOutputs: [],
          valueInputs: [],
          valueOutputs: [],
          boundaryValueInputs: [],
          valueOutputBindings: [],
          boundaryOutputs: [],
          createdAt: "",
          updatedAt: "",
        },
      ],
    },
    true,
  );
  expect(confirm).toHaveBeenCalledTimes(2);
  expect(calls).toHaveLength(0);
  expect(stops).toHaveLength(2);
});

test("only the approved import snapshot is armed", async () => {
  const { runner } = setup();
  const imported = project([shellNode()]);
  confirm.mockResolvedValueOnce(true);
  const started = runner.start(imported, true);
  imported.nodes[0].data.command = "edited";
  await started;
  expect(calls[0].args.project.nodes[0].data.command).toBe("original");
  await runner.start(project(), true);
  expect(confirm).toHaveBeenCalledTimes(1);
});

test("stopping while the import warning is open cancels activation", async () => {
  const { runner } = setup();
  const { promise, resolve } = Promise.withResolvers<boolean>();
  confirm.mockReturnValueOnce(promise);
  const started = runner.start(project([shellNode()]), true);
  await Promise.resolve();
  expect(confirm).toHaveBeenCalledTimes(1);
  const stopped = runner.cleanup();
  resolve(true);
  await Promise.all([started, stopped]);
  expect(calls.map((c) => c.name)).toEqual(["stop_macros"]);
});

test("an incompatible desktop blocks manual and startup projects", async () => {
  const { runner, stops, errors } = setup();
  blocked = true;
  await runner.start(project());
  await runner.start(project(), true, true);
  expect(errors).toEqual(["Desktop report", "Desktop report"]);
  expect(message).toHaveBeenCalledTimes(1);
  expect(confirm).not.toHaveBeenCalled();
  expect(calls).toHaveLength(0);
  expect(stops).toHaveLength(2);
});

test("Run arms a compatible reactive project without another confirmation", async () => {
  const { runner, status } = setup();
  const data = project();
  data.nodes = new Proxy(data.nodes, {});
  await runner.start(data);
  expect(confirm).not.toHaveBeenCalled();
  expect(message).not.toHaveBeenCalled();
  expect(status).toEqual(["armed"]);
  expect(calls.map((c) => c.name)).toEqual(["start_macros"]);
});

test("snapshot failures are visible and leave Run available for retry", async () => {
  const { runner, stops, errors, status } = setup();
  const data = project();
  Object.assign(data, { circular: data });
  await runner.start(data);
  expect(errors[0]).toContain("Could not prepare project");
  expect(stops).toHaveLength(1);
  expect(calls).toHaveLength(0);
  await runner.start(project());
  expect(status).toContain("armed");
});

test("a compatible startup project still runs unattended", async () => {
  const { runner } = setup();
  await runner.start(project(), true, true);
  expect(confirm).not.toHaveBeenCalled();
  expect(calls.map((c) => c.name)).toEqual(["start_macros"]);
});
