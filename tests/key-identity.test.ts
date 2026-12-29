import { expect, test } from "bun:test";
import { captureKey, keyKind } from "../src/lib/key-identity";
import { recordedMacroToGraph } from "../src/lib/recording";
import { ActionMode } from "../src/lib/types";

test("physical capture follows the position across layouts", () => {
  const event = { code: "KeyQ", key: "a" };
  expect(captureKey("physical", event)).toBe("physical:KeyQ");
  expect(captureKey("character", event)).toBe("a");
  expect(captureKey("logical", { code: "NumpadEnter", key: "Enter" })).toBe("Enter");
  expect(captureKey("character", { code: "ShiftLeft", key: "Shift" })).toBeUndefined();
  expect(keyKind("🦀")).toBe("character");
  expect(keyKind("Control")).toBe("logical");
});

test("recorded graph keeps physical codes and directions", () => {
  const keys = ["AltRight", "ControlRight", "Numpad1", "Digit1", "NumpadEnter", "Enter"];
  const actions = keys.flatMap((code) =>
    [ActionMode.PRESS, ActionMode.RELEASE].map((mode) => ({
      delayMs: 0,
      kind: { type: "key" as const, key: captureKey("physical", { code, key: "" })!, mode },
    })),
  );
  const { nodes } = recordedMacroToGraph({ actions }, "F5", { x: 0, y: 0 });
  expect(nodes.slice(1).map((n) => [n.data.key, n.data.mode])).toEqual(
    keys.flatMap((code) => [
      [`physical:${code}`, "press"],
      [`physical:${code}`, "release"],
    ]),
  );
});
