import { expect, test } from "bun:test";
import { ActionMode } from "../src/lib/types";
import { recordedMacroToGraph, type RecordedAction } from "../src/lib/recording";

function graph(gaps: number[], simplify = false) {
  const actions: RecordedAction[] = gaps.map((delayMs) => ({
    delayMs,
    kind: { type: "key", key: "Z", mode: ActionMode.CLICK },
  }));
  return recordedMacroToGraph({ actions }, "F5", { x: 0, y: 0 }, simplify);
}

test("all short delays survive conversion, including the first pause", () => {
  const { nodes, edges } = graph(Array(1000).fill(4));
  expect(nodes[1].type).toBe("delayNode");
  expect(nodes.slice(1).every((node) => node.data.recordedTiming)).toBe(true);
  expect(nodes.reduce((total, node) => total + Number(node.data.delay ?? 0), 0)).toBe(4000);
  expect(edges).toHaveLength(2000);
});

test("simplification is explicit and retains every action", () => {
  const { nodes } = graph([500, 4, 5, 0], true);
  expect(nodes.filter((n) => n.type === "delayNode").map((n) => n.data.delay)).toEqual([5]);
  expect(nodes.filter((n) => n.type === "keyNode")).toHaveLength(4);
});
